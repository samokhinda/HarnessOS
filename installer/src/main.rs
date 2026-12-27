//! HarnessOS installer — Phase 1 auto mode.
//!
//! Creates a GPT disk: ESP + slot A + slot B + state + model partition,
//! installs GRUB/kernel/rootfs and initializes grubenv. Designed to run from
//! a Linux installer environment; Phase 2 adds the interactive TUI.
use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[allow(dead_code)]
const GRUB_MODULES_X86: &str = "part_gpt part_msdos fat ext2 normal linux boot configfile search loadenv serial terminal test eval echo true";
#[allow(dead_code)]
const GRUB_MODULES_ARM: &str = "part_gpt part_msdos fat ext2 normal linux fdt boot configfile search loadenv serial terminal test eval echo true";

#[cfg(target_arch = "aarch64")]
const DEFAULT_GRUB_CFG: &str = "image/grub/grub.cfg.arm64";
#[cfg(not(target_arch = "aarch64"))]
const DEFAULT_GRUB_CFG: &str = "image/grub/grub.cfg";

#[cfg(target_arch = "aarch64")]
const KERNEL_PAYLOAD: &str = "Image";
#[cfg(not(target_arch = "aarch64"))]
const KERNEL_PAYLOAD: &str = "bzImage";

#[cfg(target_arch = "aarch64")]
const GRUB_EFI_TARGET: &str = "arm64-efi";
#[cfg(not(target_arch = "aarch64"))]
const GRUB_EFI_TARGET: &str = "x86_64-efi";

#[cfg(target_arch = "aarch64")]
const BOOT_EFI_DEST: &str = "::/EFI/BOOT/BOOTAA64.EFI";
#[cfg(not(target_arch = "aarch64"))]
const BOOT_EFI_DEST: &str = "::/EFI/BOOT/BOOTX64.EFI";

#[cfg(target_arch = "aarch64")]
const KERNEL_ESP_DEST: &str = "::/Image";
#[cfg(not(target_arch = "aarch64"))]
const KERNEL_ESP_DEST: &str = "::/bzImage";

fn grub_modules() -> &'static str {
    #[cfg(target_arch = "aarch64")]
    {
        GRUB_MODULES_ARM
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        GRUB_MODULES_X86
    }
}

/// Refuse to install a payload built for a different CPU architecture.
fn verify_host_arch() -> Result<(), String> {
    let expected = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    };
    let output = Command::new("uname").arg("-m").output();
    let actual = output
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default();
    if actual.is_empty() {
        return Err("cannot determine host architecture (uname -m)".to_string());
    }
    let matches = actual == expected || (expected == "x86_64" && actual == "amd64");
    if !matches {
        return Err(format!(
            "installer is built for {expected}, but the host is {actual}; use the matching ISO"
        ));
    }
    Ok(())
}
const MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
struct CloudProvider {
    name: String,
    protocol: String,
    provider: Option<String>,
    key_file: PathBuf,
    passphrase_file: PathBuf,
    model: Option<String>,
    base_url: Option<String>,
    allow_host: Option<String>,
}

#[derive(Debug)]
struct Options {
    target: PathBuf,
    artifacts: PathBuf,
    grub_cfg: PathBuf,
    force: bool,
    yes: bool,
    smoke: bool,
    esp_mb: u64,
    slot_mb: u64,
    state_mb: u64,
    work_mb: u64,
    model_mb: Option<u64>,
    dry_run: bool,
    state_luks_image: Option<PathBuf>,
    hostname: String,
    ssh_key: Option<PathBuf>,
    model_url: Option<String>,
    model_file: Option<PathBuf>,
    download_timeout: u64,
    model_sha256: Option<String>,

    llmgw_default: PathBuf,
    model_name: String,
    model_ctx: u64,
    model_mem_mb: u64,
    model_threads: u64,
    console: String,
    default_profile: String,
    providers: Vec<CloudProvider>,
    include_bundled: bool,
    local_models: Vec<PathBuf>,
    model_path: String,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("harness-install: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let options = parse_args()?;
    verify_host_arch()?;
    let artifacts = &options.artifacts;
    for required in [KERNEL_PAYLOAD, "models.img", "HarnessBoot.efi"] {
        if !artifacts.join(required).is_file() {
            return Err(format!("missing {}/{required}", artifacts.display()));
        }
    }
    for required in ["rootfs-a", "rootfs-b", "state-stage"] {
        if !artifacts.join(required).is_dir() {
            return Err(format!("missing {}/{required}", artifacts.display()));
        }
    }
    if !options.grub_cfg.is_file() {
        return Err(format!(
            "missing grub config {}",
            options.grub_cfg.display()
        ));
    }

    if options.model_url.is_some() && options.model_file.is_some() {
        return Err("use either --model-url or --model-file, not both".to_string());
    }
    let has_local_models = options.include_bundled || !options.local_models.is_empty();
    let model_hint = options.model_mb.unwrap_or_else(|| {
        if has_local_models {
            local_models_size_mb(&options).unwrap_or(4096)
        } else if let Some(file) = options.model_file.as_ref() {
            fs::metadata(file)
                .map(|meta| meta.len().div_ceil(MIB) + 16)
                .unwrap_or(4096)
        } else if options.model_url.is_some() {
            4096
        } else {
            fs::metadata(artifacts.join("models.img"))
                .map(|meta| meta.len().div_ceil(MIB) + 8)
                .unwrap_or(4096)
        }
    });
    let model_mb = model_hint;
    let esp_mb = options.esp_mb;
    let slot_mb = options.slot_mb;
    let state_mb = options.state_mb;
    let work_mb = options.work_mb;
    let total_mb = 1 + esp_mb + slot_mb + slot_mb + state_mb + model_mb + work_mb + 1;
    let target_size = target_size(&options.target)?;
    if target_size < total_mb * MIB {
        return Err(format!(
            "target is too small: need at least {total_mb} MiB, have {} MiB",
            target_size / MIB
        ));
    }
    if mounted_block_device(&options.target) {
        return Err(format!(
            "target {} is mounted; refusing to install over a mounted filesystem",
            options.target.display()
        ));
    }
    if !options.force && has_partitions(&options.target) {
        return Err(
            "target already contains a partition table; use --force to overwrite".to_string(),
        );
    }
    if options.dry_run {
        println!(
            "plan: target={} total={}MiB esp={}MiB slotA/B={}MiB state={}MiB model={}MiB work={}MiB",
            options.target.display(),
            total_mb,
            esp_mb,
            slot_mb,
            state_mb,
            model_mb,
            work_mb
        );
        return Ok(());
    }
    if !options.yes {
        println!(
            "HarnessOS will ERASE {} and install: ESP {} MiB, A/B {} MiB, state {} MiB, model {} MiB, work {} MiB",
            options.target.display(),
            esp_mb,
            slot_mb,
            state_mb,
            model_mb,
            work_mb
        );
        print!("Type 'yes' to continue: ");
        io::stdout().flush().ok();
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map_err(|err| err.to_string())?;
        if line.trim() != "yes" {
            return Err("aborted by user".to_string());
        }
    }

    let stage = env::temp_dir().join(format!("harness-install-{}", std::process::id()));
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|err| err.to_string())?;
    }
    fs::create_dir_all(&stage).map_err(|err| err.to_string())?;
    let _ = fs::set_permissions(&stage, fs::Permissions::from_mode(0o700));
    let result = install(&options, &stage, esp_mb, slot_mb, state_mb, work_mb);
    let _ = fs::remove_dir_all(&stage);
    result
}

fn local_models_size_mb(options: &Options) -> Option<u64> {
    let mut bytes = 0u64;
    if options.include_bundled {
        bytes += fs::metadata(options.artifacts.join("models.img"))
            .ok()?
            .len();
    }
    let mut extra_bytes = 0u64;
    for file in &options.local_models {
        extra_bytes += fs::metadata(file).ok()?.len();
    }
    bytes += extra_bytes;
    // models.img already carries ext4 slack. Extra GGUF copies need a real
    // 512 MiB pad; the bundled image needs only a small mount/dd margin.
    let overhead_mb = if extra_bytes > 0 || bytes > 2 * 1024 * MIB {
        512
    } else {
        64
    };
    Some(bytes.div_ceil(MIB) + overhead_mb)
}

fn install(
    options: &Options,
    stage: &Path,
    esp_mb: u64,
    slot_mb: u64,
    state_mb: u64,
    work_mb: u64,
) -> Result<(), String> {
    let a = &options.artifacts;
    let target_is_block = fs::metadata(&options.target)
        .map(|meta| meta.file_type().is_block_device())
        .unwrap_or(false);
    let has_local_models = options.include_bundled || !options.local_models.is_empty();
    let direct_model = target_is_block
        && (options.model_file.is_some() || options.model_url.is_some() || has_local_models);
    let (model_image, model_mb) = if direct_model {
        let size_mb = options.model_mb.unwrap_or_else(|| {
            if has_local_models {
                local_models_size_mb(options).unwrap_or(4096)
            } else {
                options
                    .model_file
                    .as_ref()
                    .and_then(|path| fs::metadata(path).ok())
                    .map(|meta| meta.len().div_ceil(MIB) + 16)
                    .unwrap_or(4096)
            }
        });
        let image = if options.include_bundled {
            Some(a.join("models.img"))
        } else {
            None
        };
        (image, size_mb)
    } else {
        let (image, mb) = prepare_model(options, stage)?;
        (Some(image), mb)
    };
    let target_size = target_size(&options.target)?;
    let total_mb = 1 + esp_mb + slot_mb + slot_mb + state_mb + model_mb + 1;
    if target_size < total_mb * MIB {
        return Err(format!(
            "target is too small after model selection: need {total_mb} MiB"
        ));
    }
    let uuid_a = random_uuid()?;
    let uuid_b = random_uuid()?;
    let template = fs::read_to_string(&options.grub_cfg)
        .map_err(|err| format!("cannot read {}: {err}", options.grub_cfg.display()))?;
    let mut slot_cfgs = Vec::new();
    for slot in ["a", "b"] {
        let mut cfg = template
            .replace("/dev/vda2", &format!("PARTUUID={uuid_a}"))
            .replace("/dev/vda3", &format!("PARTUUID={uuid_b}"));
        if options.console == "tty0" {
            cfg = cfg.replace("console=tty0 console=ttyS0", "console=tty0");
        } else if options.console == "serial" {
            cfg = cfg.replace("console=tty0 console=ttyS0", "console=ttyS0");
        }
        if options.smoke {
            cfg = cfg
                .lines()
                .map(|line| {
                    if line.trim_start().starts_with("linux ") {
                        format!("{line} harnessos.smoke=1")
                    } else {
                        line.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        let mut lines = Vec::new();
        for line in cfg.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("load_env") {
                lines.push("set default=".to_string() + if slot == "a" { "0" } else { "1" });
            } else if trimmed.starts_with("save_env") {
                continue;
            } else {
                lines.push(line.to_string());
            }
        }
        let path = stage.join(format!("grub-{slot}.cfg"));
        fs::write(&path, lines.join("\n")).map_err(|err| err.to_string())?;
        slot_cfgs.push(path);
    }

    log("building GRUB EFI");
    for (slot, cfg) in ["a", "b"].iter().zip(slot_cfgs.iter()) {
        cmd(
            "grub-mkstandalone",
            &[
                "-O",
                GRUB_EFI_TARGET,
                "-o",
                &stage.join(format!("grub-{slot}.efi")).to_string_lossy(),
                "--modules",
                grub_modules(),
                "--locales=",
                "--fonts=",
                "--themes=",
                &format!("boot/grub/grub.cfg={}", cfg.display()),
            ],
        )?;
    }
    cmd(
        "grub-editenv",
        &[&stage.join("grubenv").to_string_lossy(), "create"],
    )?;

    log("creating ESP");
    let esp = stage.join("esp.img");
    cmd(
        "truncate",
        &["-s", &format!("{esp_mb}M"), &esp.to_string_lossy()],
    )?;
    cmd(
        "mkfs.vfat",
        &["-F", "32", "-n", "HARNESSOS", &esp.to_string_lossy()],
    )?;
    cmd(
        "mmd",
        &["-i", &esp.to_string_lossy(), "::/EFI", "::/EFI/BOOT"],
    )?;
    for (src, dst) in [
        (a.join("HarnessBoot.efi"), BOOT_EFI_DEST),
        (stage.join("grub-a.efi"), "::/EFI/BOOT/grub-a.efi"),
        (stage.join("grub-b.efi"), "::/EFI/BOOT/grub-b.efi"),
        (stage.join("grubenv"), "::/EFI/BOOT/grubenv"),
        (a.join(KERNEL_PAYLOAD), KERNEL_ESP_DEST),
    ] {
        cmd(
            "mcopy",
            &["-i", &esp.to_string_lossy(), &src.to_string_lossy(), dst],
        )?;
    }
    if options.smoke {
        let marker = stage.join("SMOKE");
        fs::write(&marker, b"1\n").map_err(|err| err.to_string())?;
        cmd(
            "mcopy",
            &[
                "-i",
                &esp.to_string_lossy(),
                &marker.to_string_lossy(),
                "::/SMOKE",
            ],
        )?;
    }

    let state_prepared = stage.join("state-prepared");
    cmd(
        "cp",
        &[
            "-a",
            &a.join("state-stage").to_string_lossy(),
            &state_prepared.to_string_lossy(),
        ],
    )?;
    if let Err(err) = configure_provider(&state_prepared, options) {
        eprintln!("harness-install: warning: provider config: {err}");
    }
    // Persist an explicit default profile. If none was requested, keep the
    // active profile already present in the beta state layer (if any).
    if !options.default_profile.is_empty() {
        fs::write(
            state_prepared.join("llm-active"),
            format!("{}\n", options.default_profile),
        )
        .map_err(|err| format!("cannot write default profile: {err}"))?;
    }

    log("creating slot/state images");
    for (name, src, label) in [
        ("slot-a.img", "rootfs-a", "harnessos-a"),
        ("slot-b.img", "rootfs-b", "harnessos-b"),
    ] {
        let prepared = stage.join(format!("{src}-prepared"));
        cmd(
            "cp",
            &[
                "-a",
                &a.join(src).to_string_lossy(),
                &prepared.to_string_lossy(),
            ],
        )?;
        if let Err(err) = configure_guest(&prepared, options, stage) {
            eprintln!("harness-install: warning: {err}");
        }
        let image = stage.join(name);
        cmd(
            "truncate",
            &["-s", &format!("{slot_mb}M"), &image.to_string_lossy()],
        )?;
        cmd(
            "mkfs.ext4",
            &[
                "-q",
                "-F",
                "-L",
                label,
                "-d",
                &prepared.to_string_lossy(),
                &image.to_string_lossy(),
            ],
        )?;
    }
    let state = stage.join("state.img");
    if let Some(luks_image) = &options.state_luks_image {
        let metadata = fs::metadata(luks_image)
            .map_err(|err| format!("state LUKS image {}: {err}", luks_image.display()))?;
        if metadata.len() > state_mb * MIB {
            return Err(format!(
                "state LUKS image {} ({} MiB) exceeds --state-mb {state_mb}",
                luks_image.display(),
                metadata.len().div_ceil(MIB)
            ));
        }
        fs::copy(luks_image, &state)
            .map_err(|err| format!("copy state LUKS image {}: {err}", luks_image.display()))?;
        if !options.providers.is_empty() || !options.default_profile.is_empty() {
            eprintln!(
                "harness-install: warning: state is a prebuilt LUKS image; provider/default-profile options are not written into it"
            );
        }
    } else {
        cmd(
            "truncate",
            &["-s", &format!("{state_mb}M"), &state.to_string_lossy()],
        )?;
        cmd(
            "mkfs.ext4",
            &[
                "-q",
                "-F",
                "-L",
                "harnessos-state",
                "-d",
                &state_prepared.to_string_lossy(),
                &state.to_string_lossy(),
            ],
        )?;
    }

    // Work layer: a dedicated ext4 partition so /work survives A/B updates.
    let work_prepared = stage.join("work-prepared");
    fs::create_dir_all(&work_prepared).map_err(|err| err.to_string())?;
    fs::write(work_prepared.join("ok.txt"), "hello from HarnessOS work\n")
        .map_err(|err| format!("cannot write work marker: {err}"))?;
    let work = stage.join("work.img");
    cmd(
        "truncate",
        &["-s", &format!("{work_mb}M"), &work.to_string_lossy()],
    )?;
    cmd(
        "mkfs.ext4",
        &[
            "-q",
            "-F",
            "-L",
            "harnessos-work",
            "-d",
            &work_prepared.to_string_lossy(),
            &work.to_string_lossy(),
        ],
    )?;

    log("partitioning target");
    let mut start = 1u64;
    let p1_start = start * 2048;
    let p1_end = p1_start + esp_mb * 2048 - 1;
    start += esp_mb;
    let p2_start = start * 2048;
    let p2_end = p2_start + slot_mb * 2048 - 1;
    start += slot_mb;
    let p3_start = start * 2048;
    let p3_end = p3_start + slot_mb * 2048 - 1;
    start += slot_mb;
    let p4_start = start * 2048;
    let p4_end = p4_start + state_mb * 2048 - 1;
    start += state_mb;
    let p5_start = start * 2048;
    let p5_end = p5_start + model_mb * 2048 - 1;
    start += model_mb;
    let p6_start = start * 2048;
    let p6_end = p6_start + work_mb * 2048 - 1;
    cmd("sgdisk", &["-Z", &options.target.to_string_lossy()])?;
    cmd(
        "sgdisk",
        &[
            "-a",
            "2048",
            "-n",
            &format!("1:{p1_start}:{p1_end}"),
            "-t",
            "1:ef00",
            "-c",
            "1:ESP",
            "-n",
            &format!("2:{p2_start}:{p2_end}"),
            "-t",
            "2:8300",
            "-c",
            "2:HarnessOS A",
            "-n",
            &format!("3:{p3_start}:{p3_end}"),
            "-t",
            "3:8300",
            "-c",
            "3:HarnessOS B",
            "-n",
            &format!("4:{p4_start}:{p4_end}"),
            "-t",
            "4:8300",
            "-c",
            "4:HarnessOS state",
            "-n",
            &format!("5:{p5_start}:{p5_end}"),
            "-t",
            "5:8300",
            "-c",
            "5:HarnessOS model",
            "-n",
            &format!("6:{p6_start}:{p6_end}"),
            "-t",
            "6:8300",
            "-c",
            "6:HarnessOS work",
            "-u",
            &format!("2:{uuid_a}"),
            "-u",
            &format!("3:{uuid_b}"),
            &options.target.to_string_lossy(),
        ],
    )?;

    log("writing images");
    let mut images = vec![
        (esp, 1u64),
        (stage.join("slot-a.img"), 1 + esp_mb),
        (stage.join("slot-b.img"), 1 + esp_mb + slot_mb),
        (state, 1 + esp_mb + slot_mb + slot_mb),
    ];
    if let Some(model_image) = model_image {
        images.push((model_image, 1 + esp_mb + slot_mb + slot_mb + state_mb));
    }
    images.push((work, 1 + esp_mb + slot_mb + slot_mb + state_mb + model_mb));
    for (image, offset_mb) in images {
        cmd(
            "dd",
            &[
                &format!("if={}", image.display()),
                &format!("of={}", options.target.display()),
                "bs=1M",
                &format!("seek={offset_mb}"),
                "conv=notrunc",
                "status=none",
            ],
        )?;
    }
    if direct_model {
        install_model_direct(options, 5, options.include_bundled)?;
    }
    cmd("sync", &[])?;
    cmd("sgdisk", &["-v", &options.target.to_string_lossy()])?;
    println!(
        "installed HarnessOS to {} ({} MiB): ESP, A/B, state, model, work",
        options.target.display(),
        1 + esp_mb + slot_mb + slot_mb + state_mb + model_mb + work_mb + 1
    );
    Ok(())
}

fn partition_device(target: &Path, number: u32) -> PathBuf {
    let text = target.to_string_lossy().to_string();
    if text
        .chars()
        .last()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false)
    {
        PathBuf::from(format!("{text}p{number}"))
    } else {
        PathBuf::from(format!("{text}{number}"))
    }
}

fn install_model_direct(options: &Options, partition: u32, base_image: bool) -> Result<(), String> {
    let device = partition_device(&options.target, partition);
    log(&format!(
        "installing models directly to {}",
        device.display()
    ));
    cmd(
        "blockdev",
        &["--rereadpt", &options.target.to_string_lossy()],
    )?;
    for _ in 0..50 {
        if device.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !device.exists() {
        return Err(format!(
            "model partition {} did not appear",
            device.display()
        ));
    }
    if !base_image {
        cmd(
            "mkfs.ext4",
            &[
                "-q",
                "-F",
                "-m",
                "0",
                "-L",
                "harnessos-models",
                &device.to_string_lossy(),
            ],
        )?;
    }
    let mount = Path::new("/mnt/harness-model");
    fs::create_dir_all(mount).map_err(|err| err.to_string())?;
    cmd(
        "mount",
        &[
            "-t",
            "ext4",
            &device.to_string_lossy(),
            &mount.to_string_lossy(),
        ],
    )?;
    let result = (|| -> Result<(), String> {
        if options.local_models.is_empty() && !options.include_bundled {
            return Err("no local model selected".to_string());
        }
        for file in &options.local_models {
            let name = file
                .file_name()
                .ok_or_else(|| "bad model filename".to_string())?;
            let target = mount.join(name);
            if target.is_file() {
                continue;
            }
            fs::copy(file, &target).map_err(|err| {
                format!(
                    "cannot copy {} to p5 (increase model/disk size): {err}",
                    file.display()
                )
            })?;
        }
        if !options.include_bundled && !options.local_models.is_empty() {
            // The first extra model is also the default local model.
            let first = &options.local_models[0];
            let name = first
                .file_name()
                .ok_or_else(|| "bad model filename".to_string())?;
            let target = mount.join(name);
            verify_model_sha(&target, None)?;
        }
        Ok(())
    })();
    let unmount = cmd("umount", &[&mount.to_string_lossy()]);
    result?;
    unmount?;
    Ok(())
}

fn random_uuid() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes))
        .map_err(|err| format!("cannot read /dev/urandom: {err}"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    ))
}

fn verify_model_sha(path: &Path, expected: Option<&String>) -> Result<(), String> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let output = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|err| format!("sha256sum: {err}"))?;
    let actual = String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    if actual != *expected {
        return Err(format!(
            "model sha256 mismatch: expected {expected}, got {actual}"
        ));
    }
    log("model sha256 verified");
    Ok(())
}

fn finalize_model(
    options: &Options,
    stage: &Path,
    gguf: &Path,
    size: u64,
) -> Result<(PathBuf, u64), String> {
    let model_dir = stage.join("model-root");
    fs::create_dir_all(&model_dir).map_err(|err| err.to_string())?;
    fs::rename(gguf, model_dir.join("model.gguf")).map_err(|err| err.to_string())?;
    let actual_mb = size.div_ceil(MIB) + 16;
    let model_mb = options
        .model_mb
        .map_or(actual_mb, |hint| hint.max(actual_mb));
    let image = stage.join("model.img");
    cmd(
        "truncate",
        &["-s", &format!("{model_mb}M"), &image.to_string_lossy()],
    )?;
    cmd(
        "mkfs.ext4",
        &[
            "-q",
            "-F",
            "-L",
            "harnessos-models",
            "-d",
            &model_dir.to_string_lossy(),
            &image.to_string_lossy(),
        ],
    )?;
    Ok((image, model_mb))
}

fn prepare_model(options: &Options, stage: &Path) -> Result<(PathBuf, u64), String> {
    if !options.local_models.is_empty() {
        return Err("multiple local models require a block target disk".to_string());
    }
    if let Some(file) = options.model_file.as_ref() {
        log(&format!("using local model file {}", file.display()));
        let gguf = stage.join("model.gguf");
        fs::copy(file, &gguf).map_err(|err| {
            format!(
                "cannot stage {}: {err}; installer stages the model in RAM — allocate at least 4–8 GB VM RAM (model 1.9 GB needs 8 GB)",
                file.display()
            )
        })?;
        verify_model_sha(&gguf, options.model_sha256.as_ref())?;
        let size = fs::metadata(&gguf).map_err(|err| err.to_string())?.len();
        return finalize_model(options, stage, &gguf, size);
    }
    let Some(url) = options.model_url.as_ref() else {
        let image = options.artifacts.join("models.img");
        let size = fs::metadata(&image)
            .map_err(|err| format!("models.img: {err}"))?
            .len();
        return Ok((image, size.div_ceil(MIB) + 8));
    };
    log(&format!(
        "downloading model from {url} (timeout {}s)",
        options.download_timeout
    ));
    let gguf = stage.join("model.gguf");
    let timeout = options.download_timeout.to_string();
    cmd(
        "curl",
        &[
            "-fL",
            "--retry",
            "3",
            "--retry-delay",
            "2",
            "--connect-timeout",
            "5",
            "--max-time",
            &timeout,
            "--retry-max-time",
            &timeout,
            "--speed-time",
            "60",
            "--speed-limit",
            "1024",
            "-o",
            &gguf.to_string_lossy(),
            url,
        ],
    )
    .map_err(|err| {
        format!(
            "model download failed or timed out after {} s: {err}; check network/URL",
            options.download_timeout
        )
    })?;
    verify_model_sha(&gguf, options.model_sha256.as_ref())?;
    let size = fs::metadata(&gguf).map_err(|err| err.to_string())?.len();
    finalize_model(options, stage, &gguf, size)
}

fn configure_provider(state: &Path, options: &Options) -> Result<(), String> {
    if options.providers.is_empty() {
        return Ok(());
    }
    let llm_dir = state.join("llm");
    fs::create_dir_all(&llm_dir).map_err(|err| err.to_string())?;
    let overlay_path = llm_dir.join("profiles.json");
    let mut profiles = if overlay_path.is_file() {
        harnessos_llm_config::read_overlay(&overlay_path).unwrap_or_default()
    } else {
        std::collections::BTreeMap::new()
    };
    for provider in &options.providers {
        if provider.key_file.as_os_str().is_empty()
            || provider.passphrase_file.as_os_str().is_empty()
        {
            return Err(format!(
                "provider '{}': key/passphrase file missing",
                provider.name
            ));
        }
        let passphrase = harnessos_secret::read_passphrase_file(&provider.passphrase_file)?;
        let key = fs::read_to_string(&provider.key_file)
            .map_err(|err| format!("provider '{}' key: {err}", provider.name))?;
        let encrypted = harnessos_secret::encrypt(&passphrase, key.trim())?;
        let target = llm_dir.join(format!("{}.key", provider.name));
        fs::write(&target, encrypted).map_err(|err| err.to_string())?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600))
            .map_err(|err| err.to_string())?;
        let base_url = provider.base_url.clone().unwrap_or_default();
        let allow_host = match provider.allow_host.clone() {
            Some(value) if !value.is_empty() => value,
            _ => harnessos_llm_config::allow_host_for(&base_url)?,
        };
        let mut profile = serde_json::json!({
            "protocol": provider.protocol,
            "kind": provider.protocol,
            "base_url": base_url,
            "key_file": target.to_string_lossy(),
            "allow_host": allow_host,
            "data_egress": true,
            "timeout_s": 120,
            "input_cost_per_mtok": 0.0,
            "output_cost_per_mtok": 0.0,
            "retries": 2,
            "retry_backoff_ms": 300,
            "thinking": "default"
        });
        if let Some(model) = provider.model.as_ref() {
            profile["model"] = serde_json::Value::String(model.clone());
        }
        if let Some(label) = provider.provider.as_deref() {
            let label = harnessos_llm_config::sanitize_provider(label);
            if !label.is_empty() {
                profile["provider"] = serde_json::Value::String(label);
            }
        }
        harnessos_llm_config::validate(&provider.name, &profile)?;
        profiles.insert(provider.name.clone(), profile);
    }
    harnessos_llm_config::write_overlay(&overlay_path, &profiles)
}

fn configure_guest(rootfs: &Path, options: &Options, _stage: &Path) -> Result<(), String> {
    fs::write(
        rootfs.join("etc/hostname"),
        format!("{}\n", options.hostname),
    )
    .map_err(|err| format!("cannot write hostname: {err}"))?;
    let harness_cfg = rootfs.join("etc/harness.toml");
    if let Ok(text) = fs::read_to_string(&harness_cfg) {
        let patched = text
            .lines()
            .map(|line| {
                let trimmed = line.trim_start();
                let replacement = if trimmed.starts_with("name = ") {
                    Some(format!("name = \"{}\"", options.model_name))
                } else if trimmed.starts_with("path = ") {
                    Some(format!("path = \"{}\"", options.model_path))
                } else if trimmed.starts_with("ctx = ") {
                    Some(format!("ctx = {}", options.model_ctx))
                } else if trimmed.starts_with("threads = ") {
                    Some(format!("threads = {}", options.model_threads))
                } else if trimmed.starts_with("mem_budget_mb = ") {
                    Some(format!("mem_budget_mb = {}", options.model_mem_mb))
                } else {
                    None
                };
                replacement.unwrap_or_else(|| line.to_string())
            })
            .collect::<Vec<_>>()
            .join("\n");
        let _ = fs::write(&harness_cfg, patched + "\n");
    }
    let llmgw_path = rootfs.join("etc/llmgw.json");
    if let Ok(text) = fs::read_to_string(&options.llmgw_default) {
        let _ = fs::write(&llmgw_path, text);
    }
    if let Some(key_file) = options.ssh_key.as_ref() {
        let key = fs::read_to_string(key_file)
            .map_err(|err| format!("cannot read {}: {err}", key_file.display()))?;
        let dir = rootfs.join("root/.ssh");
        fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
            .map_err(|err| err.to_string())?;
        let target = dir.join("authorized_keys");
        fs::write(&target, key.trim()).map_err(|err| err.to_string())?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600))
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn parse_args() -> Result<Options, String> {
    let mut options = Options {
        target: PathBuf::new(),
        artifacts: PathBuf::from("image/out"),
        grub_cfg: PathBuf::from(DEFAULT_GRUB_CFG),
        force: false,
        yes: false,
        smoke: false,
        esp_mb: 64,
        slot_mb: 256,
        state_mb: 128,
        work_mb: 512,
        model_mb: None,
        dry_run: false,
        state_luks_image: None,
        hostname: "harnessos".to_string(),
        ssh_key: None,
        model_url: None,
        model_file: None,
        download_timeout: 1800,
        model_sha256: None,

        llmgw_default: PathBuf::from("image/llmgw/default.json"),
        model_name: "qwen3-0.6b-local".to_string(),
        model_ctx: 8192,
        model_mem_mb: 2048,
        model_threads: 2,
        console: "both".to_string(),
        default_profile: String::new(),
        providers: Vec::new(),
        include_bundled: false,
        local_models: Vec::new(),
        model_path: "/models/model.gguf".to_string(),
    };
    let mut args = env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--target" => options.target = PathBuf::from(next(&mut args, "--target")?),
            "--artifacts" => options.artifacts = PathBuf::from(next(&mut args, "--artifacts")?),
            "--grub-cfg" => options.grub_cfg = PathBuf::from(next(&mut args, "--grub-cfg")?),
            "--force" => options.force = true,
            "--yes" => options.yes = true,
            "--smoke" => options.smoke = true,
            "--esp-mb" => options.esp_mb = parse_u64(&next(&mut args, "--esp-mb")?)?,
            "--slot-mb" => options.slot_mb = parse_u64(&next(&mut args, "--slot-mb")?)?,
            "--state-mb" => options.state_mb = parse_u64(&next(&mut args, "--state-mb")?)?,
            "--work-mb" => options.work_mb = parse_u64(&next(&mut args, "--work-mb")?)?,
            "--model-mb" => options.model_mb = Some(parse_u64(&next(&mut args, "--model-mb")?)?),
            "--dry-run" => options.dry_run = true,
            "--state-luks-image" => {
                options.state_luks_image =
                    Some(PathBuf::from(next(&mut args, "--state-luks-image")?))
            }
            "--hostname" => options.hostname = next(&mut args, "--hostname")?,
            "--ssh-key-file" => {
                options.ssh_key = Some(PathBuf::from(next(&mut args, "--ssh-key-file")?))
            }
            "--model-url" => options.model_url = Some(next(&mut args, "--model-url")?),
            "--model-file" => {
                options.model_file = Some(PathBuf::from(next(&mut args, "--model-file")?))
            }
            "--download-timeout" => {
                options.download_timeout = parse_u64(&next(&mut args, "--download-timeout")?)?
            }
            "--model-sha256" => options.model_sha256 = Some(next(&mut args, "--model-sha256")?),
            "--provider" => {
                options.providers.push(CloudProvider {
                    name: next(&mut args, "--provider")?,
                    protocol: "openai".to_string(),
                    provider: None,
                    key_file: PathBuf::new(),
                    passphrase_file: PathBuf::new(),
                    model: None,
                    base_url: None,
                    allow_host: None,
                });
            }
            "--provider-protocol" => {
                let value = next(&mut args, "--provider-protocol")?;
                let provider = options
                    .providers
                    .last_mut()
                    .ok_or_else(|| "--provider-protocol before --provider".to_string())?;
                provider.protocol = value;
            }
            "--provider-label" => {
                let value = next(&mut args, "--provider-label")?;
                let provider = options
                    .providers
                    .last_mut()
                    .ok_or_else(|| "--provider-label before --provider".to_string())?;
                provider.provider = Some(value);
            }
            "--provider-key-file" => {
                let value = PathBuf::from(next(&mut args, "--provider-key-file")?);
                let provider = options
                    .providers
                    .last_mut()
                    .ok_or_else(|| "--provider-key-file before --provider".to_string())?;
                provider.key_file = value;
            }
            "--provider-model" => {
                let value = next(&mut args, "--provider-model")?;
                let provider = options
                    .providers
                    .last_mut()
                    .ok_or_else(|| "--provider-model before --provider".to_string())?;
                provider.model = Some(value);
            }
            "--provider-base-url" => {
                let value = next(&mut args, "--provider-base-url")?;
                let provider = options
                    .providers
                    .last_mut()
                    .ok_or_else(|| "--provider-base-url before --provider".to_string())?;
                provider.base_url = Some(value);
            }
            "--provider-allow-host" => {
                let value = next(&mut args, "--provider-allow-host")?;
                let provider = options
                    .providers
                    .last_mut()
                    .ok_or_else(|| "--provider-allow-host before --provider".to_string())?;
                provider.allow_host = Some(value);
            }
            "--passphrase-file" => {
                let value = PathBuf::from(next(&mut args, "--passphrase-file")?);
                let provider = options
                    .providers
                    .last_mut()
                    .ok_or_else(|| "--passphrase-file before --provider".to_string())?;
                provider.passphrase_file = value;
            }
            "--llmgw-default" => {
                options.llmgw_default = PathBuf::from(next(&mut args, "--llmgw-default")?)
            }
            "--include-bundled" => options.include_bundled = true,
            // Deprecated alias kept for existing installer media scripts.
            "--include-smollm2" => options.include_bundled = true,
            "--local-model" => options
                .local_models
                .push(PathBuf::from(next(&mut args, "--local-model")?)),
            "--model-path" => options.model_path = next(&mut args, "--model-path")?,
            "--model-name" => options.model_name = next(&mut args, "--model-name")?,
            "--model-ctx" => options.model_ctx = parse_u64(&next(&mut args, "--model-ctx")?)?,
            "--model-mem-mb" => {
                options.model_mem_mb = parse_u64(&next(&mut args, "--model-mem-mb")?)?
            }
            "--model-threads" => {
                options.model_threads = parse_u64(&next(&mut args, "--model-threads")?)?
            }
            "--console" => options.console = next(&mut args, "--console")?,
            "--default-profile" => options.default_profile = next(&mut args, "--default-profile")?,
            "--help" | "-h" => {
                println!("usage: harness-install --target /dev/disk [--artifacts DIR] [--force] [--yes] [--smoke] [--work-mb N] [--dry-run] [--state-luks-image FILE]");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    if options.target.as_os_str().is_empty() {
        return Err("--target is required".to_string());
    }
    if options.esp_mb < 16 {
        return Err("--esp-mb must be at least 16".to_string());
    }
    if options.slot_mb < 64 {
        return Err("--slot-mb must be at least 64".to_string());
    }
    if options.state_mb < 16 {
        return Err("--state-mb must be at least 16".to_string());
    }
    if options.work_mb < 16 {
        return Err("--work-mb must be at least 16".to_string());
    }
    Ok(options)
}

fn next(args: &mut impl Iterator<Item = String>, name: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{name} needs a value"))
}

fn parse_u64(value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("invalid number '{value}'"))
}

fn target_size(target: &Path) -> Result<u64, String> {
    if let Ok(meta) = fs::metadata(target) {
        if meta.is_file() {
            return Ok(meta.len());
        }
    }
    let output = Command::new("blockdev")
        .args(["--getsize64", &target.to_string_lossy()])
        .output()
        .map_err(|err| format!("cannot determine target size: {err}"))?;
    if !output.status.success() {
        return Err(format!("cannot determine size of {}", target.display()));
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .map_err(|_| "invalid target size".to_string())
}

fn mounted_block_device(target: &Path) -> bool {
    let Ok(meta) = fs::metadata(target) else {
        return false;
    };
    if !meta.file_type().is_block_device() {
        return false;
    }
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else {
        return false;
    };
    let name = target.to_string_lossy();
    mounts.lines().any(|line| {
        line.split_whitespace()
            .next()
            .map(|device| device == name || device.starts_with(&format!("{name}")))
            .unwrap_or(false)
    })
}

fn has_partitions(target: &Path) -> bool {
    let Ok(output) = Command::new("sgdisk")
        .args(["-p", &target.to_string_lossy()])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut after_header = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("Number") {
            after_header = true;
            continue;
        }
        if after_header && trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

fn cmd(program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|err| format!("cannot run {program}: {err}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{program} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

fn log(message: &str) {
    println!("harness-install: {message}");
}
