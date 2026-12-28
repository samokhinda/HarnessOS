//! harnessd — service supervisor and control API for HarnessOS.
//!
//! Boot contract (stage 1):
//!   - load `/etc/harness.toml` (minimal TOML subset parser);
//!   - start `llama-server`, `agentd`, `toold` (missing binaries are reported, not fatal);
//!   - expose a JSON-RPC 2.0 control socket at `/run/harness/control.sock`;
//!     clients are served on their own threads so a long `agent.call` cannot
//!     stall the supervisor loop;
//!   - write `/run/harness/ready` once services are started;
//!   - refresh `/run/harness/heartbeat` every second (pid1 watchdog);
//!   - restart crashed services with exponential backoff;
//!   - stop cleanly on SIGTERM/SIGINT or the `stop` RPC.
//!
//! Environment overrides (tests, CI):
//!   HARNESSOS_CONFIG   config path (default /etc/harness.toml)
//!   HARNESSOS_RUN_DIR  run directory (default /run/harness)

// Logging must never panic: the daemon is built with `panic = "abort"` and a
// full root filesystem turns `eprintln!` into ENOSPC -> abort. These macros
// ignore write errors so supervision keeps running.
macro_rules! println {
    () => {{
        $crate::say(format_args!(""))
    }};
    ($($arg:tt)*) => {{
        $crate::say(format_args!($($arg)*))
    }};
}

macro_rules! eprintln {
    () => {{
        $crate::say_err(format_args!(""))
    }};
    ($($arg:tt)*) => {{
        $crate::say_err(format_args!($($arg)*))
    }};
}

mod agent_forge;
mod agent_manager;
mod app_services;
mod control;
mod developer;
mod ipc;
mod runtime;
mod schedule;
mod services;
mod storage;

/// Best-effort stdout line (ignores ENOSPC/closed pipes).
pub fn say(args: std::fmt::Arguments<'_>) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(args);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// Best-effort stderr line.
pub fn say_err(args: std::fmt::Arguments<'_>) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_fmt(args);
    let _ = err.write_all(b"\n");
    let _ = err.flush();
}

use harnessos_config as config;
use harnessos_llm as llm;

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_manager::AgentManager;
use control::{ControlReply, ControlState};
use llm::{LlmState, SharedLlmState, LOCAL_LLM_ADDR};
use services::Supervisor;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_CONFIG: &str = "/etc/harness.toml";
const DEFAULT_RUN_DIR: &str = "/run/harness";
const DEFAULT_STATE_DIR: &str = "/var/lib/harness";

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: libc::c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

fn main() -> ExitCode {
    // A crash in an IPC/control thread must leave a trace. The daemon is built
    // with `panic = "abort"`, so the default hook's stderr may be lost when the
    // service is supervised without a terminal.
    std::panic::set_hook(Box::new(|info| {
        let message = format!("harnessd panic: {info}\n");
        let _ = std::fs::write("/var/lib/harness/harnessd.panic", message.as_bytes());
        eprintln!("{message}");
    }));
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let mut config_path =
        env::var("HARNESSOS_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.to_string());
    let mut check_only = false;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--version" | "-V" => {
                println!("harnessd {VERSION}");
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                usage();
                return ExitCode::SUCCESS;
            }
            "--check" => check_only = true,
            "--config" | "-c" => {
                index += 1;
                if index >= args.len() {
                    eprintln!("harnessd: --config requires a path");
                    return ExitCode::from(2);
                }
                config_path = args[index].clone();
            }
            other => {
                eprintln!("harnessd: unknown argument '{other}' (try --help)");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    let path = PathBuf::from(&config_path);
    let config = match load_config(&path) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("harnessd: {err}");
            return ExitCode::FAILURE;
        }
    };

    if check_only {
        println!(
            "harnessd: config OK ({}): model={} tools={}",
            path.display(),
            config.model.name,
            config.tools_enabled.len()
        );
        return ExitCode::SUCCESS;
    }

    run(path, config)
}

fn prepare_system_agent_dirs() {
    let _ = fs::create_dir_all("/run/harness/system");
    let _ = fs::create_dir_all("/var/lib/harness/system");
    let _ = fs::set_permissions(
        "/run/harness/system",
        std::fs::Permissions::from_mode(0o777),
    );
    let _ = fs::set_permissions(
        "/var/lib/harness/system",
        std::fs::Permissions::from_mode(0o777),
    );
    for path in ["/run/harness/system", "/var/lib/harness/system"] {
        if let Ok(c_path) = std::ffi::CString::new(path) {
            // SAFETY: valid NUL-terminated path; best-effort ownership.
            unsafe {
                libc::chown(c_path.as_ptr(), 60_050, 60_050);
            }
        }
    }
    let _ = fs::set_permissions("/work", std::fs::Permissions::from_mode(0o777));
    // The shared ask_user mailbox lives under /work, which is writable by
    // agents. `.harness` itself may already have been created by the root-owned
    // spill writer, so prepare the question directory here as root; otherwise
    // ask_user cannot create its file and the operator's answer is rejected.
    let _ = fs::create_dir_all("/work/.harness/questions");
    let _ = fs::create_dir_all("/work/.harness/memory/team");
    let _ = fs::create_dir_all("/work/.harness/memory/os");
    let _ = fs::set_permissions("/work/.harness", std::fs::Permissions::from_mode(0o755));
    let _ = fs::set_permissions(
        "/work/.harness/questions",
        std::fs::Permissions::from_mode(0o777),
    );
    let _ = fs::set_permissions(
        "/work/.harness/memory",
        std::fs::Permissions::from_mode(0o755),
    );
    let _ = fs::set_permissions(
        "/work/.harness/memory/team",
        std::fs::Permissions::from_mode(0o777),
    );
    let _ = fs::set_permissions(
        "/work/.harness/memory/os",
        std::fs::Permissions::from_mode(0o777),
    );
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/var/lib/harness/audit.jsonl");
    if let Ok(c_path) = std::ffi::CString::new("/var/lib/harness/audit.jsonl") {
        // SAFETY: valid NUL-terminated path; best-effort ownership.
        unsafe {
            libc::chown(c_path.as_ptr(), u32::MAX, 60_052);
        }
    }
    let _ = fs::set_permissions(
        "/var/lib/harness/audit.jsonl",
        std::fs::Permissions::from_mode(0o640),
    );
    let _ = fs::create_dir_all("/var/lib/harness/updates");
    if let Ok(c_path) = std::ffi::CString::new("/var/lib/harness/updates") {
        // SAFETY: valid NUL-terminated path; best-effort ownership.
        unsafe {
            libc::chown(c_path.as_ptr(), 60_054, 60_054);
        }
    }
    let _ = fs::set_permissions(
        "/var/lib/harness/updates",
        std::fs::Permissions::from_mode(0o770),
    );
    let _ = fs::create_dir_all("/var/lib/harness/checkpoints");
    if let Ok(c_path) = std::ffi::CString::new("/var/lib/harness/checkpoints") {
        // SAFETY: valid NUL-terminated path; best-effort ownership.
        unsafe {
            libc::chown(c_path.as_ptr(), 60_051, 60_051);
        }
    }
    let _ = fs::set_permissions(
        "/var/lib/harness/checkpoints",
        std::fs::Permissions::from_mode(0o770),
    );
    for role in ["stored", "logd", "guardd", "updated", "netd", "memd"] {
        let dir = PathBuf::from("/var/lib/harness/system").join(role);
        let _ = fs::create_dir_all(&dir);
        let uid = services::system_uid(role);
        if let Ok(c_path) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) {
            // SAFETY: valid NUL-terminated path; best-effort ownership.
            unsafe {
                libc::chown(c_path.as_ptr(), uid, uid);
            }
        }
    }
}

fn usage() {
    println!("harnessd {VERSION} — HarnessOS supervisor");
    println!("usage: harnessd [--config PATH] [--check] [--version] [--help]");
    println!("  --config PATH  path to harness.toml (default {DEFAULT_CONFIG})");
    println!("  --check        parse the config and exit");
}

fn load_config(path: &Path) -> Result<config::Config, String> {
    match fs::read_to_string(path) {
        Ok(text) => config::parse(&text).map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!(
                "harnessd: config {} not found, using compiled defaults",
                path.display()
            );
            Ok(config::Config::default())
        }
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

fn run(config_path: PathBuf, config: config::Config) -> ExitCode {
    let run_dir = PathBuf::from(
        env::var("HARNESSOS_RUN_DIR").unwrap_or_else(|_| DEFAULT_RUN_DIR.to_string()),
    );
    let state_dir = PathBuf::from(
        env::var("HARNESSOS_STATE_DIR").unwrap_or_else(|_| DEFAULT_STATE_DIR.to_string()),
    );
    if let Err(err) = fs::create_dir_all(&run_dir) {
        eprintln!("harnessd: cannot create {}: {err}", run_dir.display());
        return ExitCode::FAILURE;
    }
    // 0711 allows the agent uid to traverse to its own per-agent socket while
    // keeping the run directory unlistable for non-root users.
    let _ = fs::set_permissions(&run_dir, fs::Permissions::from_mode(0o711));

    let socket_path = run_dir.join("control.sock");
    let ready_path = run_dir.join("ready");
    let heartbeat_path = run_dir.join("heartbeat");

    let _ = fs::remove_file(&socket_path);
    let listener = match UnixListener::bind(&socket_path) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("harnessd: cannot bind {}: {err}", socket_path.display());
            return ExitCode::FAILURE;
        }
    };
    let _ = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600));
    if let Err(err) = listener.set_nonblocking(true) {
        eprintln!("harnessd: cannot set nonblocking mode: {err}");
        return ExitCode::FAILURE;
    }

    let ipc_listener = match ipc::bind() {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("harnessd: cannot bind agent IPC: {err}");
            return ExitCode::FAILURE;
        }
    };

    prepare_system_agent_dirs();
    let supervisor = Arc::new(Mutex::new(Supervisor::discover(&config)));
    print_banner(&config, &config_path, &socket_path);

    {
        let Ok(mut guard) = supervisor.lock() else {
            eprintln!("harnessd: supervisor lock poisoned");
            return ExitCode::FAILURE;
        };
        guard.start_all();
        for service in &guard.services {
            let pid = service
                .pid()
                .map(|pid| format!(" (pid {pid})"))
                .unwrap_or_default();
            println!(
                "harnessd: service {} = {}{pid}",
                service.name(),
                service.state_str()
            );
            if let Some(error) = service.last_error() {
                println!("harnessd:   {error}");
            }
        }
        println!(
            "harnessd: services: {}/{} running",
            guard.running(),
            guard.services.len()
        );
    }

    let assistant = match AgentManager::new_with_default(
        &state_dir,
        Path::new("/var/log/harness"),
        &config.default_agent,
    ) {
        Ok(mut manager) => {
            if let Err(err) = manager.ensure_system_manifests() {
                eprintln!("harnessd: built-in app-manager install failed: {err}");
            }
            if let Err(err) = manager.seed_agent_default_models() {
                eprintln!("harnessd: default-model seeding failed: {err}");
            }
            if let Err(err) = manager.start() {
                eprintln!("harnessd: assistant start failed: {err}");
            }
            Arc::new(Mutex::new(manager))
        }
        Err(err) => {
            eprintln!("harnessd: assistant registry unavailable: {err}");
            Arc::new(Mutex::new(AgentManager::in_memory()))
        }
    };

    if let Err(err) = fs::write(&ready_path, std::process::id().to_string()) {
        eprintln!("harnessd: cannot write ready file: {err}");
        return ExitCode::FAILURE;
    }

    install_signal_handlers();

    let llm_state: SharedLlmState = Arc::new(Mutex::new(LlmState::default()));
    {
        let llm_state = llm_state.clone();
        let llm_run_dir = run_dir.clone();
        let model = config.model.name.clone();
        let probe_addr = config::local_url_addr(&config.model.local_url)
            .unwrap_or_else(|_| LOCAL_LLM_ADDR.to_string());
        // Smoke on emulated TCG raises the readiness budget via the kernel
        // cmdline (harnessos.llmtimeout); default stays 600s like pid1.
        let wait_secs = std::fs::read_to_string("/proc/cmdline")
            .ok()
            .and_then(|cmdline| {
                cmdline
                    .split_whitespace()
                    .find_map(|p| p.strip_prefix("harnessos.llmtimeout="))
                    .and_then(|v| v.parse::<u64>().ok())
            })
            .map(|v| v.clamp(10, 3600))
            .unwrap_or(600);
        std::thread::spawn(move || {
            match llm::wait_ready(&probe_addr, &model, Duration::from_secs(wait_secs)) {
                Ok(sample) => {
                    let _ = fs::write(llm_run_dir.join("llm_ready"), &sample);
                    if let Ok(mut guard) = llm_state.lock() {
                        guard.ready = true;
                        guard.sample = Some(sample.clone());
                    }
                    println!("harnessd: llm selftest ok: {sample}");
                }
                Err(err) => {
                    if let Ok(mut guard) = llm_state.lock() {
                        guard.last_error = Some(err.clone());
                    }
                    println!("harnessd: llm selftest failed: {err}");
                }
            }
        });
    }

    let runtime = Arc::new(Mutex::new(runtime::RuntimeManager::new(PathBuf::from(
        "/var/lib/harness/runtimes",
    ))));

    let app_services = Arc::new(Mutex::new(app_services::AppServiceManager::new(
        PathBuf::from(&state_dir),
    )));

    let storage = Arc::new(Mutex::new(storage::StorageManager::new(
        PathBuf::from(&state_dir),
        PathBuf::from("/work"),
        storage::StorageLimits {
            work_quota_bytes: config.storage.work_quota_mb.saturating_mul(1024 * 1024),
            ..storage::StorageLimits::default()
        },
    )));

    let state = Arc::new(ControlState {
        started: Instant::now(),
        config_path: config_path.display().to_string(),
        model: std::sync::Mutex::new(config.model.clone()),
        config,
        supervisor: supervisor.clone(),
        assistant: assistant.clone(),
        llm: llm_state.clone(),
        audit_rate: std::sync::Mutex::new(std::collections::HashMap::new()),
        storage: storage.clone(),
        app_services: app_services.clone(),
        runtime: runtime.clone(),
    });

    // Bring up declared services for already-installed, running applications
    // (reconcile after boot or a harnessd restart).
    if let Ok(mut services) = app_services.lock() {
        if let Ok(manager) = assistant.lock() {
            let ids: Vec<harnessos_agent_core::AgentId> = manager
                .catalog_json()
                .as_array()
                .map(|items: &Vec<serde_json::Value>| {
                    items
                        .iter()
                        .filter_map(|item: &serde_json::Value| {
                            item.get("id")
                                .and_then(serde_json::Value::as_str)
                                .and_then(|id| harnessos_agent_core::AgentId::parse(id).ok())
                        })
                        .collect()
                })
                .unwrap_or_default();
            for id in ids {
                let specs = manager.service_specs(&id);
                if !specs.is_empty() {
                    let _ = services.reconcile(&id, &specs, manager.is_running(&id));
                }
            }
        }
    }

    let mut last_heartbeat = Instant::now() - Duration::from_secs(5);
    println!("harnessd: ready");

    loop {
        if SHUTDOWN.load(Ordering::SeqCst) {
            break;
        }

        if last_heartbeat.elapsed() >= Duration::from_secs(1) {
            let _ = fs::write(&heartbeat_path, unix_now().to_string());
            last_heartbeat = Instant::now();
        }

        if let Ok(mut guard) = supervisor.lock() {
            guard.tick();
        }
        if let Ok(mut guard) = assistant.lock() {
            guard.tick();
        }
        if let Ok(mut guard) = app_services.lock() {
            guard.tick();
        }
        schedule::tick(&assistant, Path::new(&state_dir));

        loop {
            match listener.accept() {
                Ok((stream, _address)) => {
                    // Thread per client: a long agent.call (up to 3600s under
                    // TCG) must not block the loop, or the heartbeat goes
                    // stale and the pid1 watchdog kills harnessd mid-call.
                    let state = Arc::clone(&state);
                    if let Err(err) = std::thread::Builder::new()
                        .name("control-client".into())
                        .spawn(move || handle_client(stream, &state))
                    {
                        eprintln!("harnessd: control thread spawn failed: {err}");
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(err) => {
                    eprintln!("harnessd: accept error: {err}");
                    break;
                }
            }
        }
        loop {
            match ipc_listener.accept() {
                Ok((stream, _address)) => {
                    let state = Arc::clone(&state);
                    if let Err(err) = std::thread::Builder::new()
                        .name("ipc-client".into())
                        .spawn(move || ipc::handle_client(stream, &state))
                    {
                        eprintln!("harnessd: IPC thread spawn failed: {err}");
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(err) => {
                    eprintln!("harnessd: IPC accept error: {err}");
                    break;
                }
            }
        }

        std::thread::sleep(Duration::from_millis(100));
    }

    if let Ok(mut guard) = supervisor.lock() {
        guard.stop_all();
    }
    if let Ok(mut guard) = assistant.lock() {
        let _ = guard.stop();
    }
    let _ = fs::remove_file(&ready_path);
    let _ = fs::remove_file(&socket_path);
    let _ = fs::remove_file(&heartbeat_path);
    let _ = fs::remove_file(run_dir.join("llm_ready"));
    let _ = fs::remove_file(ipc::IPC_SOCKET);
    println!("harnessd: stopped");
    ExitCode::SUCCESS
}

fn handle_client(stream: UnixStream, state: &ControlState) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }

    let ControlReply { payload } = control::handle_line(line.trim(), state);

    let mut writer = stream;
    let _ = writer.write_all(payload.as_bytes());
    let _ = writer.write_all(b"\n");
    let _ = writer.flush();
}

fn print_banner(config: &config::Config, config_path: &Path, socket: &Path) {
    println!("harnessd {VERSION} (pid {})", std::process::id());
    println!(
        "harnessd: config {} (autonomy {}, watchdog {}s)",
        config_path.display(),
        config.autonomy,
        config.watchdog_s
    );
    println!(
        "harnessd: model {} ctx={} threads={} mem_budget={}MB",
        config.model.name, config.model.ctx, config.model.threads, config.model.mem_budget_mb
    );
    println!("harnessd: control socket {}", socket.display());
}

fn install_signal_handlers() {
    // SAFETY: sigaction is zero-initialised, then the handler and mask are set;
    // the handler only performs an atomic store.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_signal as *const () as usize;
        action.sa_flags = 0;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGTERM, libc::SIGINT] {
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
