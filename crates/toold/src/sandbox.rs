//! Sandbox for tool processes: landlock, seccomp, rlimits, uid drop.
//!
//! The tool process is spawned as `toold __sandbox_exec`: a fresh process that
//! applies the restrictions and then `exec()`s the tool binary. This keeps the
//! sandbox code out of `pre_exec` closures (allocations there are unsafe in a
//! multi-threaded parent).
//!
//! Fail-closed: if landlock or seccomp cannot be applied, the child exits and
//! the tool is reported as unavailable. `TOOLD_ALLOW_UNSANDBOXED=1` is a
//! development escape hatch used by tests.

use crate::manifest::ToolManifest;
use std::ffi::CString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const UID_BASE: u32 = 60_000;

// landlock syscalls (x86-64)
const SYS_LANDLOCK_CREATE_RULESET: libc::c_long = 444;
const SYS_LANDLOCK_ADD_RULE: libc::c_long = 445;
const SYS_LANDLOCK_RESTRICT_SELF: libc::c_long = 446;
const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
const LANDLOCK_RULE_PATH_BENEATH: u32 = 1;
const LANDLOCK_RULE_NET_PORT: u32 = 2;

// landlock network access bits (ABI 4)
const ACCESS_NET_BIND_TCP: u64 = 1 << 0;
const ACCESS_NET_CONNECT_TCP: u64 = 1 << 1;

// landlock access bits
const ACCESS_EXECUTE: u64 = 1 << 0;
const ACCESS_WRITE_FILE: u64 = 1 << 1;
const ACCESS_READ_FILE: u64 = 1 << 2;
const ACCESS_READ_DIR: u64 = 1 << 3;
const ACCESS_REMOVE_DIR: u64 = 1 << 4;
const ACCESS_REMOVE_FILE: u64 = 1 << 5;
const ACCESS_MAKE_CHAR: u64 = 1 << 6;
const ACCESS_MAKE_DIR: u64 = 1 << 7;
const ACCESS_MAKE_REG: u64 = 1 << 8;
const ACCESS_MAKE_SOCK: u64 = 1 << 9;
const ACCESS_MAKE_FIFO: u64 = 1 << 10;
const ACCESS_MAKE_BLOCK: u64 = 1 << 11;
const ACCESS_MAKE_SYM: u64 = 1 << 12;
const ACCESS_REFER: u64 = 1 << 13;
const ACCESS_TRUNCATE: u64 = 1 << 14;
const ACCESS_IOCTL_DEV: u64 = 1 << 15;

// seccomp / BPF subset
const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JMP_JEQ_K: u16 = 0x15;
const BPF_RET_K: u16 = 0x06;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
const SECCOMP_RET_DATA: u32 = 0x0000_ffff;
const SECCOMP_MODE_FILTER: libc::c_ulong = 2;
const PR_SET_NO_NEW_PRIVS: libc::c_int = 38;
const PR_SET_PDEATHSIG: libc::c_int = 1;
const PR_SET_SECCOMP: libc::c_int = 22;

/// `seccomp_data.arch` value for the running architecture. The filter rejects
/// a mismatched ABI instead of applying x86_64 syscall numbers to an ARM64
/// process (the numbers mean completely different calls there).
fn audit_arch() -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        0xC000_003E // AUDIT_ARCH_X86_64
    }
    #[cfg(target_arch = "aarch64")]
    {
        0xC000_00B7 // AUDIT_ARCH_AARCH64
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        compile_error!("seccomp filter needs an AUDIT_ARCH for this target");
    }
}

/// Denied syscalls, resolved through `libc::SYS_*` so the numbers match the
/// target architecture. Tools are clients and never servers, so listen/bind/
/// accept are denied even when the tool may use the network.
fn denied_syscalls(allow_network: bool) -> Vec<libc::c_long> {
    let mut denied: Vec<libc::c_long> = vec![
        libc::SYS_ptrace,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_reboot,
        libc::SYS_pivot_root,
        libc::SYS_chroot,
        libc::SYS_swapon,
        libc::SYS_swapoff,
        libc::SYS_kexec_load,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_setns,
        libc::SYS_unshare,
        libc::SYS_acct,
        libc::SYS_name_to_handle_at,
        libc::SYS_open_by_handle_at,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_kcmp,
        libc::SYS_add_key,
        libc::SYS_keyctl,
        libc::SYS_accept,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_accept4,
    ];
    if !allow_network {
        denied.extend([
            libc::SYS_socket,
            libc::SYS_connect,
            libc::SYS_accept,
            libc::SYS_sendto,
            libc::SYS_recvfrom,
            libc::SYS_sendmsg,
            libc::SYS_recvmsg,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_getsockname,
            libc::SYS_getpeername,
            libc::SYS_socketpair,
            libc::SYS_accept4,
            libc::SYS_recvmmsg,
        ]);
    }
    denied
}

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C)]
struct RulesetAttrV4 {
    handled_access_fs: u64,
    handled_access_net: u64,
}

#[repr(C)]
struct NetPortAttr {
    allowed_access: u64,
    port: u64,
}

#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

pub fn uid_for(name: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    UID_BASE + (hash % 1000)
}

/// Tools that write the same workspace share one sandbox uid, so a file
/// created by `fs.write` can be edited by `fs.edit`. Read-only tools keep
/// their per-tool uid. Without this, every tool gets a different uid and
/// shared workspace files are mutually unwritable.
pub fn uid_for_tool(manifest: &ToolManifest) -> u32 {
    match manifest.write.first() {
        Some(root) => uid_for(&format!("workspace:{}", root.display())),
        None => uid_for(&manifest.name),
    }
}

fn abi_version() -> Option<i32> {
    let result = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<libc::c_void>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    if result < 0 {
        None
    } else {
        Some(result as i32)
    }
}

/// Open a path for a Landlock rule.
///
/// `Ok(None)` means the path does not exist. That is not an error: the sandbox
/// path lists are shared by x86_64 and ARM64 and include distro-specific
/// entries such as `/lib64`, which is absent on aarch64. Landlock defaults to
/// deny, so a missing path simply has no rule and stays inaccessible — the
/// sandbox remains fail-closed. Real open errors (permissions, I/O) still abort.
fn open_rule_path(path: &Path) -> Result<Option<i32>, String> {
    let c_path = CString::new(path.to_string_lossy().as_bytes())
        .map_err(|err| format!("invalid path {}: {err}", path.display()))?;
    // SAFETY: c_path is a valid NUL-terminated string; O_PATH does not open the
    // file for I/O and O_CLOEXEC keeps the fd out of the tool process.
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ENOENT) {
            return Ok(None);
        }
        return Err(format!("cannot open {}: {}", path.display(), err));
    }
    Ok(Some(fd))
}

fn add_path_rule(ruleset_fd: i32, path: &Path, allowed: u64) -> Result<(), String> {
    let Some(parent_fd) = open_rule_path(path)? else {
        return Ok(());
    };
    let attr = PathBeneathAttr {
        allowed_access: allowed,
        parent_fd,
    };
    // SAFETY: attr points to a live stack value for the duration of the syscall.
    let result = unsafe {
        libc::syscall(
            SYS_LANDLOCK_ADD_RULE,
            ruleset_fd as libc::c_long,
            LANDLOCK_RULE_PATH_BENEATH as libc::c_long,
            &attr as *const PathBeneathAttr as *const libc::c_void,
            0 as libc::c_long,
        )
    };
    // SAFETY: closing an fd we just opened.
    unsafe {
        libc::close(parent_fd);
    }
    if result < 0 {
        return Err(format!(
            "landlock rule for {} failed: {}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn add_net_port_rule(ruleset_fd: i32, port: u64) -> Result<(), String> {
    let attr = NetPortAttr {
        allowed_access: ACCESS_NET_CONNECT_TCP,
        port,
    };
    // SAFETY: attr points to a live stack value for the duration of the syscall.
    let result = unsafe {
        libc::syscall(
            SYS_LANDLOCK_ADD_RULE,
            ruleset_fd as libc::c_long,
            LANDLOCK_RULE_NET_PORT as libc::c_long,
            &attr as *const NetPortAttr as *const libc::c_void,
            0 as libc::c_long,
        )
    };
    if result < 0 {
        return Err(format!(
            "landlock net rule for port {port} failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn apply_landlock(
    exec_paths: &[PathBuf],
    _tool_dir: &Path,
    read: &[PathBuf],
    write: &[PathBuf],
    allow_network: bool,
    net_ports: &[u64],
) -> Result<(), String> {
    let abi = abi_version().ok_or("landlock is not available on this kernel")?;

    let mut handled = ACCESS_EXECUTE
        | ACCESS_WRITE_FILE
        | ACCESS_READ_FILE
        | ACCESS_READ_DIR
        | ACCESS_REMOVE_DIR
        | ACCESS_REMOVE_FILE
        | ACCESS_MAKE_CHAR
        | ACCESS_MAKE_DIR
        | ACCESS_MAKE_REG
        | ACCESS_MAKE_SOCK
        | ACCESS_MAKE_FIFO
        | ACCESS_MAKE_BLOCK
        | ACCESS_MAKE_SYM;
    if abi >= 2 {
        handled |= ACCESS_REFER;
    }
    if abi >= 3 {
        handled |= ACCESS_TRUNCATE;
    }
    if abi >= 5 {
        handled |= ACCESS_IOCTL_DEV;
    }

    // ABI 4+ adds network port rules. With allow_network, handle TCP connect
    // and add rules only for allowlisted ports; bind is never allowed.
    let net_enabled = allow_network && abi >= 4;
    let net_handled = ACCESS_NET_BIND_TCP | ACCESS_NET_CONNECT_TCP;
    let attr_fs = RulesetAttr {
        handled_access_fs: handled,
    };
    let attr_v4 = RulesetAttrV4 {
        handled_access_fs: handled,
        handled_access_net: if net_enabled { net_handled } else { 0 },
    };
    // SAFETY: the selected attr is a live stack value with its exact size.
    let ruleset_fd = unsafe {
        if net_enabled {
            libc::syscall(
                SYS_LANDLOCK_CREATE_RULESET,
                &attr_v4 as *const RulesetAttrV4 as *const libc::c_void,
                std::mem::size_of::<RulesetAttrV4>(),
                0u32,
            )
        } else {
            libc::syscall(
                SYS_LANDLOCK_CREATE_RULESET,
                &attr_fs as *const RulesetAttr as *const libc::c_void,
                std::mem::size_of::<RulesetAttr>(),
                0u32,
            )
        }
    } as i32;
    if ruleset_fd < 0 {
        return Err(format!(
            "landlock_create_ruleset failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let read_access = ACCESS_READ_FILE | ACCESS_READ_DIR;
    let mut write_access = ACCESS_READ_FILE
        | ACCESS_READ_DIR
        | ACCESS_WRITE_FILE
        | ACCESS_MAKE_REG
        | ACCESS_MAKE_DIR
        | ACCESS_MAKE_SYM
        | ACCESS_REMOVE_FILE
        | ACCESS_REMOVE_DIR;
    if abi >= 2 {
        // Atomic temp-file + rename needs REFER on the write roots.
        write_access |= ACCESS_REFER;
    }
    if abi >= 3 {
        write_access |= ACCESS_TRUNCATE;
    }

    let mut outcome = Ok(());
    for exec_path in exec_paths {
        outcome = add_path_rule(ruleset_fd, exec_path, ACCESS_EXECUTE | read_access);
        if outcome.is_err() {
            break;
        }
    }
    if outcome.is_ok() {
        for path in read {
            if path.exists() {
                if let Err(err) = add_path_rule(ruleset_fd, path, read_access) {
                    eprintln!("toold: sandbox: skipping read path: {err}");
                }
            }
        }
        for path in write {
            if let Err(err) = add_path_rule(ruleset_fd, path, write_access) {
                outcome = Err(format!("write path {}: {err}", path.display()));
                break;
            }
        }
    }

    if outcome.is_ok() && net_enabled {
        for port in net_ports {
            if let Err(err) = add_net_port_rule(ruleset_fd, *port) {
                outcome = Err(err);
                break;
            }
        }
    }

    if outcome.is_ok() {
        // SAFETY: standard prctl/syscall sequence for landlock.
        let rc = unsafe { libc::prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
        if rc != 0 {
            outcome = Err(format!(
                "PR_SET_NO_NEW_PRIVS failed: {}",
                std::io::Error::last_os_error()
            ));
        } else {
            let rc = unsafe {
                libc::syscall(
                    SYS_LANDLOCK_RESTRICT_SELF,
                    ruleset_fd as libc::c_long,
                    0 as libc::c_long,
                )
            };
            if rc != 0 {
                outcome = Err(format!(
                    "landlock_restrict_self failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
    }

    // SAFETY: closing the ruleset fd we created above.
    unsafe {
        libc::close(ruleset_fd);
    }
    outcome
}

fn apply_seccomp(allow_network: bool) -> Result<(), String> {
    let denied = denied_syscalls(allow_network);
    let mut filter: Vec<libc::sock_filter> = Vec::with_capacity(denied.len() * 2 + 5);
    // Reject foreign ABIs: x86_64 numbers on aarch64 would block unrelated
    // syscalls and let the intended ones through.
    filter.push(libc::sock_filter {
        code: BPF_LD_W_ABS,
        jt: 0,
        jf: 0,
        k: 4, // seccomp_data.arch
    });
    filter.push(libc::sock_filter {
        code: BPF_JMP_JEQ_K,
        jt: 1,
        jf: 0,
        k: audit_arch(),
    });
    filter.push(libc::sock_filter {
        code: BPF_RET_K,
        jt: 0,
        jf: 0,
        k: SECCOMP_RET_KILL_PROCESS,
    });
    filter.push(libc::sock_filter {
        code: BPF_LD_W_ABS,
        jt: 0,
        jf: 0,
        k: 0, // seccomp_data.nr
    });
    for syscall in denied {
        filter.push(libc::sock_filter {
            code: BPF_JMP_JEQ_K,
            jt: 0,
            jf: 1,
            k: syscall as u32,
        });
        filter.push(libc::sock_filter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ERRNO | (libc::EPERM as u32 & SECCOMP_RET_DATA),
        });
    }
    filter.push(libc::sock_filter {
        code: BPF_RET_K,
        jt: 0,
        jf: 0,
        k: SECCOMP_RET_ALLOW,
    });

    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };

    // SAFETY: program points to a live filter array; PR_SET_NO_NEW_PRIVS was set
    // by apply_landlock (or is set here for the unsandboxed path).
    let rc = unsafe { libc::prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &program) };
    if rc != 0 {
        return Err(format!(
            "PR_SET_SECCOMP failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// RLIMIT_CPU is expressed in whole seconds; round up, at least 1s.
fn rlimit_cpu_seconds(cpu_ms: u64) -> u64 {
    cpu_ms.max(1).div_ceil(1000)
}

fn rlimit_bytes(mem_mb: u64) -> u64 {
    mem_mb.saturating_mul(1024 * 1024)
}

/// cgroup `cpu.max` quota for a tool: cpu_ms is per-call CPU budget, so cap
/// the rate at that share of one period (100ms). Best-effort only.
fn cgroup_cpu_max(cpu_ms: u64) -> String {
    const PERIOD_US: u64 = 100_000;
    let quota = cpu_ms.max(1).saturating_mul(100).clamp(1_000, PERIOD_US);
    format!("{quota} {PERIOD_US}")
}

fn set_rlimit(resource: u32, soft: u64, hard: u64) {
    let limit = libc::rlimit {
        rlim_cur: soft as libc::rlim_t,
        rlim_max: hard as libc::rlim_t,
    };
    // SAFETY: standard setrlimit call with a valid struct.
    unsafe {
        libc::setrlimit(resource, &limit);
    }
}

fn apply_rlimits(fsize_mb: u64, mem_mb: u64, cpu_ms: u64) {
    let fsize = rlimit_bytes(fsize_mb);
    set_rlimit(libc::RLIMIT_FSIZE, fsize, fsize);

    if mem_mb > 0 {
        let address_space = rlimit_bytes(mem_mb);
        set_rlimit(libc::RLIMIT_AS, address_space, address_space);
    }

    let cpu_seconds = rlimit_cpu_seconds(cpu_ms);
    // Soft limit raises SIGXCPU (terminates by default); hard limit is a
    // backstop one second later in case the tool handles SIGXCPU.
    set_rlimit(libc::RLIMIT_CPU, cpu_seconds, cpu_seconds + 1);
}

fn apply_uid(uid: u32) {
    // SAFETY: toold runs as root in the image; in unprivileged dev runs the
    // setuid calls fail harmlessly and the sandbox still applies.
    unsafe {
        libc::setgroups(0, std::ptr::null());
        libc::setgid(uid);
        libc::setuid(uid);
        libc::setresgid(uid, uid, uid);
        libc::setresuid(uid, uid, uid);
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn env_paths(name: &str) -> Vec<PathBuf> {
    std::env::var(name)
        .unwrap_or_default()
        .split(':')
        .filter(|item| !item.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn env_flag(name: &str) -> bool {
    matches!(
        std::env::var(name).ok().as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

/// Scan the system runtime layer for executable bin directories.
fn shell_runtime_path(runtime_dirs: &[PathBuf]) -> Option<String> {
    let mut parts: Vec<String> = runtime_dirs
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    if parts.is_empty() {
        return None;
    }
    if let Ok(existing) = std::env::var("PATH") {
        parts.push(existing);
    }
    Some(parts.join(":"))
}

fn runtime_version_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for root in ["/usr/lib/harness/runtimes", "/var/lib/harness/runtimes"] {
        let Ok(names) = std::fs::read_dir(root) else {
            continue;
        };
        for name in names.flatten() {
            if !name.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            let Ok(versions) = std::fs::read_dir(name.path()) else {
                continue;
            };
            for version in versions.flatten() {
                if version
                    .file_type()
                    .map(|kind| kind.is_dir())
                    .unwrap_or(false)
                {
                    dirs.push(version.path());
                }
            }
        }
    }
    dirs
}

fn runtime_bin_dirs() -> Vec<PathBuf> {
    runtime_version_dirs()
        .into_iter()
        .map(|version| version.join("bin"))
        .filter(|bin| bin.is_dir())
        .collect()
}

/// Apply the sandbox in `apply_sandbox` order and `exec()` the tool.
pub fn exec_child() -> ! {
    let shell_mode = env_flag("TOOLD_CHILD_SHELL");
    let pty_mode = env_flag("TOOLD_CHILD_PTY");
    let runtime_dirs = if shell_mode {
        runtime_bin_dirs()
    } else {
        Vec::new()
    };
    // If toold dies/restarts, do not leave shells, jobs or tool processes
    // orphaned in the guest.
    // SAFETY: prctl with a signal number; the parent is the toold supervisor.
    let _ = unsafe { libc::prctl(PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) };
    let tool = if shell_mode {
        PathBuf::from("/bin/bash")
    } else {
        env_path("TOOLD_CHILD_TOOL").unwrap_or_else(|| {
            eprintln!("toold: sandbox: TOOLD_CHILD_TOOL is not set");
            std::process::exit(111);
        })
    };

    if !env_flag("TOOLD_ALLOW_UNSANDBOXED") {
        let dir = env_path("TOOLD_CHILD_DIR").unwrap_or_else(|| PathBuf::from("/"));
        let mut read = env_paths("TOOLD_CHILD_READ");
        if shell_mode {
            for runtime in runtime_version_dirs() {
                if !read.contains(&runtime) {
                    read.push(runtime);
                }
            }
        }
        let write = env_paths("TOOLD_CHILD_WRITE");
        let allow_network = env_flag("TOOLD_CHILD_NET");
        let net_full = env_flag("TOOLD_CHILD_NET_FULL");
        if allow_network && !net_full {
            // Network tools get an empty netns and reach the allowlist via the
            // toold HTTP proxy over a Unix socket (no direct route/DNS).
            let rc = unsafe { libc::unshare(libc::CLONE_NEWNET) };
            if rc != 0 {
                eprintln!(
                    "toold: sandbox: unshare(CLONE_NEWNET): {}",
                    std::io::Error::last_os_error()
                );
                std::process::exit(112);
            }
        }
        let net_ports: Vec<u64> = std::env::var("TOOLD_CHILD_NET_PORTS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|port| port.trim().parse::<u64>().ok())
            .collect();
        let uid = std::env::var("TOOLD_CHILD_UID")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(UID_BASE);

        let mut exec_paths = {
            let configured = env_paths("TOOLD_CHILD_EXEC");
            if configured.is_empty() {
                vec![dir.clone()]
            } else {
                configured
            }
        };
        if shell_mode {
            for runtime in &runtime_dirs {
                if !exec_paths.contains(runtime) {
                    exec_paths.push(runtime.clone());
                }
            }
        }
        if let Err(err) = apply_landlock(
            &exec_paths,
            &dir,
            &read,
            &write,
            allow_network && !net_full,
            &net_ports,
        ) {
            eprintln!("toold: sandbox: landlock: {err}");
            std::process::exit(111);
        }
        // SAFETY: nnp is already set by apply_landlock; seccomp is the next step.
        let nnp = unsafe { libc::prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
        if nnp != 0 {
            eprintln!(
                "toold: sandbox: PR_SET_NO_NEW_PRIVS: {}",
                std::io::Error::last_os_error()
            );
            std::process::exit(111);
        }
        if let Err(err) = apply_seccomp(allow_network) {
            eprintln!("toold: sandbox: seccomp: {err}");
            std::process::exit(111);
        }

        let fsize = std::env::var("TOOLD_CHILD_FSIZE_MB")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(8);
        let mem = std::env::var("TOOLD_CHILD_MEM_MB")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(64);
        let cpu_ms = std::env::var("TOOLD_CHILD_CPU_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(2_000);
        apply_rlimits(fsize, mem, cpu_ms);
        apply_uid(uid);
    }

    // Attach the child to its controlling terminal. The parent has already
    // connected stdin/stdout/stderr to the PTY slave; bash needs a session and
    // controlling tty for job control and Ctrl-C.
    if pty_mode {
        // SAFETY: the child is a fresh process; setsid/TIOCSCTTY are the
        // documented way to make the inherited slave fd its controlling tty.
        let rc = unsafe { libc::setsid() };
        if rc < 0 {
            eprintln!(
                "toold: sandbox: setsid: {}",
                std::io::Error::last_os_error()
            );
            std::process::exit(111);
        }
        const TIOCSCTTY: libc::c_ulong = 0x540e;
        if unsafe { libc::ioctl(0, TIOCSCTTY, 0) } < 0 {
            eprintln!(
                "toold: sandbox: TIOCSCTTY: {}",
                std::io::Error::last_os_error()
            );
            std::process::exit(111);
        }
    }

    let mut command = if shell_mode {
        let mut command = Command::new("/bin/bash");
        if let Some(path) = shell_runtime_path(&runtime_dirs) {
            command.env("PATH", path);
        }
        if pty_mode {
            command.args(["--noprofile", "--norc", "-i"]);
        } else if env_flag("TOOLD_CHILD_SHELL_INTERACTIVE") {
            command.arg("-s");
        } else {
            let Some(script) = std::env::var_os("TOOLD_CHILD_COMMAND") else {
                eprintln!("toold: sandbox: TOOLD_CHILD_COMMAND is not set");
                std::process::exit(111);
            };
            command.arg("-c").arg(script);
        }
        command
    } else {
        Command::new(&tool)
    };

    let error = command.exec();
    eprintln!("toold: cannot exec {}: {error}", tool.display());
    std::process::exit(111);
}

/// Best-effort cgroup setup; resource limits are not enforced if cgroup2 is
/// unavailable (for example in a development container).
pub fn prepare_cgroup(cgroup: &Path, manifest: &ToolManifest) {
    let Some(parent) = cgroup.parent() else {
        return;
    };
    let _ = std::fs::create_dir_all(parent);
    let _ = std::fs::write(parent.join("cgroup.subtree_control"), "+memory +pids +cpu");
    if std::fs::create_dir_all(cgroup).is_err() {
        eprintln!(
            "toold: cgroup: cannot create {} (limits disabled)",
            cgroup.display()
        );
        return;
    }
    let _ = std::fs::write(
        cgroup.join("memory.max"),
        manifest.mem_mb.saturating_mul(1024 * 1024).to_string(),
    );
    let _ = std::fs::write(cgroup.join("memory.swap.max"), "0");
    let _ = std::fs::write(cgroup.join("pids.max"), manifest.pids.to_string());
    // CPU rate cap: at most cpu_ms of CPU per 100ms period (1 core at most).
    let _ = std::fs::write(cgroup.join("cpu.max"), cgroup_cpu_max(manifest.cpu_ms));
}

pub fn place_in_cgroup(pid: u32, cgroup: &Path) {
    let _ = std::fs::write(cgroup.join("cgroup.procs"), pid.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seccomp_uses_target_syscall_numbers() {
        let strict = denied_syscalls(false);
        assert!(strict.contains(&libc::SYS_mount));
        assert!(strict.contains(&libc::SYS_ptrace));
        assert!(strict.contains(&libc::SYS_socket));
        assert!(strict.contains(&libc::SYS_connect));
        let networked = denied_syscalls(true);
        assert!(networked.contains(&libc::SYS_mount));
        assert!(!networked.contains(&libc::SYS_socket));
        assert!(!networked.contains(&libc::SYS_connect));
    }

    #[test]
    fn seccomp_arch_matches_target() {
        #[cfg(target_arch = "x86_64")]
        assert_eq!(audit_arch(), 0xC000_003E);
        #[cfg(target_arch = "aarch64")]
        assert_eq!(audit_arch(), 0xC000_00B7);
    }

    #[test]
    fn uid_is_stable_and_in_range() {
        let a = uid_for("fs.read");
        let b = uid_for("fs.read");
        let c = uid_for("calc");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!((UID_BASE..UID_BASE + 1000).contains(&a));
    }

    #[test]
    fn workspace_writers_share_uid() {
        let mut first = ToolManifest {
            name: "fs.write".into(),
            version: "0".into(),
            description: "".into(),
            exec: PathBuf::new(),
            transport: "stdio".into(),
            schema: None,
            read: vec![PathBuf::from("/work")],
            write: vec![PathBuf::from("/work")],
            net: false,
            mem_mb: 64,
            cpu_ms: 1000,
            pids: 4,
            fsize_mb: 8,
            timeout_ms: 15_000,
        };
        let second = ToolManifest {
            name: "fs.edit".into(),
            ..first.clone()
        };
        assert_eq!(uid_for_tool(&first), uid_for_tool(&second));
        first.write.clear();
        assert_ne!(uid_for_tool(&first), uid_for_tool(&second));
    }

    #[test]
    fn denylist_includes_ptrace_and_network_gate() {
        let with_net = denied_syscalls(true);
        let without_net = denied_syscalls(false);
        assert!(with_net.contains(&libc::SYS_ptrace));
        assert!(!with_net.contains(&libc::SYS_socket));
        assert!(without_net.contains(&libc::SYS_socket));
        assert!(without_net.len() > with_net.len());
    }

    #[test]
    fn cpu_and_memory_limits_are_derived_from_manifest() {
        assert_eq!(rlimit_cpu_seconds(1), 1);
        assert_eq!(rlimit_cpu_seconds(1000), 1);
        assert_eq!(rlimit_cpu_seconds(1001), 2);
        assert_eq!(rlimit_cpu_seconds(2000), 2);
        assert_eq!(rlimit_bytes(64), 64 * 1024 * 1024);
        assert_eq!(cgroup_cpu_max(2000), "100000 100000");
        assert_eq!(cgroup_cpu_max(500), "50000 100000");
        assert_eq!(cgroup_cpu_max(1), "1000 100000");
    }

    #[test]
    fn tools_never_listen_even_with_network() {
        let denied = denied_syscalls(true);
        for syscall in [
            libc::SYS_accept,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_accept4,
        ] {
            assert!(
                denied.contains(&syscall),
                "syscall {syscall} should be denied"
            );
        }
    }

    #[test]
    fn landlock_abi_probe_does_not_crash() {
        // Returns Some on modern kernels, None on kernels without landlock.
        let _ = abi_version();
    }

    #[test]
    fn missing_rule_path_is_skipped_not_fatal() {
        // ARM64 has no /lib64; the default-deny ruleset keeps it inaccessible.
        let missing = Path::new("/nonexistent-harnessos-landlock/lib64");
        match open_rule_path(missing) {
            Ok(None) => {}
            other => panic!("missing path must be Ok(None), got {other:?}"),
        }
    }

    #[test]
    fn existing_rule_path_opens_for_landlock() {
        match open_rule_path(Path::new("/tmp")) {
            Ok(Some(fd)) => {
                // SAFETY: closing the fd we just opened.
                unsafe { libc::close(fd) };
            }
            other => panic!("/tmp must open for a landlock rule, got {other:?}"),
        }
    }
}
