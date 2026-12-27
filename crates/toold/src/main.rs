//! toold — HarnessOS tool supervisor.
//!
//! Responsibilities (stage 4):
//!   - registry of `.tool` packages: system layer `/usr/lib/harness/tools`,
//!     user layer `/var/lib/harness/tools` (install/remove without restart);
//!   - JSON-RPC socket `/run/harness/tools.sock` for agentd and harnessctl;
//!   - sandboxed execution: landlock (fs), seccomp (syscalls + network off),
//!     uid drop, rlimits, cgroup v2 limits (`toold __sandbox_exec` helper).
//!
//! Environment overrides:
//!   HARNESSOS_TOOLS_SYSTEM_DIR  /usr/lib/harness/tools
//!   HARNESSOS_TOOLS_USER_DIR    /var/lib/harness/tools
//!   HARNESSOS_TOOLD_SOCKET      /run/harness/tools.sock
//!   TOOLD_ALLOW_UNSANDBOXED=1   dev-only escape hatch

// Logging must never panic: the daemon is built with `panic = "abort"` and a
// full filesystem turns `println!`/`eprintln!` into ENOSPC -> abort. These
// macros ignore write errors so tool supervision keeps running.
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

mod audit_tools;
mod capability;
mod filetools;
mod jobs;
mod manifest;
mod mcp;
mod observation;
mod proxy;
mod registry;
mod sandbox;
mod server;
mod shells;
mod spill;
mod storage;
mod update;

use registry::Registry;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_SYSTEM_DIR: &str = "/usr/lib/harness/tools";
const DEFAULT_SOCKET: &str = "/run/harness/tools.sock";

#[repr(C)]
struct PeerCred {
    pid: libc::pid_t,
    uid: libc::uid_t,
    gid: libc::gid_t,
}

const SO_PEERCRED: libc::c_int = 17;

fn peer_uid(stream: &std::os::unix::net::UnixStream) -> Option<u32> {
    use std::os::unix::io::AsRawFd;
    let mut cred = PeerCred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<PeerCred>() as libc::socklen_t;
    // SAFETY: getsockopt writes into a correctly sized `ucred`-shaped struct.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            SO_PEERCRED,
            &mut cred as *mut PeerCred as *mut libc::c_void,
            &mut len,
        )
    };
    if rc == 0 {
        Some(cred.uid)
    } else {
        None
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();

    if args.first().map(String::as_str) == Some("__sandbox_exec") {
        sandbox::exec_child();
    }

    let registry = registry_from_env();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("toold {VERSION}");
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") => {
            usage();
            ExitCode::SUCCESS
        }
        Some("list") => list(&registry),
        Some("install") => match args.get(1) {
            Some(package) => install(&registry, Path::new(package)),
            None => usage_error("install requires a .tool package path"),
        },
        Some("update") => match args.get(1) {
            Some(package) => update(&registry, Path::new(package)),
            None => usage_error("update requires a .tool package path"),
        },
        Some("rollback") => match args.get(1) {
            Some(name) => rollback(&registry, name),
            None => usage_error("rollback requires a tool name"),
        },
        Some("remove") => match args.get(1) {
            Some(name) => remove(&registry, name),
            None => usage_error("remove requires a tool name"),
        },
        Some("--check") => match registry.list() {
            Ok(tools) => {
                println!(
                    "toold: {} tool(s) in {} and {}",
                    tools.len(),
                    registry.system_dir.display(),
                    registry.user_dir.display()
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("toold: {err}");
                ExitCode::FAILURE
            }
        },
        Some(other) => usage_error(&format!("unknown command '{other}'")),
        None => run_daemon(registry),
    }
}

fn registry_from_env() -> Registry {
    let system_dir = env::var("HARNESSOS_TOOLS_SYSTEM_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_SYSTEM_DIR));
    let user_dir = env::var("HARNESSOS_TOOLS_USER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            harnessos_packages::PackageStore::new("/var/lib/harness")
                .kind_dir(harnessos_packages::PackageKind::Tool)
        });
    Registry::new(system_dir, user_dir)
}

fn usage() {
    println!("toold {VERSION} — HarnessOS tool supervisor");
    println!("usage: toold [--check] [--version]");
    println!("       toold list");
    println!("       toold install <package.tool>");
    println!("       toold update <package.tool>");
    println!("       toold rollback <name>");
    println!("       toold remove <name>");
    println!("       toold                     # run the daemon");
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("toold: {message} (try --help)");
    ExitCode::from(2)
}

fn update(registry: &Registry, package: &Path) -> ExitCode {
    match registry.update(package) {
        Ok(tool) => {
            println!(
                "toold: updated {} {}",
                tool.manifest.name, tool.manifest.version
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("toold: {err}");
            ExitCode::FAILURE
        }
    }
}

fn rollback(registry: &Registry, name: &str) -> ExitCode {
    match registry.rollback(name) {
        Ok(tool) => {
            println!(
                "toold: rolled back {} to {}",
                tool.manifest.name, tool.manifest.version
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("toold: {err}");
            ExitCode::FAILURE
        }
    }
}

fn list(registry: &Registry) -> ExitCode {
    match registry.list() {
        Ok(tools) => {
            if tools.is_empty() {
                println!("toold: no tools installed");
            }
            for tool in tools {
                println!(
                    "{:<12} {:<8} {:<6} {}",
                    tool.manifest.name,
                    tool.manifest.version,
                    if tool.system { "system" } else { "user" },
                    tool.dir.display()
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("toold: {err}");
            ExitCode::FAILURE
        }
    }
}

fn install(registry: &Registry, package: &Path) -> ExitCode {
    match registry.install(package) {
        Ok(tool) => {
            println!(
                "toold: installed {} {} into {}",
                tool.manifest.name,
                tool.manifest.version,
                tool.dir.display()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("toold: {err}");
            ExitCode::FAILURE
        }
    }
}

fn remove(registry: &Registry, name: &str) -> ExitCode {
    match registry.remove(name) {
        Ok(()) => {
            println!("toold: removed {name}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("toold: {err}");
            ExitCode::FAILURE
        }
    }
}

fn net_policy_from_env() -> server::NetPolicy {
    let path = env::var("HARNESSOS_CONFIG").unwrap_or_else(|_| "/etc/harness.toml".to_string());
    match fs::read_to_string(&path) {
        Ok(text) => match harnessos_config::parse(&text) {
            Ok(config) => server::NetPolicy::new(config.allow_net),
            Err(err) => {
                eprintln!("toold: cannot parse {path}: {err} (network tools denied)");
                server::NetPolicy::deny_all()
            }
        },
        Err(err) => {
            eprintln!("toold: cannot read {path}: {err} (network tools denied)");
            server::NetPolicy::deny_all()
        }
    }
}

fn run_daemon(registry: Registry) -> ExitCode {
    let net = net_policy_from_env();
    proxy::spawn(net.clone());
    let socket_path = env::var("HARNESSOS_TOOLD_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_SOCKET));

    if let Some(parent) = socket_path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            eprintln!("toold: cannot create {}: {err}", parent.display());
            return ExitCode::FAILURE;
        }
    }
    let _ = fs::create_dir_all(&registry.user_dir);
    let _ = fs::remove_file(&socket_path);
    let listener = match UnixListener::bind(&socket_path) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("toold: cannot bind {}: {err}", socket_path.display());
            return ExitCode::FAILURE;
        }
    };
    let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o660));
    // Agent runtimes run as harness-agent (gid 60042); the tool socket is
    // root-owned but group-accessible. Capability checks happen above this fd.
    if let Ok(c_path) = std::ffi::CString::new(socket_path.as_os_str().as_encoded_bytes()) {
        // SAFETY: chown on a valid NUL-terminated path; return value is ignored
        // in host test environments where the guest group may not exist.
        unsafe {
            libc::chown(c_path.as_ptr(), 0, 60_042);
        }
    }

    let tools = registry.list().map(|tools| tools.len()).unwrap_or(0);
    println!("toold {VERSION} (pid {})", std::process::id());
    println!(
        "toold: system {}, user {}",
        registry.system_dir.display(),
        registry.user_dir.display()
    );
    println!("toold: {tools} tool(s), socket {}", socket_path.display());
    println!("toold: ready");

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                let peer_uid = peer_uid(&stream);
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
                let reader_stream = match stream.try_clone() {
                    Ok(stream) => stream,
                    Err(_) => continue,
                };
                let mut reader = BufReader::new(reader_stream);
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                let cap_key =
                    harnessos_cap_token::read_key(std::path::Path::new("/run/harness/cap.key"))
                        .ok();
                let response = server::handle_line_with_identity(
                    line.trim(),
                    &registry,
                    &net,
                    peer_uid,
                    cap_key.as_deref(),
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(b"\n");
                let _ = stream.flush();
            }
            Err(err) => eprintln!("toold: accept error: {err}"),
        }
    }
    ExitCode::SUCCESS
}
