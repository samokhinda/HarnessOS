#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use core::fmt::Write;
use uefi::fs::FileSystem;
use uefi::prelude::*;
use uefi::proto::device_path::DevicePath;
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::fs::SimpleFileSystem;
use uefi::table::boot::LoadImageSource;
use uefi::table::runtime::VariableVendor;
use uefi::{guid, CString16, Guid, Identify};

const VENDOR: Guid = guid!("7f4c2a10-6d4e-4f4a-9c2a-4841524e4553");
const ATTRS: uefi::table::runtime::VariableAttributes =
    uefi::table::runtime::VariableAttributes::NON_VOLATILE
        .union(uefi::table::runtime::VariableAttributes::BOOTSERVICE_ACCESS)
        .union(uefi::table::runtime::VariableAttributes::RUNTIME_ACCESS);

fn get_u8(rt: &uefi::table::runtime::RuntimeServices, name: &str, default: u8) -> u8 {
    let Ok(name) = CString16::try_from(name) else {
        return default;
    };
    rt.get_variable_boxed(&name, &VariableVendor(VENDOR))
        .ok()
        .and_then(|(v, _)| v.first().copied())
        .unwrap_or(default)
}

fn set_u8(rt: &uefi::table::runtime::RuntimeServices, name: &str, value: u8) {
    let Ok(name) = CString16::try_from(name) else {
        return;
    };
    let _ = rt.set_variable(&name, &VariableVendor(VENDOR), ATTRS, &[value]);
}

/// Log to the UEFI console. `-nographic` QEMU routes ConOut to the serial
/// port, so these lines land in the same log the gates read. The output
/// protocol is opened by handle, so logging never conflicts with the
/// borrow held by the open filesystem.
fn blog(st: &SystemTable<Boot>, msg: &str) {
    let Ok(handles) =
        st.boot_services()
            .locate_handle_buffer(uefi::table::boot::SearchType::ByProtocol(
                &uefi::proto::console::text::Output::GUID,
            ))
    else {
        return;
    };
    for handle in handles.iter() {
        if let Ok(mut out) = st
            .boot_services()
            .open_protocol_exclusive::<uefi::proto::console::text::Output>(*handle)
        {
            let _ = writeln!(out, "HarnessBoot: {msg}");
        }
    }
}

fn esp_path(path: &str) -> uefi::Result<uefi::fs::PathBuf> {
    let cstr = CString16::try_from(path).map_err(|_| Status::INVALID_PARAMETER)?;
    Ok(uefi::fs::PathBuf::from(cstr))
}

fn run(image: Handle, st: &mut SystemTable<Boot>) -> uefi::Result {
    let mut slot = get_u8(st.runtime_services(), "HarnessBootSlot", 0);
    let mut attempts = get_u8(st.runtime_services(), "HarnessBootAttempts", 0);
    let success = get_u8(st.runtime_services(), "HarnessBootSuccess", 0);
    if success == 1 {
        attempts = 0;
    }

    let device = {
        let loaded = st
            .boot_services()
            .open_protocol_exclusive::<LoadedImage>(image)?;
        loaded.device().ok_or(Status::UNSUPPORTED)?
    };
    let mut fs = {
        let fs_proto = st
            .boot_services()
            .open_protocol_exclusive::<SimpleFileSystem>(device)?;
        FileSystem::new(fs_proto)
    };

    // Explicit OTA slot request written by update-apply on the ESP. It must
    // win over the attempt counter; consume the file so it applies once.
    let request_path = esp_path("\\EFI\\BOOT\\ota-request")?;
    let mut requested = false;
    blog(st, "read ota-request");
    match fs.read(&request_path) {
        Ok(data) => {
            let text = String::from_utf8_lossy(&data);
            blog(st, &format!("ota-request={}", text.trim()));
            if let Ok(value) = text.trim().parse::<u8>() {
                slot = value & 1;
                attempts = 0;
                requested = true;
            }
            let _ = fs.remove_file(&request_path);
        }
        Err(err) => {
            blog(st, &format!("ota-request absent ({err:?})"));
        }
    }

    // Health marker written by pid1 on the *previous* boot. It must not
    // cancel the attempt counting for a fresh OTA request.
    let success_path = esp_path("\\EFI\\BOOT\\ota-success")?;
    match fs.try_exists(&success_path) {
        Ok(true) => {
            blog(st, "ota-success found");
            if !requested {
                attempts = 0;
            }
            set_u8(st.runtime_services(), "HarnessBootSuccess", 1);
            let _ = fs.remove_file(&success_path);
        }
        Ok(false) => {
            blog(st, "ota-success absent");
        }
        Err(err) => {
            blog(st, &format!("ota-success check failed ({err:?})"));
        }
    }

    // An OTA request is itself the first boot attempt of the new slot:
    // count it, so two failed boots (request + one retry) flip back.
    if attempts >= 2 {
        slot = 1 - slot;
        attempts = 0;
        blog(st, "attempts exhausted: flipping slot");
    }
    attempts = attempts.saturating_add(1);
    set_u8(st.runtime_services(), "HarnessBootSuccess", 0);
    set_u8(st.runtime_services(), "HarnessBootSlot", slot);
    set_u8(st.runtime_services(), "HarnessBootAttempts", attempts);
    blog(
        st,
        &format!(
            "slot={} attempts={} requested={}",
            if slot == 0 { "A" } else { "B" },
            attempts,
            if requested { 1 } else { 0 }
        ),
    );
    // Release the exclusive SimpleFileSystem handle before handing control
    // to GRUB so it can open the ESP itself.
    drop(fs);

    // Load GRUB through a real device path instead of a source buffer:
    // UEFI's LoadImage(SourceBuffer) hands the raw buffer to the PE loader,
    // which faults on AArch64 (the allocator does not guarantee page-aligned
    // headers and the image needs a device handle for its own file lookups).
    let volume = {
        let dp = st
            .boot_services()
            .open_protocol_exclusive::<DevicePath>(device)?;
        dp.as_bytes().to_vec()
    };
    if volume.len() < 8 {
        return Err(Status::LOAD_ERROR.into());
    }
    // The volume path ends with the 4-byte END node; drop it and append a
    // media FilePath node for grub-a/b.efi plus a new END node.
    let mut full_path = volume[..volume.len() - 4].to_vec();
    let name: alloc::vec::Vec<u16> = alloc::format!(
        "\\EFI\\BOOT\\grub-{}.efi",
        if slot == 0 { "a" } else { "b" }
    )
    .encode_utf16()
    .chain(core::iter::once(0))
    .collect();
    let node_len = (4 + name.len() * 2) as u16;
    full_path.extend_from_slice(&[0x04, 0x04]);
    full_path.extend_from_slice(&node_len.to_le_bytes());
    for unit in &name {
        full_path.extend_from_slice(&unit.to_le_bytes());
    }
    full_path.extend_from_slice(&[0x7f, 0xff, 0x04, 0x00]);
    let device_path = unsafe { DevicePath::from_ffi_ptr(full_path.as_ptr().cast()) };
    let grub = st.boot_services().load_image(
        image,
        LoadImageSource::FromDevicePath {
            device_path,
            from_boot_manager: false,
        },
    )?;
    st.boot_services().start_image(grub)?;
    Ok(())
}

#[entry]
fn main(image: Handle, mut st: SystemTable<Boot>) -> Status {
    unsafe { uefi::allocator::init(&mut st) };
    if let Err(err) = run(image, &mut st) {
        let out = st.stdout();
        let _ = writeln!(out, "HarnessBoot: error {err:?}");
        loop {
            core::hint::spin_loop();
        }
    }
    Status::SUCCESS
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}
