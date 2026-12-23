//! pid1 — PID 1 for HarnessOS.
//!
//! Boot contract (stage 1):
//!   1. mount `/proc`, `/sys`, `/dev` (devtmpfs), `/dev/pts`, `/dev/shm`, `/run`, `/tmp`;
//!      plus efivarfs (best effort, EFI boots only) for the anti-rollback counter;
//!   2. mount cgroup2 and create `/sys/fs/cgroup/harness/{system,llm,tools}`;
//!   3. set the hostname from `/etc/hostname`;
//!   4. start `harnessd` and supervise it (restart with exponential backoff);
//!   5. reap orphaned children and run a watchdog on `/run/harness/heartbeat`;
//!   6. on SIGTERM/SIGINT/SIGPWR: stop children, sync, power off;
//!   7. in smoke mode (`harnessos.smoke=1`): print markers, verify harnessd,
//!      power off — this is what the QEMU smoke test asserts.
//!
//! Kernel command line parameters:
//!   harnessos.smoke=1       smoke mode (boot, report, power off)
//!   harnessos.watchdog=300  heartbeat timeout in seconds (default 300)
//!   harnessos.console=80x24 serial console columns/rows for readline (80x24)

// Logging must never panic: pid1 is built with `panic = "abort"` and a full
// filesystem turns `println!`/`eprintln!` into ENOSPC -> abort, which would
// take the whole system down. These macros ignore write errors.
#[allow(unused_macros)]
macro_rules! print {
    ($($arg:tt)*) => {{
        $crate::say(format_args!($($arg)*))
    }};
}

#[allow(unused_macros)]
macro_rules! println {
    () => {{
        $crate::say(format_args!("\n"))
    }};
    ($($arg:tt)*) => {{
        $crate::say(format_args!(concat!("{}", "\n"), format_args!($($arg)*)))
    }};
}

#[allow(unused_macros)]
macro_rules! eprintln {
    () => {{
        $crate::say_err(format_args!("\n"))
    }};
    ($($arg:tt)*) => {{
        $crate::say_err(format_args!(concat!("{}", "\n"), format_args!($($arg)*)))
    }};
}

/// Best-effort stdout write (ignores ENOSPC/closed pipes).
pub fn say(args: std::fmt::Arguments<'_>) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(args);
    let _ = out.flush();
}

/// Best-effort stderr write.
pub fn say_err(args: std::fmt::Arguments<'_>) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_fmt(args);
    let _ = err.flush();
}

use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HARNESSD: &str = "/usr/lib/harness/harnessd";
const CONFIG: &str = "/etc/harness.toml";
const RUN_DIR: &str = "/run/harness";
const HEARTBEAT: &str = "/run/harness/heartbeat";
const READY: &str = "/run/harness/ready";
const LLM_READY: &str = "/run/harness/llm_ready";
const ESP_DEVICES: &[&str] = &["/dev/vda1", "/dev/sda1"];
const ESP_MOUNT: &str = "/boot";
const GRUBENV_PATH: &str = "/boot/EFI/BOOT/grubenv";
const GRUBENV_SIZE: usize = 1024;
const GRUBENV_SIGNATURE: &str = "# GRUB Environment Block\n";
const STATE_DEVICES: &[&str] = &["/dev/vda4", "/dev/sda4", "/dev/vdc"];
const WORK_DEVICES: &[&str] = &["/dev/vda6", "/dev/sda6"];
const SHELL: &str = "/bin/sh";
const CGROUP_ROOT: &str = "/sys/fs/cgroup";
const CGROUP_HARNESS: &str = "/sys/fs/cgroup/harness";
const DEFAULT_WATCHDOG_S: u64 = 300;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static SMOKE_MODE: AtomicBool = AtomicBool::new(false);
static CONSOLE_QUIET: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: libc::c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

fn main() {
    log(&format!("HarnessOS {VERSION} (pid {})", std::process::id()));
    install_signal_handlers();

    // /proc must be mounted before the kernel command line can be read.
    let mounts_ok = setup_mounts();
    link_std_devices();
    let efivars_state = mount_efivarfs();
    harden_sysctls();
    let net_ok = bring_up_loopback();
    let cmdline = read_cmdline();
    let smoke = is_smoke(&cmdline);
    SMOKE_MODE.store(smoke, Ordering::SeqCst);
    let watchdog_s = watchdog_seconds(&cmdline);

    let cgroups_ok = setup_cgroups();
    let model_state = mount_model_layer();
    install_state_key();
    let state_state = mount_state_layer();
    let _work_state = mount_work_layer();
    let esp_state = mount_esp();
    prepare_ssh();
    install_llm_keys();
    network_up();
    set_hostname();
    let _ = fs::create_dir_all(RUN_DIR);

    let child = spawn_harnessd();

    if smoke {
        println!(
            "HARNESSOS_PID1: mounts={} net={} cgroup2={} model={} state={} esp={} efivars={}",
            ok_str(mounts_ok),
            ok_str(net_ok),
            ok_str(cgroups_ok),
            model_state,
            state_state,
            esp_state,
            efivars_state
        );
        smoke_mode(child, llm_timeout_seconds(&cmdline));
    }

    if !smoke {
        // Keep the interactive console clean: after setup, kernel messages and
        // service output go to logs, not over the shell prompt.
        let _ = fs::write("/proc/sys/kernel/printk", "1 4 1 7\n");
        CONSOLE_QUIET.store(true, Ordering::SeqCst);
        spawn_console();
        spawn_tty0_console();
        // Commit the boot only after the LLM self-test succeeded; a crash or
        // power loss before this leaves boot_success=0 so GRUB can roll back.
        let llm_timeout = llm_timeout_seconds(&cmdline);
        std::thread::spawn(move || {
            if wait_for_file(
                LLM_READY,
                Duration::from_secs(llm_timeout),
                None::<&mut Child>,
            ) {
                commit_boot_success();
            } else {
                log("boot commit: LLM not ready, boot marker stays absent");
            }
        });
    }

    match child {
        Some(child) => supervise(Some(child), watchdog_s),
        None => {
            log("harnessd unavailable: console only");
            wait_forever()
        }
    }

    poweroff();
}

// ---------------------------------------------------------------------------
// Boot steps
// ---------------------------------------------------------------------------

fn setup_mounts() -> bool {
    const MOUNTS: [(&str, &str, &str); 7] = [
        ("proc", "/proc", "proc"),
        ("sysfs", "/sys", "sysfs"),
        ("devtmpfs", "/dev", "devtmpfs"),
        ("devpts", "/dev/pts", "devpts"),
        ("tmpfs", "/dev/shm", "tmpfs"),
        ("tmpfs", "/run", "tmpfs"),
        ("tmpfs", "/tmp", "tmpfs"),
    ];

    let mut ok = true;
    for (source, target, fstype) in MOUNTS {
        if fs::create_dir_all(target).is_err() {
            log(&format!("mount: cannot create {target}"));
            ok = false;
            continue;
        }
        match mount_fs(source, target, fstype) {
            Ok(()) => {}
            Err(code) if code == libc::EBUSY => {}
            Err(code) => {
                log(&format!("mount {target} ({fstype}) failed: errno {code}"));
                ok = false;
            }
        }
    }
    log(&format!("mounts: {}", ok_str(ok)));
    ok
}

/// Create the standard /dev/fd, /dev/stdin, /dev/stdout and /dev/stderr
/// symlinks. pid1 mounts a fresh devtmpfs over /dev and devtmpfs does not
/// create them; without /dev/fd, bash process substitution (`cat <(cmd)`) and
/// many scripts fail with "No such file or directory".
fn link_std_devices() {
    const LINKS: [(&str, &str); 4] = [
        ("/dev/fd", "/proc/self/fd"),
        ("/dev/stdin", "/proc/self/fd/0"),
        ("/dev/stdout", "/proc/self/fd/1"),
        ("/dev/stderr", "/proc/self/fd/2"),
    ];
    for (path, target) in LINKS {
        let _ = fs::remove_file(path);
        if let Err(err) = std::os::unix::fs::symlink(target, path) {
            log(&format!("dev: cannot link {path} -> {target}: {err}"));
        }
    }
}

/// Mount efivarfs so privileged userspace can read/write the UEFI
/// anti-rollback counter (HarnessSecurityVersion). Best effort: on a
/// non-EFI boot the mount point simply does not exist and OTA falls back
/// to the state-partition counter. Requires CONFIG_EFIVAR_FS=y.
fn mount_efivarfs() -> &'static str {
    const EFIVARFS_DIR: &str = "/sys/firmware/efi/efivars";
    if !Path::new("/sys/firmware/efi").is_dir() {
        log("efivarfs: no EFI runtime (non-EFI boot), skipped");
        return "absent";
    }
    if fs::create_dir_all(EFIVARFS_DIR).is_err() {
        log("efivarfs: cannot create mount point");
        return "fail";
    }
    match mount_fs("efivarfs", EFIVARFS_DIR, "efivarfs") {
        Ok(()) | Err(libc::EBUSY) => {
            log(&format!("efivarfs: mounted at {EFIVARFS_DIR}"));
            "ok"
        }
        Err(code) => {
            log(&format!("efivarfs: mount failed: errno {code}"));
            "fail"
        }
    }
}

/// Bring the loopback interface up.
///
/// The guest has no network manager: without this, harnessd cannot reach
/// llama-server on 127.0.0.1:8080 even though the server is listening.
fn bring_up_loopback() -> bool {
    // SAFETY: standard socket/ioctl calls on a zeroed ifreq whose ifr_name is
    // filled with "lo"; all pointers refer to live stack values.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        if fd < 0 {
            log("net: cannot open socket");
            return false;
        }

        let mut ifr: libc::ifreq = std::mem::zeroed();
        for (index, byte) in b"lo".iter().enumerate() {
            ifr.ifr_name[index] = *byte as libc::c_char;
        }
        ifr.ifr_ifru.ifru_flags =
            (libc::IFF_UP | libc::IFF_RUNNING | libc::IFF_LOOPBACK) as libc::c_short;

        let rc = libc::ioctl(fd, libc::SIOCSIFFLAGS as _, &ifr);
        libc::close(fd);
        if rc == 0 {
            log("net: lo up");
            true
        } else {
            log(&format!(
                "net: cannot bring lo up: errno {}",
                io::Error::last_os_error().raw_os_error().unwrap_or(-1)
            ));
            false
        }
    }
}

fn setup_cgroups() -> bool {
    if fs::create_dir_all(CGROUP_ROOT).is_err() {
        log("cgroup2: cannot create mount point");
        return false;
    }
    match mount_fs("none", CGROUP_ROOT, "cgroup2") {
        Ok(()) | Err(libc::EBUSY) => {}
        Err(code) => {
            log(&format!("cgroup2: mount failed: errno {code}"));
            return false;
        }
    }

    for name in ["system", "llm", "tools"] {
        if fs::create_dir_all(format!("{CGROUP_HARNESS}/{name}")).is_err() {
            log(&format!("cgroup2: cannot create harness/{name}"));
            return false;
        }
    }

    // Enable controllers at the root and in the harness cgroup so that leaf
    // cgroups (per-tool) can carry cpu/memory/pids limits.
    let mut enabled = Vec::new();
    for controller in ["cpu", "memory", "pids", "io"] {
        if write_control(CGROUP_ROOT, controller) {
            enabled.push(controller);
        }
    }
    for controller in ["cpu", "memory", "pids"] {
        let _ = write_control(CGROUP_HARNESS, controller);
    }

    // Move PID 1 out of the root cgroup: cgroup2 forbids internal processes in
    // cgroups that distribute controllers.
    let _ = fs::write(
        format!("{CGROUP_HARNESS}/system/cgroup.procs"),
        std::process::id().to_string(),
    );

    log(&format!(
        "cgroup2: mounted, controllers={}",
        if enabled.is_empty() {
            "none".to_string()
        } else {
            enabled.join(",")
        }
    ));
    !enabled.is_empty()
}

fn write_control(cgroup: &str, controller: &str) -> bool {
    fs::write(
        format!("{cgroup}/cgroup.subtree_control"),
        format!("+{controller}"),
    )
    .is_ok()
}

fn set_hostname() {
    let Ok(contents) = fs::read_to_string("/etc/hostname") else {
        return;
    };
    let hostname = contents.trim();
    if hostname.is_empty() {
        return;
    }
    let bytes = hostname.as_bytes();
    // SAFETY: pointer/length refer to a live slice; sethostname copies the data.
    let rc = unsafe { libc::sethostname(bytes.as_ptr() as *const libc::c_char, bytes.len()) };
    if rc == 0 {
        log(&format!("hostname: {hostname}"));
    }
}

// ---------------------------------------------------------------------------
// Smoke mode
// ---------------------------------------------------------------------------

fn smoke_mode(mut child: Option<Child>, llm_timeout_s: u64) -> ! {
    let ready = wait_for_file(READY, Duration::from_secs(10), child.as_mut());
    let harnessd_state = match (&child, ready) {
        (None, _) => "missing",
        (Some(_), true) => "ready",
        (Some(_), false) => "timeout",
    };

    let llm_ready = ready
        && wait_for_file(
            LLM_READY,
            Duration::from_secs(llm_timeout_s),
            child.as_mut(),
        );
    if llm_ready {
        commit_boot_success();
    }
    let llm_state = if !ready {
        "skipped"
    } else if llm_ready {
        "ready"
    } else {
        "timeout"
    };

    if let Ok(sample) = fs::read_to_string(LLM_READY) {
        let sample = sample.trim();
        if !sample.is_empty() {
            println!("HARNESSOS_LLM: {sample}");
        }
    }

    println!("HARNESSOS_SMOKE: harnessd={harnessd_state} llm={llm_state}");
    println!("HARNESSOS_READY");
    let _ = io::stdout().flush();
    std::thread::sleep(Duration::from_millis(300));

    stop_child(&mut child);
    let _ = fs::remove_file(READY);
    poweroff()
}

fn wait_for_file(path: &str, timeout: Duration, mut child: Option<&mut Child>) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if Path::new(path).is_file() {
            return true;
        }
        if let Some(handle) = child.as_mut() {
            if let Ok(Some(_)) = (*handle).try_wait() {
                return false;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Create the SSH directories and copy the operator key from the state layer.
///
/// Remote login is key-only; without `/var/lib/harness/ssh/authorized_keys`
/// every SSH attempt is rejected.
fn prepare_ssh() {
    let state = Path::new("/var/lib/harness/ssh");
    let _ = fs::create_dir_all(state);
    let _ = fs::set_permissions(state, fs::Permissions::from_mode(0o700));
    let dropbear = state.join("dropbear");
    let _ = fs::create_dir_all(&dropbear);
    let _ = fs::set_permissions(&dropbear, fs::Permissions::from_mode(0o700));

    let root_ssh = Path::new("/root/.ssh");
    let _ = fs::create_dir_all(root_ssh);
    let _ = fs::set_permissions(root_ssh, fs::Permissions::from_mode(0o700));

    let source = state.join("authorized_keys");
    let target = root_ssh.join("authorized_keys");
    if source.is_file() {
        match fs::copy(&source, &target) {
            Ok(_) => {
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
                log("ssh: authorized_keys installed");
            }
            Err(err) => log(&format!("ssh: cannot install authorized_keys: {err}")),
        }
    } else {
        let _ = fs::remove_file(&target);
        log("ssh: no authorized_keys in state (key-only, logins rejected)");
    }
}

/// Install ephemeral LLM API keys from QEMU fw_cfg into tmpfs.
///
/// QEMU `-fw_cfg name=opt/harnessos/llm-key-<profile>,file=<path>` exposes the
/// key only in the guest's fw_cfg; pid1 copies it to /run (tmpfs, 0600), so the
/// key never lands on a persistent disk.
/// Best-effort kernel hardening. Some keys may be absent or read-only on
/// older kernels; failures are not fatal but are not silently hidden either.
fn harden_sysctls() {
    let settings = [
        ("kernel/kptr_restrict", "2"),
        ("kernel/dmesg_restrict", "1"),
        ("kernel/yama/ptrace_scope", "3"),
        ("kernel/unprivileged_bpf_disabled", "2"),
        ("kernel/perf_event_paranoid", "3"),
        ("kernel/kexec_load_disabled", "1"),
        ("kernel/randomize_va_space", "2"),
        ("vm/mmap_min_addr", "65536"),
        ("fs/protected_hardlinks", "1"),
        ("fs/protected_symlinks", "1"),
        ("fs/protected_fifos", "2"),
        ("fs/protected_regular", "2"),
        ("net/ipv4/ip_forward", "0"),
        ("net/ipv4/conf/all/accept_redirects", "0"),
        ("net/ipv4/conf/default/accept_redirects", "0"),
        ("net/ipv4/conf/all/send_redirects", "0"),
        ("net/ipv4/conf/default/send_redirects", "0"),
        ("net/ipv4/tcp_syncookies", "1"),
    ];
    let mut applied = 0u32;
    let mut failed = 0u32;
    for (key, value) in settings {
        let path = format!("/proc/sys/{key}");
        match fs::write(&path, value) {
            Ok(()) => applied += 1,
            Err(_) => failed += 1,
        }
    }
    log(&format!(
        "sysctl: hardened {applied} setting(s), {failed} unavailable"
    ));
}

fn install_llm_keys() {
    let base = Path::new("/sys/firmware/qemu_fw_cfg/by_name/opt/harnessos");
    if !base.exists() {
        return;
    }
    let key_dir = Path::new("/run/harness/llm");
    let _ = fs::create_dir_all(key_dir);
    let _ = fs::set_permissions(key_dir, fs::Permissions::from_mode(0o700));
    let mut installed = 0u32;
    scan_llm_keys(base, key_dir, 0, &mut installed);
    if installed > 0 {
        log(&format!(
            "llm: {installed} ephemeral key(s) installed from fw_cfg"
        ));
    }
}

fn scan_llm_keys(dir: &Path, key_dir: &Path, depth: usize, installed: &mut u32) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if name == "llm-passphrase" {
            if let Ok(passphrase) = fs::read(path.join("raw")) {
                let target = key_dir.join("passphrase");
                if let Ok(mut file) = fs::File::create(&target) {
                    use std::io::Write;
                    if file.write_all(&passphrase).is_ok() {
                        let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
                        *installed += 1;
                    }
                }
            }
            continue;
        }
        if let Some(profile) = name.strip_prefix("llm-key-") {
            if profile.is_empty() {
                continue;
            }
            let Ok(key) = fs::read(path.join("raw")) else {
                continue;
            };
            let target = key_dir.join(format!("{profile}.key"));
            let Ok(mut file) = fs::File::create(&target) else {
                continue;
            };
            use std::io::Write;
            if file.write_all(&key).is_ok() {
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
                *installed += 1;
            }
        } else {
            scan_llm_keys(&path, key_dir, depth + 1, installed);
        }
    }
}

/// Bring up the QEMU user-mode network with a static address.
///
/// The release/VM path uses QEMU user networking (10.0.2.0/24, gateway
/// 10.0.2.2, DNS 10.0.2.3) plus a hostfwd for SSH. Bare-metal DHCP is a
/// separate follow-up; tools still run with net=false by default.
fn network_up() {
    let interfaces: Vec<String> = fs::read_dir("/sys/class/net")
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| name != "lo")
                .collect()
        })
        .unwrap_or_default();
    let Some(interface) = interfaces.first() else {
        log("network: no non-loopback interface");
        return;
    };
    let mode = cmdline_value("harnessos.net").unwrap_or_else(|| "auto".to_string());
    let _ = Command::new("/bin/busybox")
        .args(["ip", "link", "set", interface, "up"])
        .status();
    if mode != "static" && dhcp_up(interface) && interface_has_ipv4(interface) {
        log(&format!(
            "network: {interface} DHCP lease applied (mode={mode})"
        ));
        return;
    }
    if mode == "dhcp" || mode == "none" {
        log(&format!(
            "network: no DHCP lease (mode={mode}); network left unconfigured"
        ));
        return;
    }
    static_network_up(interface);
}

fn interface_has_ipv4(interface: &str) -> bool {
    Command::new("/bin/busybox")
        .args(["ip", "-4", "addr", "show", "dev", interface])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).contains("inet "))
        .unwrap_or(false)
}

fn dhcp_up(interface: &str) -> bool {
    let Ok(mut child) = Command::new("/bin/busybox")
        .args([
            "udhcpc",
            "-i",
            interface,
            "-n",
            "-q",
            "-t",
            "4",
            "-T",
            "3",
            "-s",
            "/etc/udhcpc.script",
        ])
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                log("network: udhcpc timed out");
                return false;
            }
            Err(err) => {
                log(&format!("network: udhcpc wait failed: {err}"));
                return false;
            }
        }
    }
}

fn static_network_up(interface: &str) {
    let run = |args: &[&str]| {
        let _ = Command::new("/bin/busybox").args(args).status();
    };
    run(&["ip", "link", "set", interface, "up"]);
    run(&["ip", "addr", "add", "10.0.2.15/24", "dev", interface]);
    run(&[
        "ip", "route", "add", "default", "via", "10.0.2.2", "dev", interface,
    ]);
    match fs::write("/etc/resolv.conf", "nameserver 10.0.2.3\n") {
        Ok(()) => log(&format!(
            "network: {interface} static 10.0.2.15/24, gw 10.0.2.2"
        )),
        Err(err) => log(&format!("network: cannot write resolv.conf: {err}")),
    }
}

fn cmdline_value(key: &str) -> Option<String> {
    let cmdline = read_cmdline();
    let prefix = format!("{key}=");
    cmdline
        .split_whitespace()
        .find_map(|part| part.strip_prefix(&prefix))
        .map(ToString::to_string)
}

/// Mount the UEFI ESP (/dev/vda1, vfat) at /boot so pid1 can update grubenv.
fn mount_esp() -> &'static str {
    let Some(device) = ESP_DEVICES.iter().find(|device| Path::new(device).exists()) else {
        log("esp: neither /dev/vda1 nor /dev/sda1 present");
        return "absent";
    };
    if fs::create_dir_all(ESP_MOUNT).is_err() {
        log("esp: cannot create /boot");
        return "fail";
    }
    match mount_fs(device, ESP_MOUNT, "vfat") {
        Ok(()) | Err(libc::EBUSY) => {
            log(&format!("esp: {device} mounted at /boot"));
            "ok"
        }
        Err(code) => {
            log(&format!("esp: mount failed: errno {code}"));
            "fail"
        }
    }
}

fn grubenv_parse(data: &[u8]) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for line in String::from_utf8_lossy(data).lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            values.insert(key.to_string(), value.to_string());
        }
    }
    values
}

fn grubenv_render(values: &BTreeMap<String, String>) -> Vec<u8> {
    let mut body = String::from(GRUBENV_SIGNATURE);
    for (key, value) in values {
        body.push_str(key);
        body.push('=');
        body.push_str(value);
        body.push('\n');
    }
    let mut bytes = body.into_bytes();
    bytes.truncate(GRUBENV_SIZE);
    while bytes.len() < GRUBENV_SIZE {
        bytes.push(b'#');
    }
    bytes
}

fn grubenv_set(path: &Path, key: &str, value: &str) -> Result<(), String> {
    if key.is_empty() || key.contains('=') || key.contains('\n') || value.contains('\n') {
        return Err(format!("invalid grubenv entry {key}={value}"));
    }
    let mut values = match fs::read(path) {
        Ok(data) => grubenv_parse(&data),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };
    values.insert(key.to_string(), value.to_string());
    let mut file =
        fs::File::create(path).map_err(|err| format!("cannot create {}: {err}", path.display()))?;
    file.write_all(&grubenv_render(&values))
        .and_then(|_| file.sync_all())
        .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    // FAT writes must reach the block device before poweroff; grubenv is
    // consumed by the bootloader, which never sees our page cache.
    unsafe {
        libc::sync();
    }
    Ok(())
}

/// Mark the boot healthy in grubenv after harnessd + LLM self-test succeeded.
fn commit_efi_success() {
    let _ = std::fs::write("/boot/EFI/BOOT/ota-success", b"1\n");
}

fn commit_boot_success() {
    if mount_esp() != "ok" {
        log("boot commit: ESP unavailable; boot_success stays 0");
        return;
    }
    match grubenv_set(Path::new(GRUBENV_PATH), "boot_success", "1") {
        Ok(()) => {
            commit_efi_success();
            log("boot commit: boot_success=1");
        }
        Err(err) => log(&format!("boot commit failed: {err}")),
    }
}

/// Mount the model layer (/dev/vdb, ext4) at /models.
///
/// Returns "ok", "absent" (no second disk attached) or "fail".
fn mount_model_layer() -> &'static str {
    // Separate virtio model disk (x86 QEMU release) or model partition p5
    // on the single installed PC disk.
    let devices = ["/dev/vdb", "/dev/vda5", "/dev/sda5"];
    let mut device = None;
    for _ in 0..50 {
        if let Some(found) = devices.iter().find(|device| Path::new(device).exists()) {
            device = Some(*found);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(device) = device else {
        log("model layer: neither /dev/vdb nor /dev/vda5 present");
        return "absent";
    };
    if fs::create_dir_all("/models").is_err() {
        log("model layer: cannot create /models");
        return "fail";
    }
    match mount_fs(device, "/models", "ext4") {
        Ok(()) | Err(libc::EBUSY) => {
            log(&format!("model layer: mounted at /models from {device}"));
            "ok"
        }
        Err(code) => {
            log(&format!("model layer: {device} mount failed: errno {code}"));
            "fail"
        }
    }
}

/// Mount the shared state layer (/dev/vdc, ext4) at /var/lib/harness.
///
/// Returns "ok", "absent" or "fail". Sessions, audit and user tools live here,
/// so they survive A/B slot switches.
fn fw_cfg_raw(name: &str) -> Option<Vec<u8>> {
    let path = format!("/sys/firmware/qemu_fw_cfg/by_name/opt/harnessos/{name}/raw");
    fs::read(path).ok()
}

/// State-encryption key is injected via QEMU fw_cfg, never stored on disk.
fn install_state_key() {
    let Some(key) = fw_cfg_raw("state-key") else {
        return;
    };
    if key.is_empty() {
        return;
    }
    let _ = fs::create_dir_all("/run/harness");
    let path = "/run/harness/state.key";
    match fs::write(path, &key) {
        Ok(()) => {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
            log("state layer: encryption key installed from fw_cfg");
        }
        Err(err) => log(&format!("state layer: cannot store fw_cfg key: {err}")),
    }
}

fn is_luks(device: &str) -> bool {
    let Ok(mut file) = fs::File::open(device) else {
        return false;
    };
    let mut magic = [0u8; 6];
    file.read_exact(&mut magic).is_ok() && &magic == b"LUKS\xBA\xBE"
}

fn mount_state_layer() -> &'static str {
    let mut device = None;
    for _ in 0..50 {
        if let Some(found) = STATE_DEVICES
            .iter()
            .find(|device| Path::new(device).exists())
        {
            device = Some(*found);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(device) = device else {
        log("state layer: no state device present (tried /dev/vda4, /dev/vdc)");
        return "absent";
    };
    if fs::create_dir_all("/var/lib/harness").is_err() {
        log("state layer: cannot create /var/lib/harness");
        return "fail";
    }
    let source = if is_luks(device) {
        let key = "/run/harness/state.key";
        if !Path::new(key).is_file() {
            log(&format!(
                "state layer: {device} is LUKS but no state key was provided (fw_cfg)"
            ));
            return "fail";
        }
        let status = Command::new("/usr/sbin/cryptsetup")
            .args(["luksOpen", "--key-file", key, device, "harness-state"])
            .status();
        if !status.map(|s| s.success()).unwrap_or(false) {
            log("state layer: cryptsetup luksOpen failed");
            return "fail";
        }
        log(&format!("state layer: {device} unlocked (LUKS)"));
        "/dev/mapper/harness-state"
    } else {
        device
    };
    match mount_fs(source, "/var/lib/harness", "ext4") {
        Ok(()) | Err(libc::EBUSY) => {
            log(&format!(
                "state layer: {source} mounted at /var/lib/harness"
            ));
            "ok"
        }
        Err(code) => {
            log(&format!("state layer: {source} mount failed: errno {code}"));
            "fail"
        }
    }
}

/// Mount the dedicated work partition (ext4) at /work so application data is
/// independent of the read-only A/B slots. Falls back to the slot's /work
/// directory when no work device is present (scaffold/test images).
fn mount_work_layer() -> &'static str {
    let mut device = None;
    for _ in 0..50 {
        if let Some(found) = WORK_DEVICES
            .iter()
            .find(|device| Path::new(device).exists())
        {
            device = Some(*found);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(device) = device else {
        log("work layer: no work device present (using slot /work)");
        return "absent";
    };
    if fs::create_dir_all("/work").is_err() {
        log("work layer: cannot create /work");
        return "fail";
    }
    match mount_fs(device, "/work", "ext4") {
        Ok(()) | Err(libc::EBUSY) => {
            log(&format!("work layer: {device} mounted at /work"));
            "ok"
        }
        Err(code) => {
            log(&format!("work layer: {device} mount failed: errno {code}"));
            "fail"
        }
    }
}

fn llm_timeout_seconds(cmdline: &str) -> u64 {
    kparam(cmdline, "harnessos.llmtimeout")
        .and_then(|value| value.parse::<u64>().ok())
        .map(|value| value.clamp(10, 3600))
        .unwrap_or(600)
}

// ---------------------------------------------------------------------------
// harnessd supervision
// ---------------------------------------------------------------------------

fn spawn_harnessd() -> Option<Child> {
    if !Path::new(HARNESSD).is_file() {
        log(&format!("harnessd: binary not found at {HARNESSD}"));
        return None;
    }
    let mut command = Command::new(HARNESSD);
    command.arg("--config").arg(CONFIG).stdin(Stdio::null());
    if !SMOKE_MODE.load(Ordering::SeqCst) {
        let log_dir = Path::new("/var/log/harness");
        let _ = fs::create_dir_all(log_dir);
        if let Ok(file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_dir.join("harnessd.log"))
        {
            if let Ok(stderr) = file.try_clone() {
                command
                    .stdout(Stdio::from(file))
                    .stderr(Stdio::from(stderr));
            }
        }
    }
    match command.spawn() {
        Ok(child) => {
            log(&format!("harnessd: started (pid {})", child.id()));
            Some(child)
        }
        Err(err) => {
            log(&format!("harnessd: spawn failed: {err}"));
            None
        }
    }
}

fn supervise(mut child: Option<Child>, watchdog_s: u64) {
    let mut backoff_s = 1u64;
    let mut started = Instant::now();
    let mut current_pid = child.as_ref().map(|handle| handle.id());

    loop {
        if SHUTDOWN.load(Ordering::SeqCst) {
            log("signal: shutting down");
            break;
        }

        let mut harnessd_exited = false;
        while let Some((pid, _status)) = wait_any() {
            if Some(pid as u32) == current_pid {
                harnessd_exited = true;
            } else {
                log(&format!("reaped orphan pid {pid}"));
            }
        }

        let watchdog_fired = heartbeat_expired(watchdog_s, started);
        if harnessd_exited || watchdog_fired || child.is_none() {
            if let Some(mut handle) = child.take() {
                let _ = handle.kill();
                let _ = handle.wait();
            }
            if harnessd_exited {
                log(&format!("harnessd exited; restarting in {backoff_s}s"));
            } else if watchdog_fired {
                log("watchdog: heartbeat stale, restarting harnessd");
            } else {
                log(&format!("harnessd unavailable; retrying in {backoff_s}s"));
            }

            std::thread::sleep(Duration::from_secs(backoff_s));
            backoff_s = next_backoff(backoff_s);
            child = spawn_harnessd();
            current_pid = child.as_ref().map(|handle| handle.id());
            started = Instant::now();
            continue;
        }

        if started.elapsed() > Duration::from_secs(30) {
            backoff_s = 1;
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    if let Some(mut handle) = child {
        let _ = handle.kill();
        let _ = handle.wait();
    }
}

fn heartbeat_expired(watchdog_s: u64, started: Instant) -> bool {
    if watchdog_s == 0 || started.elapsed() < Duration::from_secs(watchdog_s) {
        return false;
    }
    match fs::metadata(HEARTBEAT).and_then(|meta| meta.modified()) {
        Ok(modified) => SystemTime::now()
            .duration_since(modified)
            .map(|age| age > Duration::from_secs(watchdog_s))
            .unwrap_or(false),
        Err(_) => true,
    }
}

fn wait_any() -> Option<(i32, i32)> {
    let mut status: libc::c_int = 0;
    // SAFETY: waitpid(-1, ...) is async-signal-safe and status points to a
    // valid c_int; WNOHANG makes it non-blocking.
    let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
    if pid > 0 {
        Some((pid, status))
    } else {
        None
    }
}

/// Interactive root shell on the serial console (non-smoke boots).
///
/// The shell is a child of PID 1; the supervise loop reaps dead children, so the
/// console thread simply restarts the shell if it exits or gets reaped.
fn spawn_console() {
    std::thread::spawn(|| {
        let device = console_device(&read_cmdline());
        log(&format!(
            "console: root shell on {device} (exit with Ctrl-A x in QEMU)"
        ));
        let (columns, rows) = console_dimensions();
        loop {
            if SHUTDOWN.load(Ordering::SeqCst) {
                break;
            }
            let shell = if Path::new("/bin/bash").is_file() {
                "/bin/bash"
            } else {
                SHELL
            };
            if !Path::new(shell).is_file() {
                log("console: no shell found");
                std::thread::sleep(Duration::from_secs(3600));
                continue;
            }
            let mut command = Command::new(shell);
            command
                .arg("-i")
                .env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin")
                .env("HOME", "/root")
                .env("TERM", "vt100")
                .env("ENV", "/etc/harness.rc")
                .env("INPUTRC", "/etc/inputrc")
                .env("HISTFILE", "/var/lib/harness/.bash_history")
                .env("LANG", "C.UTF-8")
                .env("LC_ALL", "C.UTF-8")
                .env("PS1", "harnessos:/# ");
            attach_console_session(&mut command, columns, rows);
            let _ = command.status();
            if SHUTDOWN.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

/// Give a console shell its own session with the tty as the controlling
/// terminal.
///
/// Without this bash cannot become the foreground process group of the console:
/// it prints "cannot set terminal process group (-1)" and "no job control in
/// this shell", Ctrl-C never reaches the running command and terminal modes are
/// not restored after a crash.
fn attach_console_session(command: &mut Command, columns: u16, rows: u16) {
    // SAFETY: pre_exec runs between fork and exec, so only async-signal-safe
    // calls are allowed here; the closure captures two Copy integers.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() < 0 {
                let err = io::Error::last_os_error();
                // EPERM means "already a process group leader": keep going.
                if err.raw_os_error() != Some(libc::EPERM) {
                    return Err(err);
                }
            }
            // Not fatal: without a tty the shell still runs, just without job
            // control (e.g. when the display console is missing).
            let _ = libc::ioctl(0, libc::TIOCSCTTY as _, 0);
            // Canonical-mode readers (dash, `harnessctl chat`) must erase a whole
            // UTF-8 character on Backspace, not a single byte.
            #[cfg(target_os = "linux")]
            {
                let mut termios: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(0, &mut termios) == 0 {
                    termios.c_iflag |= libc::IUTF8;
                    let _ = libc::tcsetattr(0, libc::TCSANOW, &termios);
                }
            }
            let mut current: libc::winsize = std::mem::zeroed();
            let known = libc::ioctl(0, libc::TIOCGWINSZ as _, &mut current) == 0
                && current.ws_row != 0
                && current.ws_col != 0;
            if !known {
                let size = libc::winsize {
                    ws_row: rows,
                    ws_col: columns,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                };
                let _ = libc::ioctl(0, libc::TIOCSWINSZ as _, &size);
            }
            Ok(())
        });
    }
}

/// Serial consoles have no window size until someone sets one; readline then
/// falls back to a tiny screen and scrolls long lines horizontally (the "<"
/// marker instead of the beginning of the line). Default to 80x24, overridable
/// with `harnessos.console=COLUMNSxROWS` on the kernel command line.
fn console_dimensions() -> (u16, u16) {
    let cmdline = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    parse_console_dimensions(&cmdline)
}

/// Serial console device from the kernel command line: the last `console=`
/// wins, matching the kernel's choice for /dev/console. `ttyS0` stays the
/// fallback for x86 legacy boots.
fn console_device(cmdline: &str) -> String {
    let mut device = None;
    for part in cmdline.split_whitespace() {
        if let Some(value) = part.strip_prefix("console=") {
            let name = value.split(',').next().unwrap_or(value);
            if !name.is_empty() {
                device = Some(name.to_string());
            }
        }
    }
    device.unwrap_or_else(|| "ttyS0".to_string())
}

fn parse_console_dimensions(cmdline: &str) -> (u16, u16) {
    const FALLBACK: (u16, u16) = (80, 24);
    let Some(spec) = kparam(cmdline, "harnessos.console") else {
        return FALLBACK;
    };
    let Some((columns, rows)) = spec.split_once('x') else {
        return FALLBACK;
    };
    match (columns.parse::<u16>(), rows.parse::<u16>()) {
        (Ok(columns), Ok(rows)) if columns >= 20 && rows >= 5 => (columns, rows),
        _ => FALLBACK,
    }
}

/// Optional second console on the PC display (tty0); the serial console stays
/// on whatever `console=` the bootloader passed (ttyS0 on x86, ttyAMA0 on ARM64).
fn same_device(a: &str, b: &str) -> bool {
    let mut stat_a: libc::stat = unsafe { std::mem::zeroed() };
    let mut stat_b: libc::stat = unsafe { std::mem::zeroed() };
    let Ok(a_c) = CString::new(a) else {
        return false;
    };
    let Ok(b_c) = CString::new(b) else {
        return false;
    };
    let a_ok = unsafe { libc::stat(a_c.as_ptr(), &mut stat_a) } == 0;
    let b_ok = unsafe { libc::stat(b_c.as_ptr(), &mut stat_b) } == 0;
    a_ok && b_ok && stat_a.st_rdev == stat_b.st_rdev
}

fn spawn_tty0_console() {
    // /dev/tty0 is a character device: `is_file()` is false for it.
    if !Path::new("/dev/tty0").exists() {
        return;
    }
    // If /dev/console already points at tty0, spawn_console is the display
    // console; do not start a second shell fighting for the same tty.
    if same_device("/dev/console", "/dev/tty0") {
        return;
    }
    std::thread::spawn(|| loop {
        if SHUTDOWN.load(Ordering::SeqCst) {
            break;
        }
        let Ok(input) = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty0")
        else {
            break;
        };
        let Ok(output) = input.try_clone() else {
            break;
        };
        let Ok(errout) = input.try_clone() else {
            break;
        };
        let mut command = Command::new("/bin/bash");
        command
            .arg("-i")
            .env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin")
            .env("HOME", "/root")
            .env("TERM", "linux")
            .env("ENV", "/etc/harness.rc")
            .env("INPUTRC", "/etc/inputrc")
            .env("HISTFILE", "/var/lib/harness/.bash_history")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("PS1", "harnessos:/# ")
            .stdin(Stdio::from(input))
            .stdout(Stdio::from(output))
            .stderr(Stdio::from(errout));
        // The VT already reports its size, so only the session/ctty is set up.
        attach_console_session(&mut command, 80, 24);
        let _ = command.status();
        if SHUTDOWN.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    });
}

fn wait_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn read_cmdline() -> String {
    fs::read_to_string("/proc/cmdline").unwrap_or_default()
}

/// Look up `key=value` in a kernel command line.
fn kparam<'a>(cmdline: &'a str, key: &str) -> Option<&'a str> {
    cmdline.split_whitespace().find_map(|token| {
        token
            .split_once('=')
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v)
    })
}

fn is_smoke(cmdline: &str) -> bool {
    kparam(cmdline, "harnessos.smoke")
        .map(|v| v == "1")
        .unwrap_or(false)
}

fn watchdog_seconds(cmdline: &str) -> u64 {
    kparam(cmdline, "harnessos.watchdog")
        .and_then(|value| value.parse::<u64>().ok())
        .map(|value| value.clamp(1, 86_400))
        .unwrap_or(DEFAULT_WATCHDOG_S)
}

fn next_backoff(current: u64) -> u64 {
    (current.saturating_mul(2)).min(30)
}

fn mount_fs(source: &str, target: &str, fstype: &str) -> Result<(), i32> {
    let source = cstr(source);
    let target = cstr(target);
    let fstype = cstr(fstype);
    let data = cstr("");
    // SAFETY: all pointers refer to valid NUL-terminated C strings.
    let rc = unsafe {
        libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            fstype.as_ptr(),
            0,
            data.as_ptr() as *const libc::c_void,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error().raw_os_error().unwrap_or(-1))
    }
}

fn cstr(value: &str) -> CString {
    CString::new(value).unwrap_or_default()
}

fn install_signal_handlers() {
    // SAFETY: sigaction is initialised by zeroing and then setting the handler;
    // the handler is async-signal-safe (atomic store only).
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_signal as *const () as usize;
        action.sa_flags = 0;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGPWR] {
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

fn stop_child(child: &mut Option<Child>) {
    if let Some(mut child) = child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn poweroff() -> ! {
    // Flush the audit/state and grubenv writes before cutting power.
    unsafe {
        libc::sync();
    }
    // SAFETY: sync+reboot are standard privileged syscalls; PID 1 runs as root.
    unsafe {
        libc::sync();
        libc::reboot(libc::LINUX_REBOOT_CMD_POWER_OFF);
    }
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn log(message: &str) {
    if CONSOLE_QUIET.load(Ordering::SeqCst) {
        let _ = fs::create_dir_all("/var/log/harness");
        if let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/var/log/harness/pid1.log")
        {
            let _ = writeln!(file, "pid1: {message}");
        }
        return;
    }
    println!("pid1: {message}");
    let _ = io::stdout().flush();
}

fn ok_str(value: bool) -> &'static str {
    if value {
        "ok"
    } else {
        "fail"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kernel_parameters() {
        let cmdline = "root=/dev/vda rw console=ttyS0 harnessos.smoke=1 harnessos.watchdog=15";
        assert_eq!(kparam(cmdline, "root"), Some("/dev/vda"));
        assert_eq!(kparam(cmdline, "harnessos.smoke"), Some("1"));
        assert_eq!(kparam(cmdline, "missing"), None);
    }

    #[test]
    fn detects_smoke_mode() {
        assert!(is_smoke("console=ttyS0 harnessos.smoke=1"));
        assert!(!is_smoke("console=ttyS0 harnessos.smoke=0"));
        assert!(!is_smoke("console=ttyS0"));
    }

    #[test]
    fn detects_console_device_for_both_arches() {
        assert_eq!(console_device("console=ttyS0"), "ttyS0");
        assert_eq!(console_device("console=ttyAMA0"), "ttyAMA0");
        assert_eq!(console_device("console=ttyAMA0,115200"), "ttyAMA0");
        assert_eq!(console_device("console=tty0 console=ttyAMA0"), "ttyAMA0");
        assert_eq!(console_device("root=/dev/vda"), "ttyS0");
    }

    #[test]
    fn parses_console_dimensions_with_defaults() {
        assert_eq!(parse_console_dimensions("console=ttyS0"), (80, 24));
        assert_eq!(parse_console_dimensions(""), (80, 24));
        assert_eq!(
            parse_console_dimensions("console=ttyS0 harnessos.console=120x40"),
            (120, 40)
        );
        assert_eq!(parse_console_dimensions("harnessos.console=120"), (80, 24));
        assert_eq!(parse_console_dimensions("harnessos.console=axb"), (80, 24));
        assert_eq!(parse_console_dimensions("harnessos.console=5x1"), (80, 24));
    }

    #[test]
    fn parses_watchdog_with_defaults_and_clamping() {
        assert_eq!(watchdog_seconds("harnessos.watchdog=15"), 15);
        assert_eq!(watchdog_seconds("harnessos.watchdog=0"), 1);
        assert_eq!(watchdog_seconds("harnessos.watchdog=999999"), 86_400);
        assert_eq!(
            watchdog_seconds("harnessos.watchdog=abc"),
            DEFAULT_WATCHDOG_S
        );
        assert_eq!(watchdog_seconds(""), DEFAULT_WATCHDOG_S);
    }

    #[test]
    fn backoff_doubles_and_caps() {
        assert_eq!(next_backoff(1), 2);
        assert_eq!(next_backoff(2), 4);
        assert_eq!(next_backoff(16), 30);
        assert_eq!(next_backoff(30), 30);
    }

    #[test]
    fn ok_str_is_stable_for_smoke_markers() {
        assert_eq!(ok_str(true), "ok");
        assert_eq!(ok_str(false), "fail");
    }
}

#[cfg(test)]
mod grubenv_tests {
    use super::*;

    #[test]
    fn grubenv_roundtrip_and_padding() {
        let mut values = BTreeMap::new();
        values.insert("default".to_string(), "1".to_string());
        values.insert("boot_attempts".to_string(), "2".to_string());
        let bytes = grubenv_render(&values);
        assert_eq!(bytes.len(), GRUBENV_SIZE);
        assert!(bytes.starts_with(GRUBENV_SIGNATURE.as_bytes()));
        let parsed = grubenv_parse(&bytes);
        assert_eq!(parsed.get("default").map(String::as_str), Some("1"));
        assert_eq!(parsed.get("boot_attempts").map(String::as_str), Some("2"));
    }

    #[test]
    fn grubenv_set_updates_existing_block() {
        let path = std::env::temp_dir().join(format!(
            "harnessos-grubenv-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let mut initial = BTreeMap::new();
        initial.insert("boot_success".to_string(), "0".to_string());
        std::fs::write(&path, grubenv_render(&initial)).unwrap();

        grubenv_set(&path, "boot_success", "1").unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(data.len(), GRUBENV_SIZE);
        let parsed = grubenv_parse(&data);
        assert_eq!(parsed.get("boot_success").map(String::as_str), Some("1"));
        let _ = std::fs::remove_file(&path);
    }
}
