//! Service discovery and supervision for `harnessd`.
//!
//! Stage 1 supervises core services:
//!   - `llama-server` — the LLM HTTP endpoint (started only when the model file exists);
//!   - `toold`        — the tool supervisor;
//!   - `llmgw`, `sshd`.
//!
//! `agentd` is spawned by the P1 assistant registry (`assistant.rs`) instead of
//! this generic supervisor, because it needs an ACB/cgroup identity.
//!
//! Missing binaries are reported as `missing` instead of failing the boot, so a
//! scaffold image still reaches a usable control socket. Crashed services are
//! restarted with exponential backoff.

use harnessos_config::Config;
use serde_json::{json, Value};
use std::fs;
use std::fs::OpenOptions;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const LLAMA_CANDIDATES: [&str; 3] = [
    "/usr/lib/harness/llama/llama-server",
    "/usr/lib/harness/llama-server",
    "/usr/bin/llama-server",
];
pub const AGENTD_BIN: &str = "/usr/lib/harness/agentd";
pub const AGENT_RUNTIME_BIN: &str = "/usr/lib/harness/agent-runtime";
pub const TOOLD_BIN: &str = "/usr/lib/harness/toold";
pub const SSHD_CANDIDATES: [&str; 2] = ["/usr/sbin/dropbear", "/sbin/dropbear"];
pub const LLM_PORT: u16 = 8081;
pub const LLMGW_BIN: &str = "/usr/lib/harness/llmgw";
pub const WEBGW_BIN: &str = "/usr/lib/harness/webgw";
pub const SERVICEGW_BIN: &str = "/usr/lib/harness/servicegw";
pub const HARNESSUI_BROKER_BIN: &str = "/usr/lib/harness/harnessui-broker";
pub const HARNESSUI_BIN: &str = "/usr/lib/harness/start-ui";
pub const SYSTEM_AGENT_BIN: &str = "/usr/lib/harness/system-agent";
pub const SYSTEM_AGENT_UID: u32 = 60_050;
/// cap-token HMAC key. Root-only on disk; injected into system-agent roles as
/// hex because roles run as uid 60051-60055 and cannot read a 0600 root file.
pub const CAP_KEY_PATH: &str = "/run/harness/cap.key";
pub const SYSTEM_CAP_KEY_ENV: &str = "HARNESSOS_SYSTEM_CAP_KEY";

pub fn system_uid(role: &str) -> u32 {
    match role {
        "stored" => 60_051,
        "logd" => 60_052,
        "guardd" => 60_053,
        "updated" => 60_054,
        "netd" => 60_055,
        // memd is the privileged memory supervisor: it aggregates and evicts
        // cross-agent memory stores, so it runs as root inside its cgroup.
        "memd" => 0,
        _ => SYSTEM_AGENT_UID,
    }
}
pub const UI_UID: u32 = 60_043;
pub const UI_GID: u32 = 60_043;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Missing,
    Running,
    Backoff,
    Stopped,
    /// The local model is provided by an external llama-server (for example
    /// on the macOS host through QEMU user networking). No child is spawned.
    External,
}

impl ServiceState {
    pub fn as_str(self) -> &'static str {
        match self {
            ServiceState::Missing => "missing",
            ServiceState::Running => "running",
            ServiceState::Backoff => "backoff",
            ServiceState::Stopped => "stopped",
            ServiceState::External => "external",
        }
    }
}

pub struct Service {
    pub name: String,
    binary: Option<PathBuf>,
    args: Vec<String>,
    child: Option<Child>,
    state: ServiceState,
    restarts: u32,
    retry_at: Option<Instant>,
    last_error: Option<String>,
    cgroup: Option<PathBuf>,
    memory_max_mb: Option<u64>,
    uid: Option<u32>,
    gid: Option<u32>,
    env: Vec<(String, String)>,
}

impl Service {
    fn new(
        name: &str,
        binary: Option<PathBuf>,
        args: Vec<String>,
        last_error: Option<String>,
    ) -> Self {
        let state = if binary.is_some() {
            ServiceState::Stopped
        } else {
            ServiceState::Missing
        };
        Self {
            name: name.to_string(),
            binary,
            args,
            child: None,
            state,
            restarts: 0,
            retry_at: None,
            last_error,
            cgroup: None,
            memory_max_mb: None,
            uid: None,
            gid: None,
            env: Vec::new(),
        }
    }

    fn external(name: &str, url: &str) -> Self {
        let mut service = Self::new(
            name,
            None,
            Vec::new(),
            Some(format!("external llama-server: {url}")),
        );
        service.state = ServiceState::External;
        service
    }

    /// Run the service inside a cgroup v2 path (created by pid1).
    fn with_cgroup(mut self, path: &str, memory_max_mb: Option<u64>) -> Self {
        self.cgroup = Some(PathBuf::from(path));
        self.memory_max_mb = memory_max_mb;
        self
    }

    fn with_uid(mut self, uid: u32, gid: u32) -> Self {
        self.uid = Some(uid);
        self.gid = Some(gid);
        self
    }
    /// Extra environment for the child (e.g. the system cap-token key).
    fn with_env(mut self, key: &str, value: String) -> Self {
        self.env.push((key.to_string(), value));
        self
    }
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn state_str(&self) -> &'static str {
        self.state.as_str()
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|child| child.id())
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Start the service if a binary is available.
    pub fn start(&mut self) {
        if self.state == ServiceState::External {
            return;
        }
        if self.state == ServiceState::Missing || self.binary.is_none() {
            self.state = ServiceState::Missing;
            return;
        }
        if self.spawn() {
            self.state = ServiceState::Running;
        }
    }

    /// Advance the state machine: restart on exit, retry when due.
    pub fn tick(&mut self) {
        match self.state {
            ServiceState::Running => {
                let Some(child) = self.child.as_mut() else {
                    self.state = ServiceState::Backoff;
                    self.schedule_retry("child handle missing");
                    return;
                };
                match child.try_wait() {
                    Ok(Some(status)) => {
                        self.child = None;
                        self.schedule_retry(format!("exited with {status}"));
                    }
                    Ok(None) => {}
                    Err(err) => {
                        self.child = None;
                        self.schedule_retry(format!("wait failed: {err}"));
                    }
                }
            }
            ServiceState::Backoff => {
                if self.retry_at.map(|at| Instant::now() >= at).unwrap_or(true) && self.spawn() {
                    self.state = ServiceState::Running;
                }
            }
            ServiceState::Missing | ServiceState::Stopped | ServiceState::External => {}
        }
    }

    fn schedule_retry(&mut self, reason: impl Into<String>) {
        self.restarts += 1;
        self.last_error = Some(reason.into());
        self.retry_at = Some(Instant::now() + Duration::from_secs(next_backoff(self.restarts)));
        self.state = ServiceState::Backoff;
    }

    fn spawn(&mut self) -> bool {
        let Some(binary) = self.binary.clone() else {
            return false;
        };
        let log_dir = Path::new("/var/log/harness");
        let _ = fs::create_dir_all(log_dir);
        let log_path = log_dir.join(format!("{}.log", self.name));
        let (stdout, stderr) = match OpenOptions::new().create(true).append(true).open(&log_path) {
            Ok(file) => match file.try_clone() {
                Ok(clone) => (Stdio::from(clone), Stdio::from(file)),
                Err(_) => (Stdio::null(), Stdio::null()),
            },
            Err(_) => (Stdio::null(), Stdio::null()),
        };
        let mut command = Command::new(&binary);
        command
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr);
        for (key, value) in &self.env {
            command.env(key, value);
        }
        if let (Some(uid), Some(gid)) = (self.uid, self.gid) {
            // SAFETY: child-side setup before exec; drop supplementary groups
            // and switch to the service uid/gid.
            unsafe {
                command.pre_exec(move || {
                    if libc::setgroups(0, std::ptr::null()) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::setgid(gid) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::setuid(uid) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        match command.spawn() {
            Ok(child) => {
                let pid = child.id();
                if let Some(cgroup) = &self.cgroup {
                    let _ = fs::create_dir_all(cgroup);
                    if let Some(megabytes) = self.memory_max_mb {
                        // A shared cgroup path hosts several services (llama +
                        // embedding under harness/llm): each spawn would
                        // overwrite memory.max with its own smaller budget and
                        // OOM-kill the neighbour mid-warmup. Never lower a
                        // limit another service already set; raise it instead.
                        let requested = megabytes.saturating_mul(1024 * 1024);
                        let current = fs::read_to_string(cgroup.join("memory.max"))
                            .ok()
                            .and_then(|value| value.trim().parse::<u64>().ok());
                        let limit = match current {
                            Some(existing) => existing.max(requested),
                            None => requested,
                        };
                        let _ = fs::write(cgroup.join("memory.max"), limit.to_string());
                    }
                    let _ = fs::write(cgroup.join("cgroup.procs"), pid.to_string());
                }
                self.child = Some(child);
                self.retry_at = None;
                self.last_error = None;
                true
            }
            Err(err) => {
                self.schedule_retry(format!("spawn failed: {err}"));
                false
            }
        }
    }

    pub fn stop(&mut self) {
        if self.state == ServiceState::External {
            return;
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.state = ServiceState::Stopped;
    }

    pub fn status(&self) -> Value {
        json!({
            "name": self.name,
            "state": self.state.as_str(),
            "pid": self.pid(),
            "restarts": self.restarts,
            "last_error": self.last_error,
        })
    }
}

pub struct Supervisor {
    pub services: Vec<Service>,
}

impl Supervisor {
    pub fn discover(config: &Config) -> Self {
        let mut services = vec![
            llama_service(config),
            Service::new(
                "llmgw",
                existing(LLMGW_BIN),
                Vec::new(),
                missing_error(LLMGW_BIN),
            )
            .with_cgroup("/sys/fs/cgroup/harness/system", None),
            Service::new(
                "webgw",
                existing(WEBGW_BIN),
                Vec::new(),
                missing_error(WEBGW_BIN),
            )
            .with_cgroup("/sys/fs/cgroup/harness/system", None),
            Service::new(
                "servicegw",
                existing(SERVICEGW_BIN),
                Vec::new(),
                missing_error(SERVICEGW_BIN),
            )
            .with_cgroup("/sys/fs/cgroup/harness/system", None),
            Service::new(
                "toold",
                existing(TOOLD_BIN),
                Vec::new(),
                missing_error(TOOLD_BIN),
            )
            .with_cgroup("/sys/fs/cgroup/harness/system", None),
            Service::new(
                "harnessui-broker",
                existing(HARNESSUI_BROKER_BIN),
                Vec::new(),
                missing_error(HARNESSUI_BROKER_BIN),
            )
            .with_cgroup("/sys/fs/cgroup/harness/system", None),
            Service::new(
                "harnessui",
                existing(HARNESSUI_BIN),
                Vec::new(),
                missing_error(HARNESSUI_BIN),
            )
            .with_cgroup("/sys/fs/cgroup/harness/system", None)
            .with_uid(UI_UID, UI_GID),
            sshd_service(),
            system_service("stored"),
            system_service("logd"),
            system_service("guardd"),
            system_service("updated"),
            system_service("netd"),
            system_service("memd"),
        ];
        if let Some(embedding) = embedding_service(config) {
            services.push(embedding);
        }
        Self { services }
    }

    pub fn start_all(&mut self) {
        for service in &mut self.services {
            service.start();
        }
    }

    pub fn tick(&mut self) {
        for service in &mut self.services {
            service.tick();
        }
    }

    pub fn stop_all(&mut self) {
        for service in &mut self.services {
            service.stop();
        }
    }

    /// Rebuild and restart only llama-server from a freshly parsed config.
    /// Used for local-model tuning so saving settings does not kill the UI
    /// broker (which a full harnessd restart would do).
    pub fn reload_llama(&mut self, config: &Config) -> bool {
        let Some(service) = self.services.first_mut() else {
            return false;
        };
        if service.name() != "llama-server" {
            return false;
        }
        let was_running = service.state_str() == "running";
        let was_external = service.state_str() == "external";
        service.stop();
        let mut replacement = llama_service(config);
        // Switching external -> managed must start the newly supervised local
        // process even though no local child was running before.
        if !config.model.external && (was_running || was_external) {
            replacement.start();
        }
        *service = replacement;
        true
    }

    /// Rebuild/restart only the LLM gateway after the local upstream URL or
    /// external/managed mode changed. The rest of harnessd/UI stays alive.
    pub fn reload_llmgw(&mut self) -> bool {
        let Some(service) = self
            .services
            .iter_mut()
            .find(|service| service.name() == "llmgw")
        else {
            return false;
        };
        let was_running = service.state_str() == "running";
        service.stop();
        if was_running {
            service.start();
        }
        true
    }

    pub fn running(&self) -> usize {
        self.services
            .iter()
            .filter(|service| service.state_str() == "running")
            .count()
    }

    pub fn status(&self) -> Value {
        json!({
            "services": self.services.iter().map(Service::status).collect::<Vec<_>>(),
        })
    }
}

fn system_service(role: &str) -> Service {
    let mut service = Service::new(
        &format!("system-{role}"),
        existing(SYSTEM_AGENT_BIN),
        vec![
            "--role".to_string(),
            role.to_string(),
            "--socket".to_string(),
            format!("/run/harness/system/{role}.sock"),
            "--state-dir".to_string(),
            format!("/var/lib/harness/system/{role}"),
        ],
        missing_error(SYSTEM_AGENT_BIN),
    )
    // `/harness/system` is shared by the system roles and by the UI services
    // (harnessui, harnessui-broker, llmgw, ...). 64 MiB was enough for the
    // tiny roles alone but OOM-killed the UI while loading a multi-megabyte
    // transcript. Keep the shared system budget large enough for history reads.
    .with_cgroup("/sys/fs/cgroup/harness/system", Some(512))
    .with_uid(system_uid(role), system_uid(role));
    if let Some(key) = system_cap_key_hex() {
        service = service.with_env(SYSTEM_CAP_KEY_ENV, key);
    }
    service
}

/// Hex-encoded cap-token key for the system roles, created on first boot if
/// missing (root-only file, 0600). Without a key, roles fall back to
/// root-only access instead of accepting unverified tokens.
fn system_cap_key_hex() -> Option<String> {
    let path = Path::new(CAP_KEY_PATH);
    let key = match harnessos_cap_token::read_key(path) {
        Ok(key) => key,
        Err(_) => match create_cap_key(path) {
            Ok(key) => key,
            Err(err) => {
                crate::say_err(format_args!(
                    "harnessd: system cap key unavailable: {err}\n"
                ));
                return None;
            }
        },
    };
    let mut hex = String::with_capacity(64);
    for byte in key {
        hex.push_str(&format!("{byte:02x}"));
    }
    Some(hex)
}

fn create_cap_key(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut key = [0u8; 32];
    let mut urandom =
        fs::File::open("/dev/urandom").map_err(|err| format!("open /dev/urandom: {err}"))?;
    urandom
        .read_exact(&mut key)
        .map_err(|err| format!("read /dev/urandom: {err}"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("create {}: {err}", parent.display()))?;
    }
    fs::write(path, key).map_err(|err| format!("write {}: {err}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    Ok(key.to_vec())
}

/// Restart delay after `restarts` consecutive failures: 2, 4, 8, 16, 30, 30…
pub fn next_backoff(restarts: u32) -> u64 {
    let shift = restarts.min(5);
    (1u64 << shift).min(30)
}

/// Key-only SSH. `-R` generates host keys into the state-backed /etc/dropbear
/// symlink; `-s` disables password authentication.
fn sshd_service() -> Service {
    let binary = SSHD_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|path| path.exists());
    let error = if binary.is_some() {
        None
    } else {
        Some("dropbear not installed".to_string())
    };
    Service::new(
        "sshd",
        binary,
        vec![
            "-F".into(),
            "-E".into(),
            "-s".into(),
            "-R".into(),
            "-p".into(),
            "22".into(),
        ],
        error,
    )
    .with_cgroup("/sys/fs/cgroup/harness/system", None)
}

pub(crate) fn llama_service(config: &Config) -> Service {
    if config.model.external {
        return Service::external("llama-server", &config.model.local_url);
    }
    let Some(binary) = LLAMA_CANDIDATES
        .iter()
        .find_map(|candidate| existing(candidate))
    else {
        return Service::new(
            "llama-server",
            None,
            Vec::new(),
            Some(format!("binary not found: {}", LLAMA_CANDIDATES.join(", "))),
        );
    };

    if !Path::new(&config.model.path).is_file() {
        return Service::new(
            "llama-server",
            None,
            Vec::new(),
            Some(format!("model not found: {}", config.model.path)),
        );
    }

    let mut args = vec![
        "-m".to_string(),
        config.model.path.clone(),
        "-c".to_string(),
        config.model.ctx.to_string(),
        "-t".to_string(),
        config.model.threads.to_string(),
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        LLM_PORT.to_string(),
        "--jinja".to_string(),
        "--batch-size".to_string(),
        config.model.batch_size.to_string(),
        "--ubatch-size".to_string(),
        config.model.ubatch_size.to_string(),
        "--parallel".to_string(),
        config.model.parallel.to_string(),
        // Explicit --parallel disables llama-server's auto-unified KV default.
        // Keep one shared context (the user-visible ctx), not ctx/parallel per
        // slot: otherwise ctx=8192 with parallel=4 silently becomes 2048.
        "--kv-unified".to_string(),
        "--flash-attn".to_string(),
        config.model.flash_attn.clone(),
        "--load-mode".to_string(),
        config.model.load_mode.clone(),
        "--seed".to_string(),
        config.model.seed.to_string(),
        "--temp".to_string(),
        config.model.temperature.to_string(),
        "--top-p".to_string(),
        config.model.top_p.to_string(),
        "--top-k".to_string(),
        config.model.top_k.to_string(),
        "--repeat-penalty".to_string(),
        config.model.repeat_penalty.to_string(),
        "--repeat-last-n".to_string(),
        config.model.repeat_last_n.to_string(),
    ];
    if config.model.threads_batch > 0 {
        args.push("--threads-batch".to_string());
        args.push(config.model.threads_batch.to_string());
    }
    Service::new("llama-server", Some(binary), args, None).with_cgroup(
        "/sys/fs/cgroup/harness/llm",
        Some(config.model.mem_budget_mb),
    )
}

/// Dedicated local embedding model for hierarchical memory (PLAN-MEMORY §5.3).
/// Started only when the model file is present in the image; the chat model
/// stays untouched on its own port and context.
pub(crate) fn embedding_service(config: &Config) -> Option<Service> {
    if !config.memory.enabled || config.memory.embedding != "local" {
        return None;
    }
    if !Path::new(&config.memory.embedding_path).is_file() {
        return None;
    }
    let binary = LLAMA_CANDIDATES
        .iter()
        .find_map(|candidate| existing(candidate));
    let port = config
        .memory
        .embedding_url
        .rsplit(':')
        .next()
        .and_then(|value| value.trim_end_matches('/').parse::<u16>().ok())
        .unwrap_or(8082);
    let args = vec![
        "-m".to_string(),
        config.memory.embedding_path.clone(),
        "-c".to_string(),
        config.memory.embedding_ctx.to_string(),
        "-t".to_string(),
        config.memory.embedding_threads.to_string(),
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        port.to_string(),
        "--embeddings".to_string(),
        "--pooling".to_string(),
        "mean".to_string(),
        "--batch-size".to_string(),
        "512".to_string(),
        "--ubatch-size".to_string(),
        "512".to_string(),
        "--parallel".to_string(),
        "1".to_string(),
    ];
    let error = if binary.is_none() {
        Some(format!("binary not found: {}", LLAMA_CANDIDATES.join(", ")))
    } else {
        None
    };
    Some(
        Service::new("embedding-server", binary, args, error).with_cgroup(
            "/sys/fs/cgroup/harness/llm",
            Some(config.memory.embedding_mem_mb),
        ),
    )
}

fn existing(path: &str) -> Option<PathBuf> {
    let candidate = PathBuf::from(path);
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

fn missing_error(path: &str) -> Option<String> {
    if Path::new(path).is_file() {
        None
    } else {
        Some(format!("binary not found: {path}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnessos_config::Config;

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(next_backoff(1), 2);
        assert_eq!(next_backoff(2), 4);
        assert_eq!(next_backoff(4), 16);
        assert_eq!(next_backoff(5), 30);
        assert_eq!(next_backoff(6), 30);
        assert_eq!(next_backoff(30), 30);
    }

    #[test]
    fn discovery_never_panics_without_binaries() {
        let supervisor = Supervisor::discover(&Config::default());
        assert_eq!(supervisor.services.len(), 14);
        assert_eq!(supervisor.services[0].name(), "llama-server");
        assert_eq!(supervisor.services[1].name(), "llmgw");
        assert_eq!(supervisor.services[2].name(), "webgw");
        assert_eq!(supervisor.services[3].name(), "servicegw");
        assert_eq!(supervisor.services[4].name(), "toold");
        assert_eq!(supervisor.services[5].name(), "harnessui-broker");
        assert_eq!(supervisor.services[6].name(), "harnessui");
        assert_eq!(supervisor.services[7].name(), "sshd");
        assert_eq!(supervisor.services[8].name(), "system-stored");
        assert_eq!(supervisor.services[9].name(), "system-logd");
        assert_eq!(supervisor.services[10].name(), "system-guardd");
        assert_eq!(supervisor.services[11].name(), "system-updated");
        assert_eq!(supervisor.services[12].name(), "system-netd");
        assert_eq!(supervisor.services[13].name(), "system-memd");
        assert_eq!(supervisor.running(), 0);
    }

    #[test]
    fn ui_service_drops_root() {
        let supervisor = Supervisor::discover(&Config::default());
        let ui = supervisor
            .services
            .iter()
            .find(|service| service.name() == "harnessui")
            .expect("harnessui service");
        assert_eq!(ui.uid, Some(60_043));
        assert_eq!(ui.gid, Some(60_043));
    }

    #[test]
    fn status_is_json_with_expected_fields() {
        let supervisor = Supervisor::discover(&Config::default());
        let status = supervisor.status();
        let services = status["services"].as_array().expect("services array");
        assert_eq!(services.len(), 14);
        assert!(services[0].get("name").is_some());
        assert!(services[0].get("state").is_some());
        assert!(services[0].get("pid").is_some());
    }

    #[test]
    fn reload_llama_replaces_first_service_only() {
        let mut supervisor = Supervisor::discover(&Config::default());
        let mut config = Config::default();
        config.model.ctx = 8192;
        config.model.temperature = 0.2;
        assert!(supervisor.reload_llama(&config));
        assert_eq!(supervisor.services.len(), 14);
        assert_eq!(supervisor.services[0].name(), "llama-server");
        assert_eq!(supervisor.services[1].name(), "llmgw");
        // Missing binaries in the test environment keep the service stopped,
        // but the rebuilt argument vector is still visible as a stopped entry.
        assert!(matches!(
            supervisor.services[0].state_str(),
            "missing" | "stopped"
        ));
    }

    #[test]
    fn external_llama_service_skips_spawn_and_switches_back() {
        let mut config = Config::default();
        config.model.external = true;
        config.model.local_url = "http://10.0.2.2:8081".to_string();
        let mut supervisor = Supervisor::discover(&config);
        assert_eq!(supervisor.services[0].state_str(), "external");
        assert_eq!(supervisor.running(), 0);
        supervisor.start_all();
        assert_eq!(supervisor.services[0].state_str(), "external");

        let mut managed = config.clone();
        managed.model.external = false;
        managed.model.path = "/definitely/missing.gguf".to_string();
        assert!(supervisor.reload_llama(&managed));
        assert_ne!(supervisor.services[0].state_str(), "external");
        assert_eq!(supervisor.services.len(), 14);
    }

    #[test]
    fn service_state_strings_are_stable() {
        assert_eq!(ServiceState::Missing.as_str(), "missing");
        assert_eq!(ServiceState::Running.as_str(), "running");
        assert_eq!(ServiceState::Backoff.as_str(), "backoff");
        assert_eq!(ServiceState::Stopped.as_str(), "stopped");
        assert_eq!(ServiceState::External.as_str(), "external");
    }
    #[test]
    fn embedding_service_appears_only_when_model_file_exists() {
        let mut config = Config::default();
        assert!(
            embedding_service(&config).is_none(),
            "missing file -> no service"
        );
        let path = std::env::temp_dir().join("harnessos-embedding-test.gguf");
        std::fs::write(&path, b"GGUF").expect("write");
        config.memory.embedding_path = path.to_string_lossy().to_string();
        let service = embedding_service(&config).expect("service");
        assert_eq!(service.name(), "embedding-server");
        assert!(service.args.iter().any(|arg| arg == "--embeddings"));
        assert!(service
            .args
            .windows(2)
            .any(|pair| pair[0] == "--port" && pair[1] == "8082"));
        let _ = std::fs::remove_file(&path);
    }
}
