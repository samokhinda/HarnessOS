//! App service runtime (Stage 1 M2).
//!
//! Launches `spec.services` of installed apps under a per-app uid, a per-service
//! cgroup, health-check and restart policy. Services bind loopback only; ingress
//! is handled separately by `servicegw` (Stage 4 UI keeps the stable URL).
//!
//! The manager is deliberately synchronous: `start`/`stop` mutate state and
//! spawn/kill, `tick` reaps and restarts. No service ever runs as root.

use harnessos_agent_core::manifest::ServiceSpec;
use harnessos_agent_core::state::RestartPolicy;
use harnessos_agent_core::AgentId;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const APP_UID_BASE: u32 = 60_100;
const APP_UID_COUNT: u32 = 900; // 60100..60999
const APP_GID: u32 = 60_042;
const HEALTH_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServicePhase {
    Pending,
    Starting,
    Healthy,
    Unhealthy,
    Backoff,
    Failed,
    Stopped,
}

impl ServicePhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Starting => "starting",
            Self::Healthy => "healthy",
            Self::Unhealthy => "unhealthy",
            Self::Backoff => "backoff",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

struct AppService {
    agent: AgentId,
    spec: ServiceSpec,
    desired: bool,
    phase: ServicePhase,
    child: Option<Child>,
    restarts: u32,
    last_exit: Option<String>,
    last_health: Option<bool>,
    retry_at: Option<Instant>,
    unhealthy_strikes: u32,
}

pub struct AppServiceManager {
    state_dir: PathBuf,
    services: HashMap<(String, String), AppService>,
    ports: HashMap<u16, (String, String)>,
}

impl AppServiceManager {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            services: HashMap::new(),
            ports: HashMap::new(),
        }
    }

    pub fn reconcile(
        &mut self,
        agent: &AgentId,
        specs: &[ServiceSpec],
        desired: bool,
    ) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for spec in specs {
            if !seen.insert(spec.name.clone()) {
                continue;
            }
            let key = (agent.as_str().to_string(), spec.name.clone());
            match self.services.get_mut(&key) {
                Some(service) => {
                    service.spec = spec.clone();
                    service.desired = desired;
                }
                None => {
                    let service = AppService {
                        agent: agent.clone(),
                        spec: spec.clone(),
                        desired,
                        phase: ServicePhase::Pending,
                        child: None,
                        restarts: 0,
                        last_exit: None,
                        last_health: None,
                        retry_at: None,
                        unhealthy_strikes: 0,
                    };
                    self.services.insert(key, service);
                }
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn start(&mut self, agent: &AgentId) {
        for service in self.services.values_mut() {
            if service.agent == *agent {
                service.desired = true;
            }
        }
    }

    #[allow(dead_code)]
    pub fn stop(&mut self, agent: &AgentId) {
        let keys: Vec<(String, String)> = self
            .services
            .iter()
            .filter(|(_, service)| service.agent == *agent)
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(mut service) = self.services.remove(&key) {
                service.desired = false;
                self.kill(&mut service);
                service.phase = ServicePhase::Stopped;
                self.services.insert(key, service);
            }
        }
    }

    fn service_key(agent: &AgentId, name: &str) -> (String, String) {
        (agent.as_str().to_string(), name.to_string())
    }

    fn snapshot(&self, key: &(String, String)) -> Option<Value> {
        self.services
            .get(key)
            .map(|service| service_snapshot(&key.0, &key.1, service))
    }

    /// Start one declared service and try to spawn it immediately. The manager
    /// still owns the retry/health state machine; callers only request intent.
    pub fn start_service(&mut self, agent: &AgentId, name: &str) -> Result<Value, String> {
        let key = Self::service_key(agent, name);
        let Some(service) = self.services.get_mut(&key) else {
            return Err(format!("unknown service '{name}' for agent {agent}"));
        };
        service.desired = true;
        if matches!(
            service.phase,
            ServicePhase::Stopped | ServicePhase::Failed | ServicePhase::Backoff
        ) {
            service.phase = ServicePhase::Pending;
            service.restarts = 0;
            service.retry_at = None;
            service.last_exit = None;
            service.unhealthy_strikes = 0;
        }
        self.tick_one(&key);
        self.snapshot(&key)
            .ok_or_else(|| format!("unknown service '{name}' for agent {agent}"))
    }

    /// Stop one service and release its ports immediately.
    pub fn stop_service(&mut self, agent: &AgentId, name: &str) -> Result<Value, String> {
        let key = Self::service_key(agent, name);
        let Some(mut service) = self.services.remove(&key) else {
            return Err(format!("unknown service '{name}' for agent {agent}"));
        };
        service.desired = false;
        self.kill(&mut service);
        service.phase = ServicePhase::Stopped;
        service.retry_at = None;
        let snapshot = service_snapshot(&key.0, &key.1, &service);
        self.services.insert(key, service);
        Ok(snapshot)
    }

    /// Restart one service (stop releases child/ports, then start re-claims).
    pub fn restart_service(&mut self, agent: &AgentId, name: &str) -> Result<Value, String> {
        self.stop_service(agent, name)?;
        self.start_service(agent, name)
    }

    pub fn remove(&mut self, agent: &AgentId) {
        let keys: Vec<(String, String)> = self
            .services
            .iter()
            .filter(|(_, service)| service.agent == *agent)
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(mut service) = self.services.remove(&key) {
                self.kill(&mut service);
                for port in service.spec.ports.iter().chain(service.spec.expose.iter()) {
                    self.ports.remove(port);
                }
                let _ = fs::remove_dir_all(self.log_path(&key));
            }
        }
    }

    pub fn tick(&mut self) {
        let keys: Vec<(String, String)> = self.services.keys().cloned().collect();
        for key in keys {
            self.tick_one(&key);
        }
    }

    fn tick_one(&mut self, key: &(String, String)) {
        let Some(mut service) = self.services.remove(key) else {
            return;
        };
        if !service.desired {
            self.services.insert(key.clone(), service);
            return;
        }
        if let Some(mut child) = service.child.take() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    service.last_exit = Some(format!("{status}"));
                    service.child = None;
                    service.phase = ServicePhase::Backoff;
                    self.schedule_restart(&mut service);
                }
                Ok(None) => {
                    service.child = Some(child);
                }
                Err(err) => {
                    service.last_exit = Some(format!("wait error: {err}"));
                    service.child = None;
                    self.schedule_restart(&mut service);
                }
            }
        }
        if service.child.is_some() {
            self.check_health(&mut service);
            self.services.insert(key.clone(), service);
            return;
        }
        if service.phase == ServicePhase::Healthy || service.phase == ServicePhase::Starting {
            self.services.insert(key.clone(), service);
            return;
        }
        if let Some(retry_at) = service.retry_at {
            if retry_at > Instant::now() {
                self.services.insert(key.clone(), service);
                return;
            }
        }
        if service.restarts > 0 && !allows_restart(&service.spec.restart, service.restarts) {
            service.phase = ServicePhase::Failed;
            self.services.insert(key.clone(), service);
            return;
        }
        if self.claim_ports(&service.spec).is_err() {
            service.phase = ServicePhase::Failed;
            self.services.insert(key.clone(), service);
            return;
        }
        match self.spawn(&mut service) {
            Ok(true) => {
                service.phase = ServicePhase::Starting;
                service.retry_at = None;
            }
            Ok(false) => {
                service.phase = ServicePhase::Failed;
            }
            Err(err) => {
                service.last_exit = Some(err);
                service.phase = ServicePhase::Backoff;
                self.schedule_restart(&mut service);
            }
        }
        self.services.insert(key.clone(), service);
    }

    fn check_health(&mut self, service: &mut AppService) {
        let Some(health) = service.spec.health.clone() else {
            service.phase = ServicePhase::Healthy;
            service.last_health = None;
            service.unhealthy_strikes = 0;
            return;
        };
        let ok = http_health(&health.url);
        service.last_health = Some(ok);
        if ok {
            service.phase = ServicePhase::Healthy;
            service.unhealthy_strikes = 0;
        } else {
            service.unhealthy_strikes += 1;
            service.phase = ServicePhase::Unhealthy;
            if service.unhealthy_strikes >= 3 {
                if let Some(mut child) = service.child.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                service.last_exit = Some("unhealthy (health check failed 3 times)".to_string());
                service.unhealthy_strikes = 0;
                self.schedule_restart(service);
            }
        }
    }

    fn schedule_restart(&mut self, service: &mut AppService) {
        if !service.desired {
            service.phase = ServicePhase::Stopped;
            return;
        }
        let delay = restart_delay(&service.spec.restart, service.restarts);
        service.restarts += 1;
        service.retry_at = Some(Instant::now() + delay);
        service.phase = ServicePhase::Backoff;
    }

    fn spawn(&mut self, service: &mut AppService) -> Result<bool, String> {
        let log_path = self.log_path(&(
            service.agent.as_str().to_string(),
            service.spec.name.clone(),
        ));
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("mkdir {}: {err}", parent.display()))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|err| format!("open {}: {err}", log_path.display()))?;
        let clone = file.try_clone().map_err(|err| err.to_string())?;
        let mut command = Command::new(&service.spec.command[0]);
        command
            .args(&service.spec.command[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::from(clone))
            .stderr(Stdio::from(file));
        if let Some(cwd) = &service.spec.cwd {
            command.current_dir(cwd);
        } else {
            command.current_dir("/work");
        }
        for (key, value) in &service.spec.env {
            command.env(key, value);
        }
        let uid = app_uid(&service.agent);
        unsafe {
            command.pre_exec(move || {
                if libc::setgroups(0, std::ptr::null()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::setgid(APP_GID) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::setuid(uid) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().map_err(|err| format!("spawn: {err}"))?;
        let pid = child.id();
        let cgroup = PathBuf::from("/sys/fs/cgroup/harness/apps")
            .join(service.agent.as_str())
            .join(&service.spec.name);
        let _ = fs::create_dir_all(&cgroup);
        let _ = fs::write(cgroup.join("cgroup.procs"), pid.to_string());
        service.child = Some(child);
        Ok(true)
    }

    fn kill(&mut self, service: &mut AppService) {
        if let Some(mut child) = service.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        for port in service.spec.ports.iter().chain(service.spec.expose.iter()) {
            self.ports.remove(port);
        }
    }

    fn claim_ports(&mut self, spec: &ServiceSpec) -> Result<(), String> {
        for port in &spec.ports {
            if let Some((agent, service)) = self.ports.get(port) {
                return Err(format!("port {port} already used by {agent}/{service}"));
            }
        }
        for port in &spec.ports {
            self.ports
                .insert(*port, ("".to_string(), spec.name.clone()));
        }
        Ok(())
    }

    fn log_path(&self, key: &(String, String)) -> PathBuf {
        self.state_dir
            .join("services")
            .join(&key.0)
            .join(format!("{}.log", key.1))
    }

    pub fn status(&self) -> Value {
        let services: Vec<Value> = self
            .services
            .iter()
            .map(|((agent, name), service)| {
                json!({
                    "agent": agent,
                    "name": name,
                    "phase": service.phase.as_str(),
                    "pid": service.child.as_ref().map(|child| child.id()),
                    "restarts": service.restarts,
                    "last_exit": service.last_exit,
                    "last_health": service.last_health,
                    "desired": service.desired,
                })
            })
            .collect();
        json!({ "services": services })
    }
}

fn service_snapshot(agent: &str, name: &str, service: &AppService) -> Value {
    let first_port = service.spec.ports.first().copied();
    json!({
        "agent": agent,
        "name": name,
        "phase": service.phase.as_str(),
        "pid": service.child.as_ref().map(|child| child.id()),
        "restarts": service.restarts,
        "last_exit": service.last_exit,
        "last_health": service.last_health,
        "desired": service.desired,
        "ports": service.spec.ports,
        "expose": service.spec.expose,
        "url": first_port.map(|port| format!("http://127.0.0.1:{port}")),
        "health_url": service.spec.health.as_ref().map(|health| health.url.clone()),
        "log_agent": agent,
        "log_name": name,
    })
}

pub fn app_uid(agent: &AgentId) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for byte in agent.as_str().bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x01000193);
    }
    APP_UID_BASE + (hash % APP_UID_COUNT)
}

fn allows_restart(policy: &RestartPolicy, restarts: u32) -> bool {
    match policy {
        RestartPolicy::Never => false,
        RestartPolicy::Once => restarts <= 1,
        RestartPolicy::NTimes { max_restarts } => restarts <= *max_restarts,
        RestartPolicy::Exponential { max_restarts, .. } => restarts <= *max_restarts,
    }
}

fn restart_delay(policy: &RestartPolicy, restarts: u32) -> Duration {
    match policy {
        RestartPolicy::Exponential { base_ms, .. } => {
            let base = (*base_ms).max(1);
            let shift = restarts.min(10);
            Duration::from_millis(base.saturating_mul(1u64 << shift))
        }
        _ => Duration::from_millis(500),
    }
}

fn http_health(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let port = authority
        .split_once(':')
        .and_then(|(_, port)| port.parse::<u16>().ok())
        .unwrap_or(80);
    let path = if path.is_empty() { "/" } else { path };
    let mut stream = match TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        HEALTH_TIMEOUT,
    ) {
        Ok(stream) => stream,
        Err(_) => return false,
    };
    let request =
        format!("GET /{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return false;
    }
    line.starts_with("HTTP/1.1 2") || line.starts_with("HTTP/1.0 2")
}

#[allow(dead_code)]
fn _now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_uid_is_stable_and_in_range() {
        let a = AgentId::parse("a-notes-board").unwrap();
        let uid = app_uid(&a);
        assert!((APP_UID_BASE..APP_UID_BASE + APP_UID_COUNT).contains(&uid));
        assert_eq!(uid, app_uid(&a));
        assert_ne!(uid, app_uid(&AgentId::parse("a-other-app").unwrap()));
    }

    #[test]
    fn lifecycle_requires_a_known_service() {
        let mut manager = AppServiceManager::new(std::env::temp_dir().join("svc-lifecycle-test"));
        let agent = AgentId::parse("a-demo-app").unwrap();
        assert!(manager
            .start_service(&agent, "web")
            .unwrap_err()
            .contains("unknown service"));
        assert!(manager
            .stop_service(&agent, "web")
            .unwrap_err()
            .contains("unknown service"));
        assert!(manager
            .restart_service(&agent, "web")
            .unwrap_err()
            .contains("unknown service"));
    }

    #[test]
    fn port_conflicts_are_rejected() {
        let mut manager = AppServiceManager::new(std::env::temp_dir().join("svc-test"));
        let spec = ServiceSpec {
            name: "db".to_string(),
            command: vec!["/bin/true".to_string()],
            cwd: None,
            ports: vec![5432],
            expose: vec![],
            data: None,
            env: Default::default(),
            health: None,
            restart: RestartPolicy::Never,
        };
        manager.claim_ports(&spec).unwrap();
        assert!(manager.claim_ports(&spec).is_err());
    }
}
