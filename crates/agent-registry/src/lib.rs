//! HarnessOS AgentRegistry.
//!
//! The registry is the authoritative user-space table of ACBs in P1. It owns
//! identity/indexes and persists every mutation as an append-only JSONL event;
//! the actual process/cgroup supervision lives in `harnessd`.
//!
//! Indexes:
//!   - `agent_id -> record`
//!   - `cgroup_id -> agent_id`
//!   - `pid -> agent_id`
//!
//! A record is never removed: terminal agents stay as tombstones for audit.

use harnessos_agent_core::{
    assistant_manifest, worker_coder_manifest, AgentControlBlock, AgentId, AgentManifest,
    AgentState, ContextId, Generation,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const REGISTRY_FILE: &str = "agents.jsonl";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRecord {
    pub acb: AgentControlBlock,
    pub endpoint: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub last_error: Option<String>,
}

impl AgentRecord {
    pub fn new(acb: AgentControlBlock) -> Self {
        let now = now_ms();
        Self {
            acb,
            endpoint: None,
            created_ms: now,
            updated_ms: now,
            last_error: None,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "acb": self.acb.to_json(),
            "endpoint": self.endpoint,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
            "last_error": self.last_error
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "agent record must be an object".to_string())?;
        let acb = AgentControlBlock::from_json(
            object
                .get("acb")
                .ok_or_else(|| "agent record missing acb".to_string())?,
        )
        .map_err(|err| err.to_string())?;
        let endpoint = object
            .get("endpoint")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let created_ms = object
            .get("created_ms")
            .and_then(Value::as_u64)
            .unwrap_or_else(now_ms);
        let updated_ms = object
            .get("updated_ms")
            .and_then(Value::as_u64)
            .unwrap_or(created_ms);
        let last_error = object
            .get("last_error")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        Ok(Self {
            acb,
            endpoint,
            created_ms,
            updated_ms,
            last_error,
        })
    }
}

#[derive(Debug)]
pub struct AgentRegistry {
    path: Option<PathBuf>,
    agents: BTreeMap<AgentId, AgentRecord>,
    by_cgroup: HashMap<u64, AgentId>,
    by_pid: HashMap<u32, AgentId>,
    skipped_lines: usize,
}

impl Default for AgentRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentRegistry {
    /// In-memory registry (unit tests, ephemeral tooling).
    pub fn new() -> Self {
        Self {
            path: None,
            agents: BTreeMap::new(),
            by_cgroup: HashMap::new(),
            by_pid: HashMap::new(),
            skipped_lines: 0,
        }
    }

    /// Open a registry directory. The directory is created; a missing file is
    /// an empty registry.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, String> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
        let path = dir.join(REGISTRY_FILE);
        let mut registry = Self {
            path: Some(path.clone()),
            agents: BTreeMap::new(),
            by_cgroup: HashMap::new(),
            by_pid: HashMap::new(),
            skipped_lines: 0,
        };
        if path.exists() {
            let file =
                fs::File::open(&path).map_err(|err| format!("open {}: {err}", path.display()))?;
            for (line_no, line) in BufReader::new(file).lines().enumerate() {
                let line = match line {
                    Ok(line) => line,
                    // A read error mid-file means the tail is unreadable; keep
                    // what we already parsed instead of losing the registry.
                    Err(_) => {
                        registry.skipped_lines += 1;
                        break;
                    }
                };
                if line.trim().is_empty() {
                    continue;
                }
                let parsed = serde_json::from_str::<Value>(&line)
                    .map_err(|err| err.to_string())
                    .and_then(|value| {
                        AgentRecord::from_json(&value)
                            .map_err(|err| format!("line {}: {err}", line_no + 1))
                    });
                match parsed {
                    Ok(record) => registry.apply_record(record),
                    // Power loss can leave a torn last line: skip it, keep the
                    // intact records and rewrite the file atomically below.
                    Err(_) => registry.skipped_lines += 1,
                }
            }
            if registry.skipped_lines > 0 {
                registry.compact()?;
            }
        }
        Ok(registry)
    }

    /// Number of unreadable lines dropped while loading (crash recovery).
    pub fn skipped_lines(&self) -> usize {
        self.skipped_lines
    }

    /// Rewrite the journal from the in-memory records through a temp file so a
    /// crash cannot leave a half-written registry behind again.
    fn compact(&self) -> Result<(), String> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        let temp = path.with_extension("jsonl.tmp");
        let mut body = String::new();
        for record in self.agents.values() {
            let line = serde_json::to_string(&record.to_json())
                .map_err(|err| format!("serialize agent record: {err}"))?;
            body.push_str(&line);
            body.push('\n');
        }
        {
            let mut file = fs::File::create(&temp)
                .map_err(|err| format!("create {}: {err}", temp.display()))?;
            file.write_all(body.as_bytes())
                .and_then(|_| file.sync_all())
                .map_err(|err| format!("write {}: {err}", temp.display()))?;
        }
        fs::rename(&temp, path).map_err(|err| format!("rename {}: {err}", temp.display()))
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn len(&self) -> usize {
        self.agents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    pub fn get(&self, id: &AgentId) -> Option<&AgentRecord> {
        self.agents.get(id)
    }

    pub fn by_cgroup(&self, cgroup_id: u64) -> Option<&AgentRecord> {
        self.by_cgroup
            .get(&cgroup_id)
            .and_then(|id| self.agents.get(id))
    }

    pub fn by_pid(&self, pid: u32) -> Option<&AgentRecord> {
        self.by_pid.get(&pid).and_then(|id| self.agents.get(id))
    }

    pub fn list(&self) -> Vec<&AgentRecord> {
        self.agents.values().collect()
    }

    pub fn to_json(&self) -> Value {
        Value::Array(self.agents.values().map(AgentRecord::to_json).collect())
    }

    /// Insert a new agent. Duplicate IDs are rejected; use `upsert` after a
    /// restart if the caller intentionally replaces an ACB generation.
    pub fn insert(&mut self, acb: AgentControlBlock) -> Result<(), String> {
        acb.validate().map_err(|err| err.to_string())?;
        if self.agents.contains_key(&acb.id) {
            return Err(format!("agent {} already registered", acb.id));
        }
        let record = AgentRecord::new(acb);
        self.apply_record(record.clone());
        self.persist(&record)
    }

    /// Replace an existing record (e.g. generation/state update).
    pub fn upsert(&mut self, record: AgentRecord) -> Result<(), String> {
        record.acb.validate().map_err(|err| err.to_string())?;
        self.apply_record(record.clone());
        self.persist(&record)
    }

    pub fn transition(&mut self, id: &AgentId, next: AgentState) -> Result<AgentRecord, String> {
        let mut record = self
            .agents
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown agent {id}"))?;
        record.acb.transition(next).map_err(|err| err.to_string())?;
        record.updated_ms = now_ms();
        self.apply_record(record.clone());
        self.persist(&record)?;
        Ok(record)
    }

    pub fn attach_cgroup(&mut self, id: &AgentId, cgroup_id: u64) -> Result<(), String> {
        let mut record = self
            .agents
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown agent {id}"))?;
        record
            .acb
            .attach_cgroup(cgroup_id)
            .map_err(|err| err.to_string())?;
        record.updated_ms = now_ms();
        self.apply_record(record.clone());
        self.persist(&record)
    }

    pub fn attach_pid(&mut self, id: &AgentId, pid: u32) -> Result<(), String> {
        let mut record = self
            .agents
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown agent {id}"))?;
        record.acb.attach_pid(pid).map_err(|err| err.to_string())?;
        record.updated_ms = now_ms();
        self.apply_record(record.clone());
        self.persist(&record)
    }

    pub fn set_error(&mut self, id: &AgentId, message: impl Into<String>) -> Result<(), String> {
        let mut record = self
            .agents
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown agent {id}"))?;
        record.last_error = Some(message.into());
        record.updated_ms = now_ms();
        self.apply_record(record.clone());
        self.persist(&record)
    }

    /// After a reboot, every ACB that claimed to be active is stale. Mark it
    /// failed; a supervisor may then restart it at a new generation.
    pub fn mark_stale_failed(&mut self) -> Result<usize, String> {
        let stale: Vec<AgentId> = self
            .agents
            .values()
            .filter(|record| {
                matches!(
                    record.acb.state,
                    AgentState::Ready
                        | AgentState::Running
                        | AgentState::Waiting
                        | AgentState::Suspended
                )
            })
            .map(|record| record.acb.id.clone())
            .collect();
        for id in &stale {
            let mut record = self.agents.get(id).cloned().expect("stale id exists");
            record.acb.pid = None;
            record.acb.state = AgentState::Failed;
            record.last_error = Some("stale after reboot".to_string());
            record.updated_ms = now_ms();
            self.apply_record(record.clone());
            self.persist(&record)?;
        }
        Ok(stale.len())
    }

    fn apply_record(&mut self, record: AgentRecord) {
        let id = record.acb.id.clone();
        if let Some(old) = self.agents.insert(id.clone(), record.clone()) {
            if let Some(cgroup_id) = old.acb.cgroup_id {
                if self.by_cgroup.get(&cgroup_id) == Some(&id) {
                    self.by_cgroup.remove(&cgroup_id);
                }
            }
            if let Some(pid) = old.acb.pid {
                if self.by_pid.get(&pid) == Some(&id) {
                    self.by_pid.remove(&pid);
                }
            }
        }
        if let Some(cgroup_id) = record.acb.cgroup_id {
            self.by_cgroup.insert(cgroup_id, id.clone());
        }
        if let Some(pid) = record.acb.pid {
            self.by_pid.insert(pid, id);
        }
    }

    fn persist(&self, record: &AgentRecord) -> Result<(), String> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        let line = serde_json::to_string(&record.to_json())
            .map_err(|err| format!("serialize agent record: {err}"))?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|err| format!("open {}: {err}", path.display()))?;
        file.write_all(line.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            // sync_data keeps a reboot from leaving a torn JSON line behind.
            .and_then(|_| file.sync_data())
            .map_err(|err| format!("append {}: {err}", path.display()))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Build the single built-in P1 assistant ACB. Runtime registration lives in
/// harnessd; this constructor keeps the contract in one place for tests.
pub fn assistant_acb() -> Result<AgentControlBlock, String> {
    let worker = worker_coder_manifest().map_err(|err| err.to_string())?;
    let manifest = assistant_manifest(&worker).map_err(|err| err.to_string())?;
    let mut acb = manifest
        .to_acb(
            AgentId::parse("a-assistant").map_err(|err| err.to_string())?,
            ContextId::parse("ctx-assistant").map_err(|err| err.to_string())?,
            harnessos_agent_core::TraceId::parse("t-assistant").map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    acb.restart = manifest.spec.restart;
    Ok(acb)
}

/// Reset a persisted assistant to a fresh generation before spawning it.
/// The caller supplies the admitted manifest (production images may carry a
/// release-signed built-in manifest instead of the compile-time dev one).
pub fn prepare_assistant_record(
    registry: &mut AgentRegistry,
    manifest: &AgentManifest,
) -> Result<AgentRecord, String> {
    let mut acb = manifest
        .to_acb(
            AgentId::parse("a-assistant").map_err(|err| err.to_string())?,
            ContextId::parse("ctx-assistant").map_err(|err| err.to_string())?,
            harnessos_agent_core::TraceId::parse("t-assistant").map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    acb.restart = manifest.spec.restart;
    if let Some(old) = registry.get(&acb.id) {
        acb.generation = Generation::new(old.acb.generation.get().saturating_add(1));
    }
    let mut record = AgentRecord::new(acb);
    record.endpoint = Some("/run/harness/agent.sock".to_string());
    registry.upsert(record.clone())?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnessos_agent_core::AgentKind;

    fn registry() -> AgentRegistry {
        AgentRegistry::new()
    }

    fn acb() -> AgentControlBlock {
        assistant_acb().unwrap()
    }

    #[test]
    fn insert_and_index() {
        let mut registry = registry();
        let mut acb = acb();
        acb.attach_cgroup(7).unwrap();
        registry.insert(acb.clone()).unwrap();
        let record = registry.get(&acb.id).unwrap();
        assert_eq!(record.acb.id, acb.id);
        assert_eq!(registry.by_cgroup(7).unwrap().acb.id, acb.id);
        assert_eq!(registry.list().len(), 1);
    }

    #[test]
    fn duplicate_rejected() {
        let mut registry = registry();
        let acb = acb();
        registry.insert(acb.clone()).unwrap();
        assert!(registry.insert(acb).is_err());
    }

    #[test]
    fn transition_and_pid_index() {
        let mut registry = registry();
        let id = acb().id.clone();
        registry.insert(acb()).unwrap();
        registry.attach_cgroup(&id, 9).unwrap();
        registry.transition(&id, AgentState::Admitted).unwrap();
        registry.transition(&id, AgentState::Ready).unwrap();
        registry.attach_pid(&id, 111).unwrap();
        registry.transition(&id, AgentState::Running).unwrap();
        assert_eq!(registry.by_pid(111).unwrap().acb.id, id);
        registry.transition(&id, AgentState::Terminated).unwrap();
        assert!(registry.by_pid(111).is_none());
    }

    #[test]
    fn persistence_roundtrip() {
        let dir = std::env::temp_dir().join(format!("harnessos-registry-{}", now_ms()));
        let mut registry = AgentRegistry::open(&dir).unwrap();
        let acb = acb();
        registry.insert(acb.clone()).unwrap();
        drop(registry);
        let loaded = AgentRegistry::open(&dir).unwrap();
        assert!(loaded.get(&acb.id).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn torn_tail_is_skipped_and_repaired() {
        let dir = std::env::temp_dir().join(format!("harnessos-torn-{}", now_ms()));
        let mut registry = AgentRegistry::open(&dir).unwrap();
        let acb = acb();
        registry.insert(acb.clone()).unwrap();
        drop(registry);

        // Simulate power loss in the middle of an append.
        let path = dir.join(REGISTRY_FILE);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"acb\":{\"id\":\"a-worker-tor");
        std::fs::write(&path, text).unwrap();

        let loaded = AgentRegistry::open(&dir).unwrap();
        assert_eq!(loaded.skipped_lines(), 1);
        assert!(
            loaded.get(&acb.id).is_some(),
            "intact records must survive a torn tail"
        );
        // The file is rewritten from the recovered records, so a second load
        // has nothing left to skip.
        drop(loaded);
        let clean = AgentRegistry::open(&dir).unwrap();
        assert_eq!(clean.skipped_lines(), 0);
        assert!(clean.get(&acb.id).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stale_agents_are_failed_after_boot() {
        let mut registry = registry();
        let id = acb().id.clone();
        registry.insert(acb()).unwrap();
        registry.attach_cgroup(&id, 10).unwrap();
        registry.transition(&id, AgentState::Admitted).unwrap();
        registry.transition(&id, AgentState::Ready).unwrap();
        registry.attach_pid(&id, 22).unwrap();
        registry.transition(&id, AgentState::Running).unwrap();
        assert_eq!(registry.mark_stale_failed().unwrap(), 1);
        assert_eq!(registry.get(&id).unwrap().acb.state, AgentState::Failed);
        assert!(registry.by_pid(22).is_none());
    }

    #[test]
    fn assistant_contract_is_app_scoped() {
        let acb = assistant_acb().unwrap();
        assert_eq!(acb.kind, AgentKind::App);
        assert!(acb.caps.as_slice().iter().all(|cap| match cap {
            harnessos_agent_core::Capability::Path { path, .. } => path == "/work",
            _ => true,
        }));
    }
}
