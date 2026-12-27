//! Narrow privileged OTA helper. It is the only component allowed to write
//! the inactive rootfs slot and GRUB environment. It re-verifies the signed
//! manifest itself and never trusts the caller.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::Command;

/// UEFI anti-rollback counter (vendor GUID of harness-boot), exposed by
/// efivarfs which pid1 mounts on EFI boots. NVRAM survives a wipe of the
/// state partition, so the effective counter is max(variable, state file).
const SECURITY_VERSION_VAR: &str =
    "/sys/firmware/efi/efivars/HarnessSecurityVersion-7f4c2a10-6d4e-4f4a-9c2a-4841524e4553";
/// efivarfs attributes: NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS
/// (same as harness-boot SetVariable).
const EFI_VAR_ATTRS: u32 = 0x0000_0007;
const SECURITY_VERSION_FILE: &str = "/var/lib/harness/update/security_version";

struct Ota {
    manifest: Value,
    payload: Vec<u8>,
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--rollback") {
        return match rollback() {
            Ok(message) => {
                println!("{message}");
                std::process::ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("update-apply: {err}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    let Some(tar) = args
        .iter()
        .position(|a| a == "--tar")
        .and_then(|i| args.get(i + 1))
    else {
        eprintln!("update-apply: usage: update-apply --tar <ota.tar> | --rollback");
        return std::process::ExitCode::from(2);
    };
    match apply(tar) {
        Ok(message) => {
            println!("{message}");
            std::process::ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("update-apply: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn apply(tar: &str) -> Result<String, String> {
    let ota = verify(tar)?;
    let current = active_device()?;
    let target = if current == "/dev/vda2" {
        "/dev/vda3"
    } else {
        "/dev/vda2"
    };
    if !Path::new(target).exists() {
        return Err(format!("inactive slot {target} is missing"));
    }
    let compression = ota
        .manifest
        .pointer("/payload/compression")
        .and_then(Value::as_str)
        .unwrap_or("none");
    let data = match compression {
        "none" => ota.payload,
        "zstd" => {
            zstd::stream::decode_all(&ota.payload[..]).map_err(|err| format!("zstd: {err}"))?
        }
        other => return Err(format!("unsupported compression {other}")),
    };
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(target)
        .map_err(|err| format!("open {target}: {err}"))?;
    file.write_all(&data)
        .map_err(|err| format!("write {target}: {err}"))?;
    file.sync_all()
        .map_err(|err| format!("sync {target}: {err}"))?;
    // Persist the anti-rollback counter BEFORE the boot request: a crash in
    // between must never leave the old version accepted for a downgrade.
    // verify() guarantees the field exists and is >= 1.
    let version = ota
        .manifest
        .get("security_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| "manifest has no security_version".to_string())?;
    write_security_version(version)?;
    let slot = if target == "/dev/vda2" { "0" } else { "1" };
    write_env(slot)?;
    Ok(format!(
        "applied {} bytes to inactive slot {target}; next boot slot default={slot}",
        data.len()
    ))
}

fn rollback() -> Result<String, String> {
    let current = active_device()?;
    let slot = if current == "/dev/vda2" { "0" } else { "1" };
    write_env(slot)?;
    Ok(format!("rollback scheduled: default={slot}"))
}

fn active_device() -> Result<String, String> {
    let cmdline = std::fs::read_to_string("/proc/cmdline").map_err(|err| err.to_string())?;
    let root = cmdline
        .split_whitespace()
        .find_map(|item| item.strip_prefix("root="))
        .ok_or_else(|| "root= missing from cmdline".to_string())?;
    if let Some(uuid) = root.strip_prefix("PARTUUID=") {
        // Installed systems use root=PARTUUID=... (installer GRUB). Resolve
        // it through sysfs so the active slot is still detected correctly.
        let wanted = format!("PARTUUID={uuid}");
        let entries = std::fs::read_dir("/sys/class/block").map_err(|err| err.to_string())?;
        for entry in entries.flatten() {
            let uevent = entry.path().join("uevent");
            let Ok(text) = std::fs::read_to_string(uevent) else {
                continue;
            };
            if text.lines().any(|line| line == wanted) {
                let name = entry.file_name();
                return Ok(format!("/dev/{}", name.to_string_lossy()));
            }
        }
        return Err(format!("cannot resolve root {root} to a block device"));
    }
    Ok(root.to_string())
}

fn verify(path: &str) -> Result<Ota, String> {
    let manifest_bytes = tar_member(path, "manifest.json")?;
    let sig = tar_member(path, "manifest.sig")?;
    let manifest: Value =
        serde_json::from_slice(&manifest_bytes).map_err(|err| format!("manifest: {err}"))?;
    if manifest.get("format").and_then(Value::as_str) != Some("harnessos.ota/v1") {
        return Err("unsupported OTA format".to_string());
    }
    // Key selection is by manifest key_id against a fixed allowlist; the
    // manifest never chooses a file path. "update-next" exists only during
    // an explicit rotation window.
    let key_id = manifest
        .get("key_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "manifest has no key_id".to_string())?;
    let key_file = match key_id {
        "update" => "/etc/harness/trust/update.pub",
        "update-next" => "/etc/harness/trust/update-next.pub",
        other => return Err(format!("unknown key_id {other:?}")),
    };
    let key = std::fs::read(key_file).map_err(|err| format!("update trust key {key_id}: {err}"))?;
    let key = hex(&key).ok_or_else(|| format!("invalid {key_file}"))?;
    let sig = hex(&sig).ok_or_else(|| "invalid manifest.sig".to_string())?;
    let public =
        ed25519_compact::PublicKey::from_slice(&key).map_err(|err| format!("key: {err:?}"))?;
    let signature = ed25519_compact::Signature::from_slice(&sig)
        .map_err(|err| format!("signature: {err:?}"))?;
    public
        .verify(&manifest_bytes, &signature)
        .map_err(|_| "OTA signature rejected".to_string())?;
    // Anti-rollback: the field is mandatory (a signed manifest without it
    // must fail closed, not default to 0) and must not go backwards. The
    // upper bound matches the u32 UEFI counter: a larger value could never
    // be persisted and would silently weaken the protection.
    let security = manifest
        .get("security_version")
        .and_then(Value::as_u64)
        .filter(|v| (1..=u32::MAX as u64).contains(v))
        .ok_or_else(|| "manifest has no valid security_version (1..=4294967295)".to_string())?;
    let current = current_security_version();
    if security < current {
        return Err(format!("security_version {security} < current {current}"));
    }
    let payload_path = manifest
        .pointer("/payload/path")
        .and_then(Value::as_str)
        .unwrap_or("");
    if payload_path != "payload/rootfs.ext4.zst" {
        return Err("unexpected payload path".to_string());
    }
    let payload = tar_member(path, payload_path)?;
    let expected = manifest
        .pointer("/payload/sha256")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut hasher = Sha256::new();
    hasher.update(&payload);
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let actual = format!("sha256:{digest}");
    if actual != expected {
        return Err(format!("payload digest mismatch: {actual}"));
    }
    Ok(Ota { manifest, payload })
}

fn current_security_version() -> u64 {
    let state = std::fs::read_to_string(SECURITY_VERSION_FILE)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let uefi = read_uefi_security_version().unwrap_or(0);
    // Wiping the state partition must not reset anti-rollback: the UEFI
    // variable in NVRAM wins whenever it is higher.
    state.max(uefi)
}

/// efivarfs file layout: 4 attribute bytes (LE u32) then the payload
/// (u32 LE for HarnessSecurityVersion). Missing file means the variable
/// does not exist yet; any other read error or bad layout fails closed
/// via None (the state counter still applies).
fn read_uefi_security_version() -> Option<u64> {
    let bytes = std::fs::read(SECURITY_VERSION_VAR).ok()?;
    parse_uefi_security_version(&bytes)
}

fn parse_uefi_security_version(bytes: &[u8]) -> Option<u64> {
    if bytes.len() != 8 {
        return None;
    }
    let attrs = u32::from_le_bytes(bytes[..4].try_into().ok()?);
    if attrs != EFI_VAR_ATTRS {
        return None;
    }
    Some(u32::from_le_bytes(bytes[4..8].try_into().ok()?) as u64)
}

fn write_security_version(version: u64) -> Result<(), String> {
    // UEFI variable first: NVRAM survives a state wipe. On EFI boots a
    // failed write is fatal (fail closed — never silently downgrade the
    // protection); on non-EFI boots efivarfs is absent and the state file
    // alone carries the counter, as before.
    if Path::new("/sys/firmware/efi/efivars").is_dir() {
        let value = u32::try_from(version)
            .map_err(|_| format!("security_version {version} exceeds u32 UEFI counter"))?;
        write_uefi_security_version(value)?;
    }
    std::fs::create_dir_all("/var/lib/harness/update")
        .map_err(|err| format!("create update state dir: {err}"))?;
    let mut file = std::fs::File::create(SECURITY_VERSION_FILE)
        .map_err(|err| format!("create {SECURITY_VERSION_FILE}: {err}"))?;
    file.write_all(version.to_string().as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|err| format!("write {SECURITY_VERSION_FILE}: {err}"))?;
    Ok(())
}

fn write_uefi_security_version(value: u32) -> Result<(), String> {
    // efivarfs requires clearing the immutable flag before overwriting an
    // existing variable; FS_IOC_SETFLAGS with flags=0 does that. A brand
    // new variable does not exist yet, so NotFound on open is fine.
    if Path::new(SECURITY_VERSION_VAR).exists() {
        if let Ok(file) = std::fs::File::open(SECURITY_VERSION_VAR) {
            let flags: libc::c_int = 0;
            // SAFETY: standard ioctl on an open efivarfs file; the pointer
            // refers to a live stack value of the type the kernel expects.
            let rc = unsafe { libc::ioctl(file.as_raw_fd(), libc::FS_IOC_SETFLAGS, &flags) };
            if rc != 0 {
                return Err(format!(
                    "clear immutable on {SECURITY_VERSION_VAR}: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
    }
    let mut data = Vec::with_capacity(8);
    data.extend_from_slice(&EFI_VAR_ATTRS.to_le_bytes());
    data.extend_from_slice(&value.to_le_bytes());
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(SECURITY_VERSION_VAR)
        .map_err(|err| format!("open {SECURITY_VERSION_VAR}: {err}"))?;
    // A single write() of attrs+payload is required by efivarfs; the
    // firmware SetVariable (NVRAM commit) happens synchronously inside
    // write(). Do NOT fsync here: efivarfs has no .fsync handler and the
    // VFS returns EINVAL for fsync on such files.
    file.write_all(&data)
        .map_err(|err| format!("write {SECURITY_VERSION_VAR}: {err}"))?;
    Ok(())
}

fn tar_member(path: &str, member: &str) -> Result<Vec<u8>, String> {
    let output = Command::new("/bin/tar")
        .args(["-xOf", path, member])
        .output()
        .map_err(|err| format!("tar: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(output.stdout)
}

fn hex(bytes: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(bytes).trim().to_string();
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn write_env(slot: &str) -> Result<(), String> {
    let slot_value = if slot == "0" { 0 } else { 1 };
    let request = "/boot/EFI/BOOT/ota-request";
    let mut file = std::fs::File::create(request)
        .map_err(|err| format!("create {request}: {err} (is the ESP mounted at /boot?)"))?;
    file.write_all(format!("{slot_value}\n").as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|err| format!("write {request}: {err}"))?;
    // FAT writes must reach the block device before poweroff; the boot
    // manager reads the ESP directly, never our page cache.
    unsafe {
        libc::sync();
    }
    let _ = std::fs::write(
        "/var/lib/harness/boot-state",
        format!("default={slot_value}\nboot_attempts=0\nboot_success=0\n"),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var_bytes(attrs: u32, value: u32) -> Vec<u8> {
        let mut data = attrs.to_le_bytes().to_vec();
        data.extend_from_slice(&value.to_le_bytes());
        data
    }

    #[test]
    fn parses_valid_efivarfs_layout() {
        assert_eq!(
            parse_uefi_security_version(&var_bytes(EFI_VAR_ATTRS, 2)),
            Some(2)
        );
        assert_eq!(
            parse_uefi_security_version(&var_bytes(EFI_VAR_ATTRS, u32::MAX)),
            Some(u32::MAX as u64)
        );
    }

    #[test]
    fn rejects_bad_efivarfs_layouts() {
        // Wrong length (truncated / trailing garbage).
        assert_eq!(parse_uefi_security_version(&[]), None);
        assert_eq!(parse_uefi_security_version(&[0u8; 7]), None);
        assert_eq!(parse_uefi_security_version(&[0u8; 9]), None);
        // Wrong attributes (e.g. volatile-only variable) must not count.
        assert_eq!(parse_uefi_security_version(&var_bytes(0x06, 2)), None);
        assert_eq!(parse_uefi_security_version(&var_bytes(0, 2)), None);
    }
}
