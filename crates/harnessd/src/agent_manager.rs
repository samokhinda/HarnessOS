//! Unified agent lifecycle: every agent is an ACB + manifest + process.
//!
//! The registry is authoritative for identity/state; this module owns the
//! process/cgroup/socket side. Assistant, worker and future agents use the
//! same `AgentProcess` map and the same lifecycle methods.

use crate::services::{AGENTD_BIN, AGENT_RUNTIME_BIN};
use harnessos_agent_core::{
    app_manager_manifest, assistant_manifest, worker_coder_manifest, AgentControlBlock, AgentId,
    AgentManifest, AgentState, Capability, CapabilitySet, Digest, Exposure, Lifecycle, ModelMode,
    Origin, RestartPolicy, TrustTier,
};
use harnessos_agent_registry::{prepare_assistant_record, AgentRecord, AgentRegistry};
use harnessos_audit::AuditLog;
use harnessos_cap_token::{mint, now_ms, CapabilityToken};
use harnessos_observability::{trace_id_for_agent, SpanWriter};
use harnessos_packages::{verify_package, PackageKind, TrustStore, VerifiedPackage, VersionReq};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CGROUP_ROOT: &str = "/sys/fs/cgroup/harness/agents";
/// The built-in user-facing agent id.
///
/// Compat layer (U1): this is only the *default* id, not a special agent type.
/// Installed `exposure=user` manifests replace it through `use_agent`.
const DEFAULT_AGENT: &str = "a-assistant";
/// Compat layer (U1): legacy alias that `harnessctl ask/chat`, the UI broker
/// and the QEMU agent gates connect to. It is a symlink to
/// `/run/harness/agents/a-assistant.sock`, maintained only for the built-in
/// assistant; removing it needs those clients migrated first.
const COMPAT_SOCKET: &str = "/run/harness/agent.sock";
const CAP_KEY_PATH: &str = "/run/harness/cap.key";
const AGENT_UID: u32 = 60_042;
const AGENT_GID: u32 = 60_042;
const MAX_RESTART_BACKOFF: Duration = Duration::from_secs(30);
/// OS-local T3 provisioning key. Created on first boot; never leaves the OS.
const LOCAL_KEY_PATH: &str = "/var/lib/harness/trust/agent-local.key";
const LOCAL_PUB_PATH: &str = "/var/lib/harness/trust/agent-local.pub";
const SPAWN_GRANTS_FILE: &str = "spawn-grants.json";
const SPAWN_GRANT_TTL_MS: u64 = 24 * 60 * 60 * 1000;
const MAX_SPAWN_GRANT_TTL_MS: u64 = 72 * 60 * 60 * 1000;
const MAX_LOCAL_AGENTS: usize = 32;
const MAX_INSTALLED_AGENTS: usize = 32;

/// Is `id` the built-in assistant? The only agent that keeps the legacy
/// compat socket, the `assistant` role label and the pre-P1.5 state migration.
fn is_builtin_assistant(id: &AgentId) -> bool {
    id.as_str() == DEFAULT_AGENT
}

/// Production images can carry built-in manifests re-signed with the release
/// agent key. Prefer them over the compile-time development signatures; when
/// absent (development images) callers fall back to the built-in constructors.
fn builtin_manifest_from_image(name: &str) -> Result<Option<AgentManifest>, String> {
    let dir = std::env::var("HARNESSOS_BUILTIN_MANIFEST_DIR")
        .unwrap_or_else(|_| "/usr/share/harness/manifests".to_string());
    let path = Path::new(&dir).join(format!("{name}.json"));
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|err| format!("parse {}: {err}", path.display()))?;
    let manifest = AgentManifest::from_json(&value)
        .map_err(|err| format!("manifest {}: {err}", path.display()))?;
    if manifest.metadata.name != name {
        return Err(format!(
            "built-in manifest {} names '{}', expected '{name}'",
            path.display(),
            manifest.metadata.name
        ));
    }
    Ok(Some(manifest))
}

fn agent_socket_path(id: &AgentId) -> PathBuf {
    PathBuf::from(format!("/run/harness/agents/{id}.sock"))
}

fn agent_state_dir_path(id: &AgentId) -> PathBuf {
    PathBuf::from(format!("/var/lib/harness/agents/{id}"))
}

struct AgentProcess {
    child: Child,
    cgroup: PathBuf,
    socket: PathBuf,
    state_dir: PathBuf,
    manifest: AgentManifest,
    role_label: String,
    intentional_stop: bool,
}

/// Restart bookkeeping for one agent.
///
/// Kept outside `AgentProcess` so it survives the crash reaping (the process
/// is removed from the map before the restart timer fires) and so every agent
/// computes its own backoff instead of sharing one global counter (U1).
#[derive(Debug, Default)]
struct RestartState {
    attempts: u32,
    next_restart: Option<Instant>,
}

pub enum UiActionTarget {
    Tool {
        socket: PathBuf,
        action: String,
        tool: String,
        requires_approval: bool,
    },
    Source {
        socket: PathBuf,
        action: String,
        name: String,
        source: Value,
        requires_approval: bool,
    },
}

pub struct AgentManager {
    registry: AgentRegistry,
    processes: BTreeMap<AgentId, AgentProcess>,
    default_agent: AgentId,
    cgroup_root: PathBuf,
    binary: Option<PathBuf>,
    audit: Option<AuditLog>,
    log_dir: PathBuf,
    state_dir: PathBuf,
    catalog_dir: PathBuf,
    cap_key: Vec<u8>,
    obs: Option<SpanWriter>,
    /// Model profile each agent was launched with, and why it was chosen.
    model_resolutions: BTreeMap<AgentId, Value>,
    /// Per-agent restart counters and pending backoff timers.
    restarts: BTreeMap<AgentId, RestartState>,
    /// Manager-level stop switch: no restarts are scheduled while set.
    intentional_stop: bool,
    /// Local T3 signing key (Ed25519 seed) for operator-created agents.
    local_signer: Option<LocalSigner>,
    /// Spawn grants issued when an agent-defined child asked for `spawn: true`.
    spawn_grants: Vec<SpawnGrant>,
}

struct LocalSigner {
    seed: [u8; 32],
    public_hex: String,
}

impl LocalSigner {
    fn sign(&self, bytes: &[u8]) -> String {
        let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(self.seed));
        let signature = key.sk.sign(bytes, None);
        hex_lower(signature.as_ref())
    }
}

#[derive(Debug, Clone)]
struct SpawnGrant {
    parent: AgentId,
    digest: Digest,
    name: String,
    granted_ms: u64,
    expires_ms: u64,
    approval: String,
}

impl SpawnGrant {
    fn to_json(&self) -> Value {
        json!({
            "parent": self.parent.as_str(),
            "digest": self.digest.as_str(),
            "name": self.name,
            "granted_ms": self.granted_ms,
            "expires_ms": self.expires_ms,
            "approval": self.approval,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            parent: AgentId::parse(value.get("parent")?.as_str()?).ok()?,
            digest: Digest::parse(value.get("digest")?.as_str()?).ok()?,
            name: value.get("name")?.as_str()?.to_string(),
            granted_ms: value.get("granted_ms")?.as_u64()?,
            expires_ms: value.get("expires_ms")?.as_u64()?,
            approval: value
                .get("approval")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
    }
}

fn load_or_create_local_signer() -> Result<LocalSigner, String> {
    let seed = match std::fs::read_to_string(LOCAL_KEY_PATH) {
        Ok(text) => harnessos_oci::seed_from_hex(text.trim())
            .map_err(|err| format!("{LOCAL_KEY_PATH}: {err}"))?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut seed = [0u8; 32];
            {
                use std::io::Read as _;
                let mut urandom = fs::File::open("/dev/urandom")
                    .map_err(|err| format!("open /dev/urandom: {err}"))?;
                urandom
                    .read_exact(&mut seed)
                    .map_err(|err| format!("read /dev/urandom: {err}"))?;
            }
            if let Some(parent) = Path::new(LOCAL_KEY_PATH).parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("create {}: {err}", parent.display()))?;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
            fs::write(LOCAL_KEY_PATH, format!("{}\n", hex_lower(&seed)))
                .map_err(|err| format!("write {LOCAL_KEY_PATH}: {err}"))?;
            let _ = fs::set_permissions(LOCAL_KEY_PATH, fs::Permissions::from_mode(0o600));
            seed
        }
        Err(err) => return Err(format!("read {LOCAL_KEY_PATH}: {err}")),
    };
    let public_hex = hex_lower(&harnessos_oci::public_key_from_seed(&seed));
    // The public key file is written before any local manifest can be loaded;
    // agent-core fails closed if it is missing or malformed.
    if fs::read_to_string(LOCAL_PUB_PATH).ok().as_deref() != Some(public_hex.as_str()) {
        fs::write(LOCAL_PUB_PATH, format!("{public_hex}\n"))
            .map_err(|err| format!("write {LOCAL_PUB_PATH}: {err}"))?;
        let _ = fs::set_permissions(LOCAL_PUB_PATH, fs::Permissions::from_mode(0o644));
    }
    Ok(LocalSigner { seed, public_hex })
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_lower(&Sha256::digest(bytes))
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return Err("odd hex length".to_string());
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let hi = (pair[0] as char)
            .to_digit(16)
            .ok_or_else(|| "invalid hex".to_string())?;
        let lo = (pair[1] as char)
            .to_digit(16)
            .ok_or_else(|| "invalid hex".to_string())?;
        out.push((hi * 16 + lo) as u8);
    }
    Ok(out)
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    Ok(format!("sha256:{}", sha256_hex(&bytes)))
}

/// Copy a directory tree for an app bundle. Symlinks and special files are
/// rejected so a bundle cannot smuggle links outside its root.
fn copy_tree_checked(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|err| format!("create {}: {err}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|err| format!("list {}: {err}", src.display()))? {
        let entry = entry.map_err(|err| err.to_string())?;
        let ty = entry.file_type().map_err(|err| err.to_string())?;
        let target = dst.join(entry.file_name());
        if ty.is_symlink() {
            return Err(format!(
                "symlink not allowed in app bundle: {}",
                entry.path().display()
            ));
        }
        if ty.is_dir() {
            copy_tree_checked(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), &target)
                .map_err(|err| format!("copy {}: {err}", entry.path().display()))?;
        } else {
            return Err(format!(
                "special file not allowed in app bundle: {}",
                entry.path().display()
            ));
        }
    }
    Ok(())
}

fn collect_bundle_files(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|err| format!("list {}: {err}", dir.display()))? {
        let entry = entry.map_err(|err| err.to_string())?;
        let ty = entry.file_type().map_err(|err| err.to_string())?;
        let path = entry.path();
        if ty.is_symlink() {
            return Err(format!(
                "symlink not allowed in app bundle: {}",
                path.display()
            ));
        }
        if ty.is_dir() {
            collect_bundle_files(root, &path, out)?;
        } else if ty.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|err| err.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, file_sha256(&path)?);
        } else {
            return Err(format!(
                "special file not allowed in app bundle: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn verify_bundle_signature(
    public_hex: &str,
    bytes: &[u8],
    signature_hex: &str,
) -> Result<(), String> {
    let pub_bytes = hex_decode(public_hex)?;
    if pub_bytes.len() != 32 {
        return Err("local public key must be 32 bytes".to_string());
    }
    let public = ed25519_compact::PublicKey::from_slice(&pub_bytes)
        .map_err(|err| format!("invalid local public key: {err:?}"))?;
    let sig_bytes = hex_decode(signature_hex)?;
    let signature = ed25519_compact::Signature::from_slice(&sig_bytes)
        .map_err(|err| format!("invalid bundle signature: {err:?}"))?;
    public
        .verify(bytes, &signature)
        .map_err(|_| "bundle signature rejected".to_string())
}

fn manifest_window(manifest: &AgentManifest) -> Value {
    let has_ui = manifest.spec.ui.is_some();
    let (chat, sidebar) = manifest
        .spec
        .window
        .as_ref()
        .map(|window| window.effective(has_ui))
        .unwrap_or((!has_ui, !has_ui));
    json!({"chat": chat, "sidebar": sidebar})
}

fn manifest_summary(manifest: &AgentManifest) -> Value {
    let caps = manifest.spec.capabilities.as_slice();
    let tools: Vec<Value> = caps
        .iter()
        .filter_map(|cap| match cap {
            Capability::Tool { name } => Some(json!(name)),
            _ => None,
        })
        .collect();
    let paths: Vec<Value> = caps
        .iter()
        .filter_map(|cap| match cap {
            Capability::Path { path, rights } => {
                Some(json!({"path": path, "rights": rights.to_json()}))
            }
            _ => None,
        })
        .collect();
    let ui_protocol = manifest.spec.ui.as_ref().map(|ui| match ui {
        harnessos_agent_ui::UiSpec::A2ui(_) => "a2ui/1.0",
        harnessos_agent_ui::UiSpec::McpApp(_) => "mcp-app/1",
    });
    json!({
        "id": format!("a-{}", manifest.metadata.name),
        "name": manifest.metadata.name,
        "version": manifest.metadata.version,
        "vendor": manifest.metadata.vendor,
        "digest": manifest.metadata.digest.to_string(),
        "origin": manifest.metadata.origin.as_str(),
        "trust": manifest.spec.trust.as_str(),
        "kind": manifest.spec.kind.as_str(),
        "exposure": manifest.spec.exposure.as_str(),
        "lifecycle": manifest.spec.lifecycle.as_str(),
        "goal": manifest.spec.goal,
        "tools": tools,
        "paths": paths,
        "manage_apps": caps.iter().any(|cap| matches!(cap, Capability::ManageApps)),
        "has_ui": manifest.spec.ui.is_some(),
        "ui_protocol": ui_protocol,
        "access": manifest.spec.access,
        "window": manifest_window(manifest),
        "icon": manifest.icon().cloned().unwrap_or(Value::Null),
    })
}

fn ensure_agent_work_path(value: &str) -> Result<PathBuf, String> {
    if !value.starts_with('/') {
        return Err(format!("path '{value}' must be absolute"));
    }
    let path = PathBuf::from(value);
    if !(path == Path::new("/work") || path.starts_with("/work")) {
        return Err(format!("path '{value}' must be under /work"));
    }
    if value.split('/').any(|part| part == ".." || part == ".") {
        return Err(format!("path '{value}' contains . or .."));
    }
    if value.len() > 1 && value.ends_with('/') {
        return Err(format!("path '{value}' has a trailing slash"));
    }
    Ok(path)
}

fn ensure_apps_out_path(value: &str) -> Result<PathBuf, String> {
    let path = ensure_agent_work_path(value)?;
    if !path.starts_with("/work/apps") || path == Path::new("/work/apps") {
        return Err("app output must be under /work/apps/<name>".to_string());
    }
    Ok(path)
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn packages_dir() -> PathBuf {
    std::env::var("HARNESSOS_PACKAGE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            harnessos_packages::PackageStore::new("/var/lib/harness")
                .kind_dir(harnessos_packages::PackageKind::Agent)
        })
}

fn valid_package_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.starts_with('.')
        && name.ends_with(".oci")
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-' || byte == b'_'
        })
}

fn package_path_for_name(name: &str) -> Result<PathBuf, String> {
    let base = name.strip_suffix(".oci").unwrap_or(name);
    if base.is_empty()
        || base.len() > 80
        || base
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err(format!("invalid package name '{name}'"));
    }
    let path = packages_dir().join(format!("{base}.oci"));
    if !path.is_dir() {
        return Err(format!(
            "package '{base}' is not in {}",
            packages_dir().display()
        ));
    }
    Ok(path)
}

fn directory_size(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let child = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    total = total.saturating_add(directory_size(&child));
                } else {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}

fn version_parts(value: &str) -> Vec<u64> {
    value
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map_while(|part| part.parse::<u64>().ok())
        .collect()
}

fn version_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let mut a = version_parts(left);
    let mut b = version_parts(right);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    for (x, y) in a.iter().zip(b.iter()) {
        match x.cmp(y) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    left.cmp(right)
}

fn package_entry(manifest: &AgentManifest) -> Value {
    let mut value = manifest_summary(manifest);
    value["description"] = json!(manifest.spec.goal);
    value["file"] = json!(format!("{}.oci", manifest.metadata.name));
    value["valid"] = json!(true);
    value
}
impl AgentManager {
    pub fn new_with_default(
        state_dir: &Path,
        log_dir: &Path,
        default_agent: &str,
    ) -> Result<Self, String> {
        let mut registry = AgentRegistry::open(state_dir.join("agents"))?;
        if registry.skipped_lines() > 0 {
            // A power loss can truncate the append-only journal; the loader
            // keeps every intact record and rewrites the file.
            let skipped = registry.skipped_lines();
            crate::say_err(format_args!(
                "harnessd: registry recovered, dropped {skipped} torn line(s)\n"
            ));
            if let Ok(audit) = AuditLog::open(&state_dir.join("audit.jsonl")) {
                let _ = audit.append(
                    "registry",
                    "registry.recovered",
                    serde_json::json!({"skipped_lines": skipped}),
                );
            }
        }
        registry.mark_stale_failed()?;
        let audit = AuditLog::open(&state_dir.join("audit.jsonl")).ok();
        let cap_key = load_or_create_cap_key()?;
        let local_signer = load_or_create_local_signer().ok();
        let spawn_grants = load_spawn_grants(state_dir);
        if local_signer.is_none() {
            crate::say_err(format_args!(
                "harnessd: local agent signer unavailable; locally created agents are disabled\n"
            ));
        }
        let obs = SpanWriter::open(state_dir.join("otel-lifecycle.jsonl")).ok();
        let active = std::fs::read_to_string(state_dir.join("default-agent"))
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let default_agent = active.as_deref().unwrap_or(default_agent);
        let binary = if Path::new(AGENT_RUNTIME_BIN).is_file() {
            Some(PathBuf::from(AGENT_RUNTIME_BIN))
        } else if Path::new(AGENTD_BIN).is_file() {
            Some(PathBuf::from(AGENTD_BIN))
        } else {
            None
        };
        Ok(Self {
            registry,
            processes: BTreeMap::new(),
            default_agent: AgentId::parse(default_agent).map_err(|err| err.to_string())?,
            cgroup_root: PathBuf::from(CGROUP_ROOT),
            binary,
            audit,
            log_dir: log_dir.to_path_buf(),
            state_dir: state_dir.to_path_buf(),
            catalog_dir: state_dir.join("manifests"),
            cap_key,
            obs,
            model_resolutions: BTreeMap::new(),
            restarts: BTreeMap::new(),
            intentional_stop: false,
            local_signer,
            spawn_grants,
        })
    }

    pub fn in_memory() -> Self {
        Self {
            registry: AgentRegistry::new(),
            processes: BTreeMap::new(),
            default_agent: AgentId::parse(DEFAULT_AGENT).unwrap_or_else(|_| unreachable!()),
            cgroup_root: PathBuf::new(),
            binary: None,
            audit: None,
            log_dir: PathBuf::from("/var/log/harness"),
            state_dir: PathBuf::new(),
            catalog_dir: PathBuf::new(),
            cap_key: Vec::new(),
            obs: None,
            model_resolutions: BTreeMap::new(),
            restarts: BTreeMap::new(),
            intentional_stop: true,
            local_signer: None,
            spawn_grants: Vec::new(),
        }
    }

    pub fn default_agent(&self) -> &AgentId {
        &self.default_agent
    }

    /// Effective model for the default agent, as resolved at launch.
    pub fn model_resolution(&self) -> Value {
        self.model_resolutions
            .get(&self.default_agent)
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Effective model for every launched agent.
    pub fn model_resolutions(&self) -> Value {
        Value::Array(self.model_resolutions.values().cloned().collect())
    }

    /// Default model (and selectable set) for every installed agent, even if
    /// it has not been launched yet. The UI uses this for settings dialogs.
    pub fn agent_models_json(&self) -> Value {
        let mut ids: Vec<AgentId> = vec![self.default_agent.clone()];
        if let Ok(app_manager) = AgentId::parse("a-app-manager") {
            ids.push(app_manager);
        }
        if let Ok(entries) = fs::read_dir(&self.catalog_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                    if let Ok(id) = AgentId::parse(stem) {
                        ids.push(id);
                    }
                }
            }
        }
        ids.sort();
        ids.dedup();
        let mut items = Vec::new();
        for id in ids {
            let Ok(Some(manifest)) = self.manifest_for(&id) else {
                continue;
            };
            if manifest.spec.model.mode == ModelMode::None {
                continue;
            }
            let configured = self.agent_model_profile(&id);
            items.push(json!({
                "agent": id.as_str(),
                "default_model": configured,
                "manifest_profile": manifest.spec.model.profile,
                "allowed_profiles": self.allowed_model_profiles(&id, &manifest),
            }));
        }
        Value::Array(items)
    }

    pub fn list_json(&self) -> Value {
        self.registry.to_json()
    }

    pub fn inspect_json(&self, id: &AgentId) -> Result<Value, String> {
        let mut value = self
            .registry
            .get(id)
            .map(AgentRecord::to_json)
            .ok_or_else(|| format!("unknown agent {id}"))?;
        if let Some(object) = value.as_object_mut() {
            object.insert("pinned".to_string(), json!(read_agent_pinned(id)));
            object.insert(
                "role_pinned".to_string(),
                json!(harnessos_toolhub::role_pinned(id.as_str())),
            );
        }
        Ok(value)
    }

    /// Installed UI contract for the GUI. Only public manifest fields are
    /// exposed: no capabilities, security scopes, paths or environment.
    /// Declared services for an installed agent manifest.
    pub fn is_running(&self, id: &AgentId) -> bool {
        self.processes.contains_key(id)
    }

    pub fn service_specs(&self, id: &AgentId) -> Vec<harnessos_agent_core::manifest::ServiceSpec> {
        self.manifest_for(id)
            .ok()
            .flatten()
            .map(|manifest| manifest.spec.services.clone())
            .unwrap_or_default()
    }

    /// Safe, read-only description of application services declared by the
    /// installed manifests. Commands, env and working directories are
    /// deliberately not exposed; only names, ports, URLs and health metadata
    /// reach the browser.
    pub fn app_service_specs_json(&self) -> Value {
        let mut ids: BTreeSet<AgentId> = BTreeSet::new();
        ids.insert(self.default_agent.clone());
        if let Ok(app_manager) = AgentId::parse("a-app-manager") {
            ids.insert(app_manager);
        }
        if let Ok(entries) = fs::read_dir(&self.catalog_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                    if let Ok(id) = AgentId::parse(stem) {
                        ids.insert(id);
                    }
                }
            }
        }
        let mut items = Vec::new();
        for id in ids {
            let Ok(Some(manifest)) = self.manifest_for(&id) else {
                continue;
            };
            for spec in &manifest.spec.services {
                let first_port = spec.ports.first().copied();
                items.push(json!({
                    "agent": id.as_str(),
                    "name": spec.name,
                    "ports": spec.ports,
                    "expose": spec.expose,
                    "url": first_port.map(|port| format!("http://127.0.0.1:{port}")),
                    "health_url": spec.health.as_ref().map(|health| health.url.clone()),
                    "health_interval_s": spec.health.as_ref().map(|health| health.interval_s),
                    "log_agent": id.as_str(),
                    "log_name": spec.name,
                    "declared": true,
                }));
            }
        }
        Value::Array(items)
    }

    pub fn ui_json(&self, id: &AgentId) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let digest = manifest.metadata.digest.to_string();
        let asset_base = format!("/api/ui/app/{}", digest.trim_start_matches("sha256:"));
        Ok(json!({
            "id": id.as_str(),
            "digest": digest,
            "name": manifest.metadata.name,
            "running": self.registry.get(id).is_some(),
            "ui": manifest.spec.ui.as_ref().map(|ui| ui.to_json()),
            "ui_protocol": manifest.spec.ui.as_ref().map(|ui| match ui {
                harnessos_agent_ui::UiSpec::A2ui(_) => "a2ui/1.0",
                harnessos_agent_ui::UiSpec::McpApp(_) => "mcp-app/1",
            }),
            "asset_base": asset_base,
        }))
    }

    /// Validate a direct MCP Apps tool call against the manifest capabilities.
    pub fn ui_tool_target(&self, id: &AgentId, tool: &str) -> Result<PathBuf, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let allowed = manifest
            .spec
            .capabilities
            .as_slice()
            .iter()
            .any(|cap| matches!(cap, harnessos_agent_core::cap::Capability::Tool { name } if name == tool));
        if !allowed {
            return Err(format!(
                "tool '{tool}' is outside the manifest capabilities"
            ));
        }
        Ok(agent_socket_path(id))
    }

    /// Validate an action name against the installed UI contract. A target is
    /// either a tool call or a declarative `ui.sources` fetch; the caller drops
    /// the manager lock before the blocking agent RPC.
    pub fn ui_action_target(&self, id: &AgentId, action: &str) -> Result<UiActionTarget, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let ui = manifest
            .spec
            .ui
            .as_ref()
            .ok_or_else(|| format!("agent {id} has no ui"))?;
        let harnessos_agent_ui::UiSpec::A2ui(a2ui) = ui else {
            return Err("mcp app widgets do not expose ui actions".to_string());
        };
        let target = a2ui
            .actions
            .get(action)
            .ok_or_else(|| format!("unknown ui action '{action}'"))?;
        if let Some(source_name) = &target.source {
            let source = a2ui
                .sources
                .get(source_name)
                .ok_or_else(|| format!("ui action '{action}' references unknown source"))?;
            return Ok(UiActionTarget::Source {
                socket: agent_socket_path(id),
                action: action.to_string(),
                name: source_name.clone(),
                source: source.to_json(),
                requires_approval: target.requires_approval,
            });
        }
        let allowed = manifest
            .spec
            .capabilities
            .as_slice()
            .iter()
            .any(|cap| matches!(cap, harnessos_agent_core::cap::Capability::Tool { name } if name == &target.tool));
        if !allowed {
            return Err(format!(
                "ui action '{action}' references a tool outside the manifest capabilities"
            ));
        }
        Ok(UiActionTarget::Tool {
            socket: agent_socket_path(id),
            action: action.to_string(),
            tool: target.tool.clone(),
            requires_approval: target.requires_approval,
        })
    }

    pub fn start(&mut self) -> Result<(), String> {
        if self.processes.contains_key(&self.default_agent) {
            return Ok(());
        }
        let id = self.default_agent.clone();
        if let Some(state) = self.restarts.get_mut(&id) {
            state.next_restart = None;
        }
        // Starting re-enables supervision: a previous `stop` must not keep
        // crash restarts disabled for the rest of the daemon lifetime.
        self.intentional_stop = false;
        let manifest = self
            .manifest_for(&id)?
            .ok_or_else(|| format!("default agent {id} is not installed"))?;
        self.start_agent(&id, manifest)
    }

    /// Base (signed) manifest for `id`, before any root-owned operator
    /// override is applied.
    fn base_manifest_for(&self, id: &AgentId) -> Result<Option<AgentManifest>, String> {
        if is_builtin_assistant(id) {
            if let Some(manifest) = builtin_manifest_from_image("assistant")? {
                return Ok(Some(manifest));
            }
            let worker = worker_coder_manifest().map_err(|err| err.to_string())?;
            let manifest = assistant_manifest(&worker).map_err(|err| err.to_string())?;
            return Ok(Some(manifest));
        }
        if id.as_str() == "a-app-manager" {
            if let Some(manifest) = builtin_manifest_from_image("app-manager")? {
                return Ok(Some(manifest));
            }
            let worker = worker_coder_manifest().map_err(|err| err.to_string())?;
            let manifest = app_manager_manifest(&worker).map_err(|err| err.to_string())?;
            return Ok(Some(manifest));
        }
        self.load_installed(id)
    }

    fn agent_override_path(&self, id: &AgentId) -> PathBuf {
        self.state_dir
            .join("agent-overrides")
            .join(format!("{}.json", id.as_str()))
    }

    fn read_agent_override_settings(&self, id: &AgentId) -> Result<Option<Value>, String> {
        let path = self.agent_override_path(id);
        if !path.is_file() {
            return Ok(None);
        }
        let text =
            fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|err| format!("parse {}: {err}", path.display()))?;
        if !value.is_object() {
            return Err(format!("{} must contain a JSON object", path.display()));
        }
        Ok(Some(value))
    }

    fn write_agent_override_settings(&self, id: &AgentId, settings: &Value) -> Result<(), String> {
        let path = self.agent_override_path(id);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("mkdir {}: {err}", parent.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_vec(settings).map_err(|err| err.to_string())?;
        fs::write(&tmp, body).map_err(|err| format!("write {}: {err}", tmp.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
            .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
        fs::rename(&tmp, &path).map_err(|err| format!("rename {}: {err}", path.display()))?;
        Ok(())
    }

    /// Apply the root-owned operator override (if any) to a signed manifest.
    /// The base signature/digest stay intact; overrides are operator policy,
    /// validated with the same rules as local T3 settings and audited on save.
    fn apply_agent_override(
        &self,
        id: &AgentId,
        manifest: &AgentManifest,
    ) -> Result<AgentManifest, String> {
        if manifest.metadata.origin == Origin::Local {
            return Ok(manifest.clone());
        }
        let Some(settings) = self.read_agent_override_settings(id)? else {
            return Ok(manifest.clone());
        };
        crate::agent_forge::apply_local_settings(manifest, &settings, &gateway_model_catalog())
    }

    /// Manifest for `id`: the catalog copy for installed agents, or the
    /// built-in assistant manifest (compat: `a-assistant` has no catalog file
    /// because it ships with the image).
    fn manifest_for(&self, id: &AgentId) -> Result<Option<AgentManifest>, String> {
        // Ephemeral child workers are not installed manifests; their running
        // process owns the manifest. This is needed by agent.call, which
        // resolves the child's default model before RPCing it.
        if let Some(process) = self.processes.get(id) {
            return Ok(Some(self.apply_agent_override(id, &process.manifest)?));
        }
        match self.base_manifest_for(id)? {
            Some(manifest) => Ok(Some(self.apply_agent_override(id, &manifest)?)),
            None => Ok(None),
        }
    }

    pub fn install_oci(&mut self, package: &str) -> Result<AgentId, String> {
        let (manifest, _verified) = self.verify_oci_trusted(Path::new(package))?;
        let id = AgentId::parse(format!("a-{}", manifest.metadata.name))
            .map_err(|err| err.to_string())?;
        let rootfs = self.state_dir.join("oci").join("rootfs").join(id.as_str());
        let staging = rootfs.with_extension("staging");
        let _ = fs::remove_dir_all(&staging);
        harnessos_oci::extract_rootfs(Path::new(package), &staging)?;
        let _ = fs::remove_dir_all(&rootfs);
        fs::rename(&staging, &rootfs)
            .map_err(|err| format!("install rootfs {}: {err}", rootfs.display()))?;
        let id = self.install_manifest(manifest)?;
        let packages = self.state_dir.join("oci").join("packages");
        let target = packages.join(id.as_str());
        let _ = fs::remove_dir_all(&target);
        let _ = copy_dir_all(Path::new(package), &target);
        self.audit(
            "agent",
            "agent.install_oci",
            json!({"id": id.as_str(), "package": package}),
        );
        Ok(id)
    }

    pub fn update_oci(&mut self, package: &str) -> Result<AgentId, String> {
        let (manifest, _verified) = self.verify_oci_trusted(Path::new(package))?;
        let id = AgentId::parse(format!("a-{}", manifest.metadata.name))
            .map_err(|err| err.to_string())?;
        self.save_history(&id)?;
        self.install_oci(package)
    }

    pub fn rollback_oci(&mut self, id: &AgentId) -> Result<AgentId, String> {
        let history = self.state_dir.join("oci").join("history").join(id.as_str());
        let mut files: Vec<PathBuf> = fs::read_dir(&history)
            .map_err(|err| format!("history {}: {err}", history.display()))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
            .collect();
        files.sort();
        let path = files
            .pop()
            .ok_or_else(|| format!("no previous version for {id}"))?;
        let value: Value = serde_json::from_slice(
            &fs::read(&path).map_err(|err| format!("read {}: {err}", path.display()))?,
        )
        .map_err(|err| format!("parse {}: {err}", path.display()))?;
        let manifest = AgentManifest::from_json(&value).map_err(|err| err.to_string())?;
        let new_id = self.install_manifest(manifest)?;
        let rootfs_backup = path.with_extension("rootfs");
        if rootfs_backup.is_dir() {
            let dst = self
                .state_dir
                .join("oci")
                .join("rootfs")
                .join(new_id.as_str());
            let staging = dst.with_extension("staging");
            let _ = fs::remove_dir_all(&staging);
            if copy_tree_checked(&rootfs_backup, &staging).is_ok() {
                let _ = fs::remove_dir_all(&dst);
                let _ = fs::rename(&staging, &dst);
            }
            let _ = fs::remove_dir_all(&rootfs_backup);
        }
        let _ = fs::remove_file(path);
        self.audit(
            "agent",
            "agent.rollback_oci",
            json!({"id": new_id.as_str()}),
        );
        Ok(new_id)
    }

    fn save_history(&self, id: &AgentId) -> Result<(), String> {
        let history = self.state_dir.join("oci").join("history").join(id.as_str());
        fs::create_dir_all(&history)
            .map_err(|err| format!("create {}: {err}", history.display()))?;
        let value = self
            .load_installed(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?
            .to_json();
        let stamp = harnessos_observability::now_unix_nano();
        let path = history.join(format!("{stamp}.json"));
        fs::write(
            &path,
            serde_json::to_vec_pretty(&value).map_err(|err| err.to_string())?,
        )
        .map_err(|err| format!("write {}: {err}", path.display()))?;
        let rootfs = self.state_dir.join("oci").join("rootfs").join(id.as_str());
        if rootfs.is_dir() {
            let backup = history.join(format!("{stamp}.rootfs"));
            if let Err(err) = copy_tree_checked(&rootfs, &backup) {
                crate::say_err(format_args!("harnessd: history rootfs {id}: {err}\n"));
            }
        }
        Ok(())
    }

    pub fn install_manifest(&mut self, manifest: AgentManifest) -> Result<AgentId, String> {
        manifest.validate().map_err(|err| err.to_string())?;
        let name = manifest.metadata.name.trim().to_ascii_lowercase();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("manifest name must be a simple slug".to_string());
        }
        let id = AgentId::parse(format!("a-{name}")).map_err(|err| err.to_string())?;
        if id.as_str() == DEFAULT_AGENT {
            return Err("a-assistant is built-in and cannot be replaced".to_string());
        }
        fs::create_dir_all(&self.catalog_dir)
            .map_err(|err| format!("create {}: {err}", self.catalog_dir.display()))?;
        let path = self.catalog_dir.join(format!("{id}.json"));
        let tmp = self.catalog_dir.join(format!(".{id}.json.tmp"));
        let body = serde_json::to_vec_pretty(&manifest.to_json())
            .map_err(|err| format!("serialize manifest: {err}"))?;
        fs::write(&tmp, body).map_err(|err| format!("write {}: {err}", tmp.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644))
            .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
        fs::rename(&tmp, &path).map_err(|err| format!("install {}: {err}", path.display()))?;
        if let Some(harnessos_agent_ui::UiSpec::McpApp(app)) = &manifest.spec.ui {
            install_mcp_assets(manifest.metadata.digest.as_ref(), app)?;
        }
        self.audit(
            "agent",
            "agent.install",
            json!({"id": id.as_str(), "name": manifest.metadata.name, "digest": manifest.metadata.digest.to_string()}),
        );
        Ok(id)
    }

    pub fn catalog_json(&self) -> Value {
        let mut items = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.catalog_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                if let Ok(Some(manifest)) = self.load_installed_str(stem) {
                    let running = AgentId::parse(stem)
                        .map(|id| self.processes.contains_key(&id))
                        .unwrap_or(false);
                    items.push(json!({
                        "id": stem,
                        "name": manifest.metadata.name,
                        "version": manifest.metadata.version,
                        "vendor": manifest.metadata.vendor,
                        "digest": manifest.metadata.digest.to_string(),
                        "origin": manifest.metadata.origin.as_str(),
                        "trust": manifest.spec.trust.as_str(),
                        "exposure": manifest.spec.exposure.as_str(),
                        "lifecycle": manifest.spec.lifecycle.as_str(),
                        "goal": manifest.spec.goal,
                        "running": running,
                        "default": stem == self.default_agent.as_str(),
                        "has_ui": manifest.spec.ui.is_some(),
                        "ui_protocol": manifest.spec.ui.as_ref().map(|ui| match ui {
                            harnessos_agent_ui::UiSpec::A2ui(_) => "a2ui/1.0",
                            harnessos_agent_ui::UiSpec::McpApp(_) => "mcp-app/1",
                        }),
                        "window": manifest_window(&manifest),
                        "icon": manifest.icon().cloned().unwrap_or(Value::Null),
                    }));
                }
            }
        }
        // The built-in assistant has no catalog file (it ships in the image),
        // but the GUI still needs its UI card. Expose it like an installed
        // manifest without letting a local file shadow it.
        if !items.iter().any(|item| item["id"] == "a-assistant") {
            let builtin_id = AgentId::parse("a-assistant");
            let builtin_manifest = builtin_id
                .as_ref()
                .ok()
                .and_then(|id| self.manifest_for(id).ok().flatten());
            if let (Ok(id), Some(manifest)) = (builtin_id, builtin_manifest) {
                items.push(json!({
                    "id": id.as_str(),
                    "name": manifest.metadata.name,
                    "version": manifest.metadata.version,
                    "vendor": manifest.metadata.vendor,
                    "digest": manifest.metadata.digest.to_string(),
                    "origin": manifest.metadata.origin.as_str(),
                    "trust": manifest.spec.trust.as_str(),
                    "exposure": manifest.spec.exposure.as_str(),
                    "lifecycle": manifest.spec.lifecycle.as_str(),
                    "goal": manifest.spec.goal,
                    "running": self.processes.contains_key(&id),
                    "default": id == self.default_agent,
                    "has_ui": manifest.spec.ui.is_some(),
                    "ui_protocol": manifest.spec.ui.as_ref().map(|ui| match ui {
                        harnessos_agent_ui::UiSpec::A2ui(_) => "a2ui/1.0",
                        harnessos_agent_ui::UiSpec::McpApp(_) => "mcp-app/1",
                    }),
                    "window": manifest_window(&manifest),
                    "icon": manifest.icon().cloned().unwrap_or(Value::Null),
                }));
            }
        }
        json!(items)
    }

    pub fn use_agent(&mut self, id: &AgentId) -> Result<(), String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        if manifest.spec.exposure != harnessos_agent_core::Exposure::User {
            return Err("only exposure=user manifests can be the default agent".to_string());
        }
        if self.processes.contains_key(&self.default_agent) {
            self.stop_agent(&self.default_agent.clone())?;
        }
        // A top-level spawn may already run the target under its stable id; it
        // has to be restarted so `launch()` repoints the compat socket and the
        // chat UI really talks to the new default agent.
        if self.processes.contains_key(id) {
            self.stop_agent(id)?;
        }
        self.default_agent = id.clone();
        let active = self.state_dir.join("default-agent");
        fs::write(&active, format!("{id}\n"))
            .map_err(|err| format!("write {}: {err}", active.display()))?;
        self.start()?;
        self.audit("agent", "agent.use", json!({"id": id.as_str()}));
        Ok(())
    }

    /// Public half of the local T3 key, for diagnostics and the UI.
    pub fn local_public_key(&self) -> Option<&str> {
        self.local_signer
            .as_ref()
            .map(|signer| signer.public_hex.as_str())
    }

    fn sign_local(&self, manifest: &mut AgentManifest) -> Result<(), String> {
        let signer = self
            .local_signer
            .as_ref()
            .ok_or_else(|| "local agent signer is unavailable".to_string())?;
        manifest.metadata.origin = Origin::Local;
        manifest.spec.trust = TrustTier::T3;
        manifest
            .sign_with_seed(&signer.seed)
            .map_err(|err| format!("sign local manifest: {err}"))
    }

    fn ensure_local_quota(&self, name: &str) -> Result<(), String> {
        let mut local = 0usize;
        let mut total = 0usize;
        if let Ok(entries) = fs::read_dir(&self.catalog_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                total += 1;
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                    if let Ok(Some(manifest)) = self.load_installed_str(stem) {
                        if manifest.metadata.origin == Origin::Local {
                            local += 1;
                        }
                    }
                }
            }
        }
        if total >= MAX_INSTALLED_AGENTS
            && !self.catalog_dir.join(format!("a-{name}.json")).is_file()
        {
            return Err(format!(
                "quota exceeded: at most {MAX_INSTALLED_AGENTS} installed agents"
            ));
        }
        if local >= MAX_LOCAL_AGENTS && !self.catalog_dir.join(format!("a-{name}.json")).is_file() {
            return Err(format!(
                "quota exceeded: at most {MAX_LOCAL_AGENTS} locally created agents"
            ));
        }
        Ok(())
    }

    /// The installed `origin=package` manifest owns this name; a local draft
    /// must not overwrite a release-signed agent.
    fn ensure_local_name_free(&self, name: &str) -> Result<(), String> {
        let id = format!("a-{name}");
        if let Some(manifest) = self.load_installed_str(&id)? {
            if manifest.metadata.origin == Origin::Package {
                return Err(format!(
                    "agent name '{name}' is owned by a signed package; choose another name"
                ));
            }
        }
        Ok(())
    }

    fn install_local(&mut self, mut manifest: AgentManifest) -> Result<AgentId, String> {
        self.ensure_local_quota(&manifest.metadata.name)?;
        self.ensure_local_name_free(&manifest.metadata.name)?;
        self.sign_local(&mut manifest)?;
        self.install_manifest(manifest)
    }

    /// Root/console path: compile a draft and install it as a local T3 agent.
    pub fn create_local_draft(&mut self, draft: &Value, activate: bool) -> Result<Value, String> {
        let compiled = crate::agent_forge::compile(
            draft,
            &crate::agent_forge::Principal::Root,
            None,
            &gateway_model_catalog(),
        )?;
        let exposure = compiled.manifest.spec.exposure;
        let digest = compiled.manifest.metadata.digest.to_string();
        let name = compiled.manifest.metadata.name.clone();
        let id = self.install_local(compiled.manifest)?;
        self.audit(
            "agent",
            "agent.create",
            json!({"id": id.as_str(), "name": name, "digest": digest, "actor": "root"}),
        );
        if activate && exposure == Exposure::User {
            self.use_agent(&id)?;
        }
        Ok(
            json!({"id": id.as_str(), "digest": digest, "name": name, "exposure": exposure.as_str()}),
        )
    }

    /// Root/console path with an explicit manifest body (advanced users).
    pub fn create_local_manifest(
        &mut self,
        value: &Value,
        activate: bool,
    ) -> Result<Value, String> {
        let mut manifest =
            AgentManifest::from_json_unverified(value).map_err(|err| format!("manifest: {err}"))?;
        manifest.metadata.origin = Origin::Local;
        manifest.spec.trust = TrustTier::T3;
        // An explicit local manifest is root-authored; keep its egress in sync
        // with the gateway profile so a cloud profile cannot be pinned with
        // egress=none (and a local profile cannot claim egress it does not need).
        let catalog = gateway_model_catalog();
        if let Some(profile) = manifest.spec.model.profile.as_deref() {
            match catalog.get(profile) {
                Some(true) => {
                    manifest.spec.security.egress = "allowlist".to_string();
                    manifest.spec.security.secret_scope = "llm".to_string();
                }
                Some(false) => {
                    manifest.spec.security.egress = "none".to_string();
                    manifest.spec.security.secret_scope = "none".to_string();
                }
                None => {}
            }
        }
        manifest.clear_signature();
        let digest = manifest
            .compute_digest()
            .map_err(|err| format!("digest: {err}"))?;
        manifest.metadata.digest = digest.clone();
        let exposure = manifest.spec.exposure;
        let name = manifest.metadata.name.clone();
        let id = self.install_local(manifest)?;
        self.audit(
            "agent",
            "agent.create",
            json!({"id": id.as_str(), "name": name, "digest": digest.to_string(), "actor": "root", "mode": "manifest"}),
        );
        if activate && exposure == Exposure::User {
            self.use_agent(&id)?;
        }
        Ok(
            json!({"id": id.as_str(), "digest": digest.to_string(), "name": name, "exposure": exposure.as_str()}),
        )
    }

    /// Agent path: compile a draft against the caller's own capabilities.
    pub fn define_from_agent(&mut self, caller: &AgentId, draft: &Value) -> Result<Value, String> {
        let parent = self
            .processes
            .get(caller)
            .map(|process| process.manifest.clone())
            .or(self.manifest_for(caller)?)
            .ok_or_else(|| format!("caller {caller} manifest is not available"))?;
        let effective_caps = caps_with_developer_grants(
            &self.state_dir,
            caller.as_str(),
            &caps_with_effective_network(
                &self.state_dir,
                caller.as_str(),
                &parent.spec.capabilities,
            )?,
        )?;
        let compiled = crate::agent_forge::compile(
            draft,
            &crate::agent_forge::Principal::Agent {
                id: caller,
                caps: &effective_caps,
            },
            Some(&parent),
            &gateway_model_catalog(),
        )?;
        let spawn_grant = compiled.spawn_grant;
        let compiled_digest = compiled.manifest.metadata.digest.clone();
        let name = compiled.manifest.metadata.name.clone();
        let id = self.install_local(compiled.manifest)?;
        // Use the digest of the manifest that was actually installed: signing
        // recomputes it, and a spawn grant must match the catalog entry byte
        // for byte.
        let digest = self
            .load_installed(&id)?
            .map(|manifest| manifest.metadata.digest)
            .unwrap_or(compiled_digest);
        if spawn_grant {
            self.add_spawn_grant(caller, &digest, &name, "");
        }
        self.audit(
            "agent",
            "agent.define",
            json!({
                "id": id.as_str(),
                "caller": caller.as_str(),
                "name": name,
                "digest": digest.to_string(),
                "spawn_grant": spawn_grant
            }),
        );
        crate::say_err(format_args!(
            "forge: defined {id} for {caller} (digest {digest}, spawnable {spawn_grant})\n"
        ));
        Ok(json!({
            "id": id.as_str(),
            "name": name,
            "digest": digest.to_string(),
            "spawnable": spawn_grant,
        }))
    }

    /// Re-sign a locally created agent with a new exposure. Package agents
    /// keep the exposure their author signed.
    pub fn promote_local(&mut self, id: &AgentId, exposure_text: &str) -> Result<Value, String> {
        let exposure = Exposure::parse(exposure_text).map_err(|err| err.to_string())?;
        let mut manifest = self
            .load_installed(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        if manifest.metadata.origin != Origin::Local {
            return Err("only locally created agents can be promoted".to_string());
        }
        if id == &self.default_agent && exposure != Exposure::User {
            return Err("the default agent must keep exposure=user".to_string());
        }
        manifest.spec.exposure = exposure;
        manifest.clear_signature();
        self.sign_local(&mut manifest)?;
        let digest = manifest.metadata.digest.to_string();
        self.install_manifest(manifest.clone())?;
        // A running process keeps its own manifest copy, and `manifest_for`
        // prefers it over the catalog file. Without this refresh `agent use`
        // right after a promote still sees the old exposure and refuses.
        if let Some(process) = self.processes.get_mut(id) {
            process.manifest = manifest;
        }
        self.audit(
            "agent",
            "agent.promote",
            json!({"id": id.as_str(), "exposure": exposure.as_str(), "digest": digest}),
        );
        Ok(json!({"id": id.as_str(), "digest": digest, "exposure": exposure.as_str()}))
    }

    /// Full manifest view for the operator settings dialog. Built-in and
    /// package agents are returned for reading but marked not editable.
    /// Root state directory, used by Stage 5 operator policy/signing helpers.
    pub fn state_root(&self) -> &Path {
        &self.state_dir
    }

    /// Restart a running agent after a root-owned policy override changed so
    /// the freshly minted capability token carries the new grants.
    fn restart_after_policy_change(
        &mut self,
        id: &AgentId,
        manifest: &AgentManifest,
    ) -> (bool, Option<String>) {
        if !self.processes.contains_key(id) {
            return (false, None);
        }
        match self.restart_agent(id) {
            Ok(()) => (true, None),
            Err(err) if err.contains("has no parent") => {
                let name = manifest.metadata.name.clone();
                match self
                    .stop_agent(id)
                    .and_then(|_| self.spawn_top_level(&name).map(|_| ()))
                {
                    Ok(()) => (true, None),
                    Err(err) => (false, Some(err)),
                }
            }
            Err(err) => (false, Some(err)),
        }
    }

    /// Per-agent skill allowlist and available skill catalog for settings UI.
    pub fn skills_get(&self, id: &AgentId) -> Result<Value, String> {
        let _ = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let (skills, source) = match read_skills_policy(&self.state_dir, id.as_str())? {
            Some(skills) => (skills, "override"),
            None => (vec!["*".to_string()], "default"),
        };
        Ok(json!({
            "id": id.as_str(),
            "skills": skills,
            "source": source,
            "available": available_skills(),
        }))
    }

    /// Set the per-agent skill allowlist. An empty list hides every skill;
    /// `["*"]` allows all. Skills never widen capabilities, so the manifest is
    /// not modified; a running agent is restarted to receive a fresh token.
    pub fn skills_set(&mut self, id: &AgentId, skills: &[String]) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let canonical = validate_skill_list(skills)?;
        write_skills_policy(&self.state_dir, id.as_str(), &canonical)?;
        let was_running = self.processes.contains_key(id);
        let (restarted, restart_error) = self.restart_after_policy_change(id, &manifest);
        let restart_required = was_running && !restarted;
        self.audit(
            "agent",
            "agent.skills",
            json!({
                "id": id.as_str(),
                "skills": canonical,
                "restarted": restarted,
                "restart_required": restart_required,
                "restart_error": restart_error,
            }),
        );
        Ok(json!({
            "id": id.as_str(),
            "skills": canonical,
            "source": "override",
            "restarted": restarted,
            "restart_required": restart_required,
            "restart_error": restart_error,
        }))
    }

    /// Effective per-agent network allowlist plus its source. A root-owned
    /// operator override (`state/agent-network/<id>.json`) wins over the signed
    /// manifest network capabilities, so built-in/package agents can be granted
    /// (or denied) network access without changing release signatures.
    pub fn network_get(&self, id: &AgentId) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let manifest_network = network_entries(&manifest.spec.capabilities);
        let override_caps =
            effective_network_override(&self.state_dir, id.as_str(), !manifest_network.is_empty())?;
        let (network, source) = match override_caps {
            Some(caps) => {
                let from_file = network_override_path(&self.state_dir, id.as_str()).exists();
                (
                    network_entries(&CapabilitySet::new(caps)),
                    if from_file { "override" } else { "default" },
                )
            }
            None => (manifest_network.clone(), "manifest"),
        };
        Ok(json!({
            "id": id.as_str(),
            "network": network,
            "manifest_network": manifest_network,
            "source": source,
        }))
    }

    /// Set/clear the root-owned network override for one agent and restart a
    /// running agent so the newly minted capability token takes effect.
    pub fn network_set(&mut self, id: &AgentId, network: &[String]) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let caps = parse_network_entries(network)?;
        let canonical: Vec<String> = caps.iter().filter_map(network_entry).collect();
        write_network_override(&self.state_dir, id.as_str(), &canonical)?;
        let was_running = self.processes.contains_key(id);
        let (restarted, restart_error) = self.restart_after_policy_change(id, &manifest);
        self.audit(
            "agent",
            "agent.network",
            json!({
                "id": id.as_str(),
                "network": canonical,
                "restarted": restarted,
                "restart_required": was_running && !restarted,
                "restart_error": restart_error,
            }),
        );
        Ok(json!({
            "id": id.as_str(),
            "network": canonical,
            "source": "override",
            "restarted": restarted,
            "restart_required": was_running && !restarted,
            "restart_error": restart_error,
        }))
    }

    pub fn settings_json(&self, id: &AgentId) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let editable = manifest.metadata.origin == Origin::Local;
        let dynamic = manifest.metadata.origin == Origin::Package
            && dynamic_tool_role(manifest.metadata.name.as_str()).is_some();
        let tools_editable = editable || dynamic;
        let default_model = self.agent_model_profile(id);
        let mut display = manifest.clone();
        if dynamic {
            let signed: Vec<String> = manifest
                .spec
                .capabilities
                .as_slice()
                .iter()
                .filter_map(|cap| match cap {
                    Capability::Tool { name } => Some(name.clone()),
                    _ => None,
                })
                .collect();
            let role = dynamic_tool_role(manifest.metadata.name.as_str()).expect("checked");
            let selected = read_regular_override(id);
            let effective = dynamic_tools_for(role, &signed, selected.as_deref());
            let mut caps: Vec<Capability> = manifest
                .spec
                .capabilities
                .as_slice()
                .iter()
                .filter(|cap| !matches!(cap, Capability::Tool { .. }))
                .cloned()
                .collect();
            for name in effective {
                let _ = &caps;
                caps.push(Capability::Tool { name });
            }
            display.spec.capabilities = CapabilitySet::new(caps);
        }
        Ok(json!({
            "id": id.as_str(),
            "editable": editable,
            "override_editable": !editable,
            "tools_editable": tools_editable,
            "running": self.processes.contains_key(id),
            "pinned": read_agent_pinned(id),
            "role_pinned": harnessos_toolhub::role_pinned(id.as_str()),
            "default_model": default_model,
            "available_models": self.allowed_model_profiles(id, &manifest),
            "manifest": display.to_json(),
        }))
    }

    /// Update a package/built-in agent through a root-owned operator override.
    /// The signed manifest remains the immutable trust base; validated field
    /// changes are stored in `state/agent-overrides/<id>.json` and applied on
    /// every manifest load/launch. Critical tools and identity are preserved.
    fn update_package_agent(
        &mut self,
        id: &AgentId,
        settings: &Value,
        manifest: &AgentManifest,
    ) -> Result<Value, String> {
        let object = settings
            .as_object()
            .ok_or_else(|| "settings must be a JSON object".to_string())?;
        let dynamic = dynamic_tool_role(id.as_str()).is_some()
            || dynamic_tool_role(manifest.metadata.name.as_str()).is_some();
        let mut merged = self
            .read_agent_override_settings(id)?
            .unwrap_or_else(|| json!({}));
        let merged_object = merged
            .as_object_mut()
            .ok_or_else(|| "agent override must be a JSON object".to_string())?;
        for key in ["tools", "pinned", "network"] {
            merged_object.remove(key);
        }
        for key in [
            "goal",
            "exposure",
            "lifecycle",
            "thinking",
            "model",
            "paths",
            "runtimes",
            "services",
            "schedule",
            "dependencies",
            "limits",
            "access",
            "window",
        ] {
            if let Some(value) = object.get(key) {
                merged_object.insert(key.to_string(), value.clone());
            }
        }
        // Validate the merged operator policy against the signed base.
        let catalog = gateway_model_catalog();
        let updated = crate::agent_forge::apply_local_settings(manifest, &merged, &catalog)?;
        let mut regular_tools = None;
        if dynamic && object.contains_key("tools") {
            let requested = object
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| "settings.tools must be an array".to_string())?;
            let mut regular: Vec<String> = Vec::new();
            for item in requested {
                let name = item
                    .as_str()
                    .ok_or_else(|| "tool names must be strings".to_string())?
                    .trim()
                    .to_string();
                if name.is_empty() || harnessos_toolhub::is_critical(&name) {
                    continue;
                }
                let name = harnessos_toolhub::canonicalize_grant(&name);
                if !harnessos_toolhub::valid_tool_grant(&name) {
                    return Err(format!("unknown regular tool '{name}'"));
                }
                if !regular.iter().any(|existing| existing == &name) {
                    regular.push(name);
                }
            }
            let path = tools_override_path(id);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("mkdir {}: {err}", parent.display()))?;
            }
            let body = serde_json::to_vec(&json!({"tools": regular}))
                .map_err(|err| format!("encode tools override: {err}"))?;
            fs::write(&path, body).map_err(|err| format!("write {}: {err}", path.display()))?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
                .map_err(|err| format!("chmod {}: {err}", path.display()))?;
            regular_tools = Some(regular);
        }
        let pinned_setting = parse_pinned_setting(settings)?;
        let pinned_stored = match pinned_setting.as_ref() {
            Some(value) => write_agent_pinned(id, value.as_deref())?,
            None => read_agent_pinned(id),
        };
        self.write_agent_override_settings(id, &merged)?;
        if object.contains_key("model") {
            if let Some(profile) = merged
                .get("model")
                .and_then(|model| model.get("profile"))
                .and_then(Value::as_str)
            {
                harnessos_llm_config::write_agent_default_profile(
                    &self.state_dir,
                    id.as_str(),
                    profile,
                )?;
            }
        }
        let was_running = self.processes.contains_key(id);
        if was_running {
            self.stop_agent(id)?;
            self.start_agent(id, updated.clone())?;
        }
        self.audit(
            "agent",
            "agent.update",
            json!({
                "id": id.as_str(),
                "name": manifest.metadata.name,
                "digest": manifest.metadata.digest.to_string(),
                "restarted": was_running,
                "actor": "root",
                "override_editable": true,
                "override": merged,
                "regular_tools": regular_tools,
                "pinned": pinned_stored,
            }),
        );
        Ok(json!({
            "id": id.as_str(),
            "restarted": was_running,
            "override_editable": true,
            "override": merged,
            "regular_tools": regular_tools,
            "pinned": read_agent_pinned(id),
        }))
    }

    /// Set (or clear) the per-agent pinned tool visibility list. Does not
    /// alter capabilities: pinned tools outside the agent's capability are
    /// ignored with a tool.scope invalid event by agentd.
    pub fn set_agent_pinned(
        &mut self,
        id: &AgentId,
        pinned: Option<Vec<String>>,
    ) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let normalized = match pinned {
            Some(items) => Some(normalize_pinned_items(&items)?),
            None => None,
        };
        let stored = write_agent_pinned(id, normalized.as_deref())?;
        let restarted = self.processes.contains_key(id);
        if restarted {
            self.stop_agent(id)?;
            self.start_agent(id, manifest.clone())?;
        }
        self.audit(
            "agent",
            "agent.pin",
            json!({
                "id": id.as_str(),
                "pinned": stored,
                "restarted": restarted,
            }),
        );
        Ok(json!({
            "id": id.as_str(),
            "pinned": stored,
            "restarted": restarted,
        }))
    }

    /// Update a local T3 agent from the operator UI. The manifest is rebuilt
    /// with the existing identity, re-signed locally, installed and (when it
    /// was running) restarted. Package/built-in manifests are immutable.
    pub fn update_local_agent(&mut self, id: &AgentId, settings: &Value) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        if manifest.metadata.origin != Origin::Local {
            if dynamic_tool_role(id.as_str()).is_none()
                && dynamic_tool_role(manifest.metadata.name.as_str()).is_none()
            {
                return Err("only local T3 agents can be edited from the UI".to_string());
            }
            return self.update_package_agent(id, settings, &manifest);
        }
        let model_setting_changed = settings.get("model").is_some();
        let pinned_setting = parse_pinned_setting(settings)?;
        let mut updated = crate::agent_forge::apply_local_settings(
            &manifest,
            settings,
            &gateway_model_catalog(),
        )?;
        if id == &self.default_agent && updated.spec.exposure != Exposure::User {
            return Err("the default agent must keep exposure=user".to_string());
        }
        let parent = self
            .registry
            .get(id)
            .and_then(|record| record.acb.parent.clone());
        if let Some(parent) = &parent {
            let parent_record = self
                .registry
                .get(parent)
                .ok_or_else(|| format!("parent {parent} is not registered"))?;
            let parent_caps = caps_with_developer_grants(
                &self.state_dir,
                parent.as_str(),
                &caps_with_effective_network(
                    &self.state_dir,
                    parent.as_str(),
                    &parent_record.acb.caps,
                )?,
            )?;
            if !updated.spec.capabilities.is_subset_of(&parent_caps) {
                return Err("updated capabilities exceed the parent agent capabilities".to_string());
            }
        }
        self.sign_local(&mut updated)?;
        let digest = updated.metadata.digest.to_string();
        if model_setting_changed {
            if let Some(profile) = updated.spec.model.profile.as_deref() {
                harnessos_llm_config::write_agent_default_profile(
                    &self.state_dir,
                    id.as_str(),
                    profile,
                )?;
            }
        }
        let was_running = self.processes.contains_key(id);
        let name = updated.metadata.name.clone();
        self.install_manifest(updated.clone())?;
        if let Some(value) = pinned_setting.as_ref() {
            let _ = write_agent_pinned(id, value.as_deref())?;
        }
        if was_running {
            if id == &self.default_agent {
                self.restart()?;
            } else {
                let old = self.registry.get(id).cloned();
                let record = old.ok_or_else(|| format!("agent {id} is not registered"))?;
                let parent = record.acb.parent.clone();
                self.stop_agent(id)?;
                let next_generation = record.acb.generation.get().saturating_add(1);
                let trace = harnessos_agent_core::TraceId::parse(format!(
                    "t-{}-{next_generation}",
                    id.as_str()
                ))
                .map_err(|err| err.to_string())?;
                let mut acb = updated
                    .to_acb(id.clone(), record.acb.context.clone(), trace)
                    .map_err(|err| err.to_string())?;
                acb.parent = parent.clone();
                acb.generation = harnessos_agent_core::Generation::new(next_generation);
                acb.restart = updated.spec.restart;
                if let Some(parent) = &parent {
                    self.add_spawn_grant(parent, &updated.metadata.digest, &name, "update");
                }
                self.registry.upsert(AgentRecord::new(acb.clone()))?;
                let allowed_tools = allowed_tools_for(&updated);
                let socket = agent_socket_path(id);
                let state_dir = agent_state_dir_path(id);
                let binary = self
                    .binary
                    .clone()
                    .ok_or_else(|| "agentd binary missing".to_string())?;
                let role_label = if parent.is_some() { "worker" } else { "user" };
                self.launch(
                    &binary,
                    acb,
                    updated.clone(),
                    role_label,
                    allowed_tools,
                    &socket,
                    &state_dir,
                    false,
                )?;
            }
        }
        self.audit(
            "agent",
            "agent.update",
            json!({
                "id": id.as_str(),
                "name": name,
                "digest": digest,
                "restarted": was_running,
                "actor": "root",
                "pinned": read_agent_pinned(id),
            }),
        );
        Ok(json!({
            "id": id.as_str(),
            "name": name,
            "digest": digest,
            "restarted": was_running,
            "pinned": read_agent_pinned(id),
        }))
    }

    /// Root-launched agent: no parent, no capability borrow, stable id.
    pub fn spawn_top_level(&mut self, name: &str) -> Result<AgentId, String> {
        let manifest = self.resolve_installed(name)?;
        let id = AgentId::parse(format!("a-{}", manifest.metadata.name))
            .map_err(|err| err.to_string())?;
        if self.processes.contains_key(&id) {
            return Err(format!("agent {id} is already running; use agent.call"));
        }
        let generation = self
            .registry
            .get(&id)
            .map(|record| record.acb.generation.get().saturating_add(1))
            .unwrap_or(1);
        let context = harnessos_agent_core::ContextId::parse(format!("ctx-{id}"))
            .map_err(|err| err.to_string())?;
        let trace = harnessos_agent_core::TraceId::parse(format!("t-{id}-{generation}"))
            .map_err(|err| err.to_string())?;
        let mut acb = manifest
            .to_acb(id.clone(), context, trace)
            .map_err(|err| err.to_string())?;
        acb.parent = None;
        acb.generation = harnessos_agent_core::Generation::new(generation);
        acb.restart = manifest.spec.restart;
        self.registry.upsert(AgentRecord::new(acb))?;
        let allowed_tools = allowed_tools_for(&manifest);
        let socket = agent_socket_path(&id);
        let state_dir = agent_state_dir_path(&id);
        let binary = self
            .binary
            .clone()
            .ok_or_else(|| "agentd binary missing".to_string())?;
        let acb = self
            .registry
            .get(&id)
            .cloned()
            .ok_or_else(|| "agent record missing after upsert".to_string())?
            .acb;
        self.launch(
            &binary,
            acb,
            manifest,
            "user",
            allowed_tools,
            &socket,
            &state_dir,
            false,
        )?;
        self.audit(
            "agent",
            "agent.spawn",
            json!({"id": id.as_str(), "parent": Value::Null, "actor": "root"}),
        );
        Ok(id)
    }

    /// Install the built-in T2 app-manager manifest once (idempotent). The
    /// manifest is signed offline with the release key and verified on load.
    pub fn ensure_system_manifests(&mut self) -> Result<(), String> {
        let manager = match builtin_manifest_from_image("app-manager")? {
            Some(manifest) => manifest,
            None => {
                let worker = worker_coder_manifest().map_err(|err| err.to_string())?;
                app_manager_manifest(&worker).map_err(|err| err.to_string())?
            }
        };
        let id = AgentId::parse("a-app-manager").map_err(|err| err.to_string())?;
        match self.load_installed(&id)? {
            Some(existing) if existing.metadata.digest == manager.metadata.digest => Ok(()),
            _ => {
                self.install_manifest(manager)?;
                crate::say_err(format_args!(
                    "harnessd: installed built-in app-manager (T2)\n"
                ));
                Ok(())
            }
        }
    }

    /// Dry-run a draft for the app-manager: compile and validate without
    /// signing or installing. Returns the same summary as app.verify.
    pub fn verify_draft(&self, caller: &AgentId, draft: &Value) -> Result<Value, String> {
        let parent = self
            .processes
            .get(caller)
            .map(|process| process.manifest.clone())
            .or(self.manifest_for(caller)?)
            .ok_or_else(|| format!("caller {caller} manifest is not available"))?;
        let effective_caps = caps_with_developer_grants(
            &self.state_dir,
            caller.as_str(),
            &caps_with_effective_network(
                &self.state_dir,
                caller.as_str(),
                &parent.spec.capabilities,
            )?,
        )?;
        let compiled = crate::agent_forge::compile(
            draft,
            &crate::agent_forge::Principal::Agent {
                id: caller,
                caps: &effective_caps,
            },
            Some(&parent),
            &gateway_model_catalog(),
        )?;
        Ok(manifest_summary(&compiled.manifest))
    }

    pub fn verify_draft_root(&self, draft: &Value) -> Result<Value, String> {
        let compiled = crate::agent_forge::compile(
            draft,
            &crate::agent_forge::Principal::Root,
            None,
            &gateway_model_catalog(),
        )?;
        Ok(manifest_summary(&compiled.manifest))
    }

    pub fn verify_installed(&self, id: &AgentId) -> Result<Value, String> {
        let manifest = self
            .load_installed(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        Ok(manifest_summary(&manifest))
    }

    fn ensure_dependencies(&mut self, manifest: &AgentManifest) -> Result<(), String> {
        let mut visiting = BTreeSet::new();
        visiting.insert(manifest.metadata.name.clone());
        self.ensure_dependencies_inner(manifest, &mut visiting)
    }

    fn ensure_dependencies_inner(
        &mut self,
        manifest: &AgentManifest,
        visiting: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        for dependency in &manifest.spec.dependencies {
            match dependency.kind {
                PackageKind::Agent => {
                    let id = AgentId::parse(format!("a-{}", dependency.name))
                        .map_err(|err| err.to_string())?;
                    let installed = self.load_installed(&id)?;
                    let satisfied = match &installed {
                        Some(current) => version_satisfies(
                            dependency.version.as_deref(),
                            &current.metadata.version,
                        )?,
                        None => false,
                    };
                    if satisfied {
                        continue;
                    }
                    if !visiting.insert(dependency.name.clone()) {
                        return Err(format!(
                            "dependency cycle detected at agent '{}'",
                            dependency.name
                        ));
                    }
                    let path = package_path_for_name(&dependency.name)
                        .map_err(|err| format!("dependency '{}': {err}", dependency.name))?;
                    let (dep_manifest, _) = self.verify_oci_trusted(&path)?;
                    if !version_satisfies(
                        dependency.version.as_deref(),
                        &dep_manifest.metadata.version,
                    )? {
                        return Err(format!(
                            "dependency '{}' version {} does not match required {}",
                            dependency.name,
                            dep_manifest.metadata.version,
                            dependency.version.as_deref().unwrap_or("*")
                        ));
                    }
                    self.ensure_dependencies_inner(&dep_manifest, visiting)?;
                    if installed.is_some() {
                        self.update_oci(&path.to_string_lossy())?;
                    } else {
                        self.install_oci(&path.to_string_lossy())?;
                    }
                    visiting.remove(&dependency.name);
                }
                PackageKind::Tool => {
                    ensure_installed_dependency(
                        "tool",
                        &dependency.name,
                        dependency.version.as_deref(),
                        &tool_dependency_versions(&dependency.name),
                    )?;
                }
                PackageKind::Runtime => {
                    ensure_installed_dependency(
                        "runtime",
                        &dependency.name,
                        dependency.version.as_deref(),
                        &runtime_dependency_versions(&dependency.name),
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Installed agents that currently require this runtime name/version.
    pub fn runtime_users(&self, name: &str, version: &str) -> Vec<String> {
        self.all_installed_manifests()
            .into_iter()
            .filter(|(_, manifest)| {
                manifest.spec.runtimes.iter().any(|runtime| {
                    runtime.name == name
                        && runtime
                            .version
                            .as_deref()
                            .map(|req| {
                                req == version
                                    || VersionReq::parse(req)
                                        .map(|r| r.matches(version))
                                        .unwrap_or(false)
                            })
                            .unwrap_or(true)
                }) || manifest.spec.dependencies.iter().any(|dep| {
                    dep.kind == PackageKind::Runtime
                        && dep.name == name
                        && dep
                            .version
                            .as_deref()
                            .map(|req| {
                                VersionReq::parse(req)
                                    .map(|r| r.matches(version))
                                    .unwrap_or(false)
                            })
                            .unwrap_or(true)
                })
            })
            .map(|(id, _)| id)
            .collect()
    }

    /// Installed agents that depend on an agent package by name.
    pub fn agent_dependents(&self, name: &str) -> Vec<String> {
        self.all_installed_manifests()
            .into_iter()
            .filter(|(id, manifest)| {
                id != &format!("a-{name}")
                    && manifest
                        .spec
                        .dependencies
                        .iter()
                        .any(|dep| dep.kind == PackageKind::Agent && dep.name == name)
            })
            .map(|(id, _)| id)
            .collect()
    }

    fn all_installed_manifests(&self) -> Vec<(String, AgentManifest)> {
        let mut ids: Vec<AgentId> = vec![self.default_agent.clone()];
        if let Ok(app_manager) = AgentId::parse("a-app-manager") {
            ids.push(app_manager);
        }
        if let Ok(entries) = fs::read_dir(&self.catalog_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                    if let Ok(id) = AgentId::parse(stem) {
                        ids.push(id);
                    }
                }
            }
        }
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| {
                let manifest = self.manifest_for(&id).ok().flatten()?;
                Some((id.as_str().to_string(), manifest))
            })
            .collect()
    }

    fn verify_oci_trusted(&self, path: &Path) -> Result<(AgentManifest, VerifiedPackage), String> {
        let trust = TrustStore::default_store();
        let verified = verify_package(PackageKind::Agent, path, &trust)
            .map_err(|err| format!("package verify [{}]: {err}", err.code()))?;
        let key = trust
            .public_key(PackageKind::Agent, &verified.key_id)
            .map_err(|err| format!("trust key: {err}"))?;
        let manifest =
            harnessos_oci::verify(path, &key).map_err(|err| format!("package verify: {err}"))?;
        Ok((manifest, verified))
    }

    fn verify_oci_path(&self, path: &Path) -> Result<Value, String> {
        let (manifest, verified) = self.verify_oci_trusted(path)?;
        let mut value = manifest_summary(&manifest);
        value["kind"] = json!("agent");
        value["key_id"] = json!(verified.key_id);
        value["verified_digest"] = json!(verified.digest);
        value["trust"] = json!("verified");
        Ok(value)
    }

    pub fn verify_oci_package(&self, path: &str) -> Result<Value, String> {
        let path = ensure_agent_work_path(path)?;
        self.verify_oci_path(&path)
    }

    pub fn verify_package_name(&self, name: &str) -> Result<Value, String> {
        let path = package_path_for_name(name)?;
        let mut value = self.verify_oci_path(&path)?;
        value["format"] = json!("oci");
        value["file"] = json!(path
            .file_name()
            .map(|name| name.to_string_lossy().to_string()));
        Ok(value)
    }

    fn verify_local_bundle(&self, dir: &Path) -> Result<AgentManifest, String> {
        let bundle_path = dir.join("bundle.json");
        let sig_path = dir.join("bundle.sig");
        let bytes = fs::read(&bundle_path)
            .map_err(|err| format!("read {}: {err}", bundle_path.display()))?;
        let signature = fs::read_to_string(&sig_path)
            .map_err(|err| format!("read {}: {err}", sig_path.display()))?;
        let public = self
            .local_public_key()
            .ok_or_else(|| "local agent signer is unavailable".to_string())?;
        verify_bundle_signature(public, &bytes, &signature)?;
        let bundle: Value =
            serde_json::from_slice(&bytes).map_err(|err| format!("parse bundle: {err}"))?;
        if bundle.get("format").and_then(Value::as_str) != Some("harness-app-bundle/1") {
            return Err("unsupported app bundle format".to_string());
        }
        let manifest_path = dir.join("manifest.json");
        let manifest_value: Value = serde_json::from_slice(
            &fs::read(&manifest_path).map_err(|err| format!("read manifest: {err}"))?,
        )
        .map_err(|err| format!("parse manifest: {err}"))?;
        let manifest = AgentManifest::from_json(&manifest_value).map_err(|err| err.to_string())?;
        if manifest.metadata.origin != Origin::Local || manifest.spec.trust != TrustTier::T3 {
            return Err("local bundle must contain a local T3 manifest".to_string());
        }
        if bundle.get("manifest_digest").and_then(Value::as_str)
            != Some(manifest.metadata.digest.as_str())
        {
            return Err("bundle manifest digest mismatch".to_string());
        }
        let files = bundle
            .get("files")
            .and_then(Value::as_object)
            .ok_or_else(|| "bundle has no file map".to_string())?;
        for (rel, digest) in files {
            if rel.starts_with('/') || rel.split('/').any(|part| part == ".." || part == ".") {
                return Err(format!("unsafe path in bundle: {rel}"));
            }
            let path = dir.join(rel);
            let actual = file_sha256(&path)?;
            if digest.as_str() != Some(actual.as_str()) {
                return Err(format!("bundle file digest mismatch: {rel}"));
            }
        }
        Ok(manifest)
    }

    pub fn verify_package(&self, path: &str) -> Result<Value, String> {
        let path = ensure_agent_work_path(path)?;
        if path.join("bundle.json").is_file() {
            let manifest = self.verify_local_bundle(&path)?;
            let mut value = manifest_summary(&manifest);
            value["format"] = json!("local-bundle");
            return Ok(value);
        }
        if path.join("index.json").is_file() {
            let mut value = self.verify_oci_package(path.to_string_lossy().as_ref())?;
            value["format"] = json!("oci");
            return Ok(value);
        }
        Err("path is neither a local app bundle nor an OCI package".to_string())
    }

    pub fn package_catalog(&self) -> Result<Value, String> {
        let installed = self.catalog_json();
        let mut installed_rows = Vec::new();
        if let Some(array) = installed.as_array() {
            installed_rows = array.clone();
        }
        let trust = TrustStore::default_store();
        let mut packages = Vec::new();
        let dir = packages_dir();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if !valid_package_file_name(&file) {
                    continue;
                }
                let path = entry.path();
                let path_is_dir = entry.file_type().map(|ty| ty.is_dir()).unwrap_or(false);
                if !path_is_dir {
                    continue;
                }
                let meta = match entry.metadata() {
                    Ok(meta) if meta.is_dir() => meta,
                    _ => continue,
                };
                let bytes = directory_size(&path);
                let updated_ms = meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|delta| delta.as_millis() as u64)
                    .unwrap_or(0);
                let base = file.trim_end_matches(".oci").to_string();
                let mut entry = json!({
                    "file": file,
                    "name": base,
                    "agent": base,
                    "bytes": bytes,
                    "updated_ms": updated_ms,
                });
                match self.verify_oci_trusted(&path) {
                    Ok((manifest, verified)) => {
                        let mut value = package_entry(&manifest);
                        value["file"] = json!(file);
                        value["bytes"] = json!(bytes);
                        value["updated_ms"] = json!(updated_ms);
                        value["key_id"] = json!(verified.key_id);
                        value["verified_digest"] = json!(verified.digest);
                        value["trust"] = json!("verified");
                        let installed_row = installed_rows.iter().find(|row| {
                            row.get("name").and_then(Value::as_str)
                                == Some(manifest.metadata.name.as_str())
                        });
                        value["installed"] = json!(installed_row.is_some());
                        if let Some(row) = installed_row {
                            let installed_version =
                                row.get("version").and_then(Value::as_str).unwrap_or("");
                            let installed_digest =
                                row.get("digest").and_then(Value::as_str).unwrap_or("");
                            value["installed_version"] = json!(installed_version);
                            value["installed_digest"] = json!(installed_digest);
                            let cmp = version_cmp(&manifest.metadata.version, installed_version);
                            value["update_available"] = json!(
                                cmp == std::cmp::Ordering::Greater
                                    || (cmp == std::cmp::Ordering::Equal
                                        && installed_digest != manifest.metadata.digest.as_str())
                            );
                        } else {
                            value["installed_version"] = Value::Null;
                            value["installed_digest"] = Value::Null;
                            value["update_available"] = json!(false);
                        }
                        entry = value;
                    }
                    Err(err) => {
                        entry["valid"] = json!(false);
                        entry["error"] = json!(err);
                        entry["trust"] = json!("denied");
                    }
                }
                packages.push(entry);
            }
        }
        packages.sort_by(|left, right| {
            left.get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .cmp(right.get("name").and_then(Value::as_str).unwrap_or(""))
        });
        let updates: Vec<Value> = packages
            .iter()
            .filter(|entry| entry.get("update_available").and_then(Value::as_bool) == Some(true))
            .cloned()
            .collect();
        let trust_keys: Vec<String> = TrustStore::default_store()
            .list()
            .into_iter()
            .filter_map(|row| row["key_id"].as_str().map(ToString::to_string))
            .collect();
        Ok(json!({
            "installed": installed_rows,
            "packages": packages,
            "updates": updates,
            "package_dir": dir.to_string_lossy(),
            "trust": trust.status(),
            "trust_keys": trust_keys,
        }))
    }

    pub fn search_packages(&self, query: &str) -> Result<Value, String> {
        let catalog = self.package_catalog()?;
        let needle = query.trim().to_ascii_lowercase();
        let mut filtered = Vec::new();
        if let Some(packages) = catalog.get("packages").and_then(Value::as_array) {
            for package in packages {
                let haystack = format!(
                    "{} {} {} {}",
                    package.get("name").and_then(Value::as_str).unwrap_or(""),
                    package.get("version").and_then(Value::as_str).unwrap_or(""),
                    package.get("vendor").and_then(Value::as_str).unwrap_or(""),
                    package
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                )
                .to_ascii_lowercase();
                if needle.is_empty() || haystack.contains(&needle) {
                    filtered.push(package.clone());
                }
            }
        }
        Ok(json!({"query": query, "packages": filtered}))
    }

    pub fn check_updates(&self) -> Result<Value, String> {
        let catalog = self.package_catalog()?;
        Ok(json!({"updates": catalog.get("updates").cloned().unwrap_or_else(|| json!([]))}))
    }

    pub fn show_package(&self, query: &str) -> Result<Value, String> {
        let catalog = self.package_catalog()?;
        let id = query.strip_prefix("a-").unwrap_or(query);
        let mut installed = Value::Null;
        if let Some(rows) = catalog.get("installed").and_then(Value::as_array) {
            if let Some(row) = rows.iter().find(|row| {
                row.get("name").and_then(Value::as_str) == Some(id)
                    || row.get("id").and_then(Value::as_str) == Some(query)
            }) {
                installed = row.clone();
            }
        }
        let mut package = Value::Null;
        if let Some(rows) = catalog.get("packages").and_then(Value::as_array) {
            if let Some(row) = rows.iter().find(|row| {
                row.get("name").and_then(Value::as_str) == Some(id)
                    || row.get("file").and_then(Value::as_str) == Some(query)
            }) {
                package = row.clone();
            }
        }
        if installed.is_null() && package.is_null() {
            return Err(format!("package or app '{query}' was not found"));
        }
        Ok(json!({"query": query, "installed": installed, "package": package}))
    }

    fn write_app_bundle(
        &mut self,
        manifest: &AgentManifest,
        out: &Path,
        rootfs: Option<&Path>,
    ) -> Result<Value, String> {
        let signer = self
            .local_signer
            .as_ref()
            .ok_or_else(|| "local agent signer is unavailable".to_string())?;
        if out.exists() {
            fs::remove_dir_all(out).map_err(|err| format!("remove {}: {err}", out.display()))?;
        }
        fs::create_dir_all(out.join("rootfs"))
            .map_err(|err| format!("create {}: {err}", out.display()))?;
        let manifest_bytes = serde_json::to_vec_pretty(&manifest.to_json())
            .map_err(|err| format!("serialize manifest: {err}"))?;
        fs::write(out.join("manifest.json"), &manifest_bytes)
            .map_err(|err| format!("write manifest: {err}"))?;
        if let Some(src) = rootfs {
            copy_tree_checked(src, &out.join("rootfs"))?;
        } else {
            let installed = self
                .state_dir
                .join("apps")
                .join("rootfs")
                .join(format!("a-{}", manifest.metadata.name));
            let oci_installed = self
                .state_dir
                .join("oci")
                .join("rootfs")
                .join(format!("a-{}", manifest.metadata.name));
            if installed.is_dir() {
                copy_tree_checked(&installed, &out.join("rootfs"))?;
            } else if oci_installed.is_dir() {
                copy_tree_checked(&oci_installed, &out.join("rootfs"))?;
            }
        }
        let mut files = BTreeMap::new();
        files.insert(
            "manifest.json".to_string(),
            file_sha256(&out.join("manifest.json"))?,
        );
        collect_bundle_files(out, &out.join("rootfs"), &mut files)?;
        let bundle = json!({
            "format": "harness-app-bundle/1",
            "id": format!("a-{}", manifest.metadata.name),
            "name": manifest.metadata.name,
            "version": manifest.metadata.version,
            "manifest_digest": manifest.metadata.digest.to_string(),
            "created_ms": now_unix_ms(),
            "files": files,
        });
        let bytes = serde_json::to_vec_pretty(&bundle).map_err(|err| err.to_string())?;
        fs::write(out.join("bundle.json"), &bytes)
            .map_err(|err| format!("write bundle.json: {err}"))?;
        fs::write(out.join("bundle.sig"), format!("{}\n", signer.sign(&bytes)))
            .map_err(|err| format!("write bundle.sig: {err}"))?;
        Ok(json!({
            "format": "local",
            "out": out.to_string_lossy(),
            "manifest_digest": manifest.metadata.digest.to_string(),
            "files": bundle["files"],
        }))
    }

    fn write_portable_staging(
        &self,
        manifest: &AgentManifest,
        out: &Path,
    ) -> Result<Value, String> {
        if out.exists() {
            fs::remove_dir_all(out).map_err(|err| format!("remove {}: {err}", out.display()))?;
        }
        fs::create_dir_all(out.join("rootfs"))
            .map_err(|err| format!("create {}: {err}", out.display()))?;
        let mut unsigned = manifest.to_json();
        if let Some(object) = unsigned.as_object_mut() {
            object.remove("signature");
        }
        let unsigned_bytes = serde_json::to_vec_pretty(&unsigned)
            .map_err(|err| format!("serialize manifest: {err}"))?;
        fs::write(out.join("manifest.json"), &unsigned_bytes)
            .map_err(|err| format!("write manifest: {err}"))?;
        if manifest.signature.is_some() {
            fs::write(
                out.join("manifest.signed.json"),
                serde_json::to_vec_pretty(&manifest.to_json()).map_err(|err| err.to_string())?,
            )
            .map_err(|err| format!("write signed manifest: {err}"))?;
        }
        let installed = self
            .state_dir
            .join("apps")
            .join("rootfs")
            .join(format!("a-{}", manifest.metadata.name));
        let oci_installed = self
            .state_dir
            .join("oci")
            .join("rootfs")
            .join(format!("a-{}", manifest.metadata.name));
        if installed.is_dir() {
            copy_tree_checked(&installed, &out.join("rootfs"))?;
        } else if oci_installed.is_dir() {
            copy_tree_checked(&oci_installed, &out.join("rootfs"))?;
        }
        let readme = "Portable app staging.\n\n1. Sign manifest.json with the offline release seed:\n   harnessctl manifest sign manifest.json --seed <hex>\n2. Build the package (same seed):\n   harnessctl agent package manifest.json rootfs <out-oci> --seed <hex>\n3. Install:\n   harnessctl agent install oci:<out-oci>\n\nFor a local (same-OS) bundle use app.pack format=local.\n";
        fs::write(out.join("README.txt"), readme).map_err(|err| format!("write README: {err}"))?;
        Ok(json!({
            "format": "portable",
            "out": out.to_string_lossy(),
            "manifest_digest": manifest.metadata.digest.to_string(),
            "note": "unsigned staging; sign offline with the release seed",
        }))
    }

    pub fn pack_app(
        &mut self,
        id: &AgentId,
        format: &str,
        out: Option<&str>,
        rootfs: Option<&str>,
    ) -> Result<Value, String> {
        let manifest = self
            .load_installed(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        let rootfs_path = match rootfs {
            Some(value) => Some(ensure_agent_work_path(value)?),
            None => None,
        };
        let out_was_default = out.is_none();
        let default_out = format!(
            "/work/apps/{}-{}",
            manifest.metadata.name, manifest.metadata.version
        );
        let out = match out {
            Some(value) => value.to_string(),
            None => default_out,
        };
        match format {
            "local" => {
                if manifest.metadata.origin != Origin::Local || manifest.spec.trust != TrustTier::T3
                {
                    return Err(
                        "local pack requires a local T3 app; use format=portable for T2 packages"
                            .to_string(),
                    );
                }
                let out = ensure_apps_out_path(&out)?;
                self.write_app_bundle(&manifest, &out, rootfs_path.as_deref())
            }
            "portable" => {
                let portable_out = match out_was_default {
                    true => format!("{out}-portable"),
                    false => out,
                };
                let out = ensure_apps_out_path(&portable_out)?;
                self.write_portable_staging(&manifest, &out)
            }
            other => Err(format!(
                "unsupported pack format '{other}' (local|portable)"
            )),
        }
    }

    fn save_local_history(&self, manifest: &AgentManifest) -> Result<(), String> {
        let id = format!("a-{}", manifest.metadata.name);
        let base = self.state_dir.join("apps").join("history").join(&id);
        let stamp = harnessos_observability::now_unix_nano();
        let dir = base.join(stamp.to_string());
        fs::create_dir_all(&dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
        fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest.to_json()).map_err(|err| err.to_string())?,
        )
        .map_err(|err| format!("write history manifest: {err}"))?;
        let rootfs = self.state_dir.join("apps").join("rootfs").join(id.as_str());
        if rootfs.is_dir() {
            copy_tree_checked(&rootfs, &dir.join("rootfs"))?;
        }
        Ok(())
    }

    fn install_local_manifest(
        &mut self,
        manifest: AgentManifest,
        rootfs_src: Option<&Path>,
        history: bool,
    ) -> Result<AgentId, String> {
        let id = AgentId::parse(format!("a-{}", manifest.metadata.name))
            .map_err(|err| err.to_string())?;
        if history {
            if let Some(existing) = self.load_installed(&id)? {
                self.save_local_history(&existing)?;
            }
        }
        if manifest.metadata.origin != Origin::Local || manifest.spec.trust != TrustTier::T3 {
            return Err("local install requires a local T3 manifest".to_string());
        }
        if id != self.default_agent && !self.catalog_dir.join(format!("{id}.json")).is_file() {
            self.ensure_local_quota(&manifest.metadata.name)?;
        }
        self.install_manifest(manifest)?;
        if let Some(src) = rootfs_src {
            let dst = self.state_dir.join("apps").join("rootfs").join(id.as_str());
            let staging = dst.with_extension("staging");
            let _ = fs::remove_dir_all(&staging);
            fs::create_dir_all(&staging)
                .map_err(|err| format!("create {}: {err}", staging.display()))?;
            copy_tree_checked(src, &staging)?;
            let _ = fs::remove_dir_all(&dst);
            fs::rename(&staging, &dst)
                .map_err(|err| format!("install rootfs {}: {err}", dst.display()))?;
        }
        Ok(id)
    }

    pub fn install_app(&mut self, path: &str, update: bool) -> Result<Value, String> {
        let path = ensure_agent_work_path(path)?;
        self.install_app_path(&path, update)
    }

    pub fn install_package(&mut self, name: &str, update: bool) -> Result<Value, String> {
        let path = package_path_for_name(name)?;
        self.install_app_path(&path, update)
    }

    pub fn install_request(
        &mut self,
        name: Option<&str>,
        path: Option<&str>,
        update: bool,
    ) -> Result<Value, String> {
        match (name, path) {
            (Some(name), None) => self.install_package(name, update),
            (None, Some(path)) => self.install_app(path, update),
            (Some(name), Some(_)) => {
                Err(format!("pass either name or path, not both (name={name})"))
            }
            (None, None) => Err("app install requires name or path".to_string()),
        }
    }

    fn install_app_path(&mut self, path: &Path, update: bool) -> Result<Value, String> {
        if path.join("bundle.json").is_file() {
            let manifest = self.verify_local_bundle(path)?;
            let id = AgentId::parse(format!("a-{}", manifest.metadata.name))
                .map_err(|err| err.to_string())?;
            let exists = self.load_installed(&id)?.is_some();
            if exists && !update {
                return Err(format!("app {id} is already installed; use app.update"));
            }
            if !exists && update {
                return Err(format!("app {id} is not installed; use app.install"));
            }
            let rootfs = path.join("rootfs");
            let digest = manifest.metadata.digest.to_string();
            let installed = self.install_local_manifest(manifest, Some(&rootfs), update)?;
            self.audit(
                "app",
                if update { "app.update" } else { "app.install" },
                json!({"id": installed.as_str(), "digest": digest, "format": "local"}),
            );
            let mut value = self.verify_installed(&installed)?;
            value["installed"] = json!(true);
            return Ok(value);
        }
        if path.join("index.json").is_file() {
            let (_manifest, verified) = self.verify_oci_trusted(path)?;
            let manifest = _manifest;
            self.ensure_dependencies(&manifest)?;
            let id = AgentId::parse(format!("a-{}", manifest.metadata.name))
                .map_err(|err| err.to_string())?;
            let exists = self.load_installed(&id)?.is_some();
            if exists && !update {
                return Err(format!("app {id} is already installed; use app.update"));
            }
            if !exists && update {
                return Err(format!("app {id} is not installed; use app.install"));
            }
            let path_text = path.to_string_lossy().to_string();
            let installed = if update {
                self.update_oci(&path_text)?
            } else {
                self.install_oci(&path_text)?
            };
            self.audit(
                "app",
                if update { "app.update" } else { "app.install" },
                json!({"id": installed.as_str(), "format": "oci"}),
            );
            self.audit(
                "package",
                if update {
                    "package.update"
                } else {
                    "package.install"
                },
                json!({
                    "kind": "agent",
                    "name": manifest.metadata.name,
                    "version": manifest.metadata.version,
                    "digest": manifest.metadata.digest.to_string(),
                    "key_id": verified.key_id,
                    "result": "installed",
                }),
            );
            let mut value = self.verify_installed(&installed)?;
            value["installed"] = json!(true);
            return Ok(value);
        }
        Err("path is neither a local app bundle nor an OCI package".to_string())
    }

    pub fn rollback_app(&mut self, id: &AgentId) -> Result<Value, String> {
        let oci_hist = self.state_dir.join("oci").join("history").join(id.as_str());
        let has_oci = fs::read_dir(&oci_hist)
            .map(|mut entries| {
                entries.any(|entry| {
                    entry
                        .ok()
                        .and_then(|entry| entry.path().extension().map(|ext| ext == "json"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        if has_oci {
            let new_id = self.rollback_oci(id)?;
            self.audit(
                "app",
                "app.rollback",
                json!({"id": new_id.as_str(), "format": "oci"}),
            );
            let mut value = self.verify_installed(&new_id)?;
            value["rolled_back"] = json!(true);
            return Ok(value);
        }
        let hist = self
            .state_dir
            .join("apps")
            .join("history")
            .join(id.as_str());
        let mut dirs: Vec<PathBuf> = fs::read_dir(&hist)
            .map_err(|_| format!("no previous version for {id}"))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect();
        dirs.sort();
        let dir = dirs
            .pop()
            .ok_or_else(|| format!("no previous version for {id}"))?;
        let manifest_path = dir.join("manifest.json");
        let value: Value = serde_json::from_slice(
            &fs::read(&manifest_path)
                .map_err(|err| format!("read {}: {err}", manifest_path.display()))?,
        )
        .map_err(|err| format!("parse history manifest: {err}"))?;
        let manifest = AgentManifest::from_json(&value).map_err(|err| err.to_string())?;
        let rootfs = dir.join("rootfs");
        let rootfs_src = rootfs.is_dir().then_some(rootfs.as_path());
        let new_id = self.install_local_manifest(manifest, rootfs_src, false)?;
        let _ = fs::remove_dir_all(&dir);
        self.audit(
            "app",
            "app.rollback",
            json!({"id": new_id.as_str(), "format": "local"}),
        );
        let mut summary = self.verify_installed(&new_id)?;
        summary["rolled_back"] = json!(true);
        Ok(summary)
    }

    pub fn remove_app(&mut self, id: &AgentId) -> Result<Value, String> {
        if id.as_str() == "a-assistant"
            || id.as_str() == "a-app-manager"
            || id == &self.default_agent
        {
            return Err(format!("app {id} is protected"));
        }
        let manifest = self
            .load_installed(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        if matches!(
            manifest.spec.kind,
            harnessos_agent_core::AgentKind::System | harnessos_agent_core::AgentKind::Guardian
        ) {
            return Err(format!(
                "system agent {id} cannot be removed with app.remove"
            ));
        }
        let dependents = self.agent_dependents(&manifest.metadata.name);
        if !dependents.is_empty() {
            return Err(format!(
                "agent {id} is required by {}; remove or update the dependents first",
                dependents.join(", ")
            ));
        }
        self.remove_agent(id)?;
        for path in [
            self.state_dir.join("apps").join("rootfs").join(id.as_str()),
            self.state_dir
                .join("apps")
                .join("history")
                .join(id.as_str()),
            self.state_dir.join("oci").join("rootfs").join(id.as_str()),
            self.state_dir
                .join("oci")
                .join("packages")
                .join(id.as_str()),
            self.state_dir.join("oci").join("history").join(id.as_str()),
        ] {
            let _ = fs::remove_dir_all(&path);
            let _ = fs::remove_file(&path);
        }
        self.audit("app", "app.remove", json!({"id": id.as_str()}));
        Ok(json!({"id": id.as_str(), "removed": true}))
    }

    pub fn promote_app(&mut self, id: &AgentId) -> Result<Value, String> {
        let manifest = self
            .load_installed(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        if manifest.metadata.origin != Origin::Local {
            return Err("only locally created (T3) apps can be promoted; T2 package exposure is fixed by its author".to_string());
        }
        let value = self.promote_local(id, "user")?;
        self.audit("app", "app.promote", json!({"id": id.as_str()}));
        Ok(value)
    }

    pub fn remove_agent(&mut self, id: &AgentId) -> Result<(), String> {
        // Built-in system agents ship with the OS: the assistant is the
        // out-of-box default chat agent and the app-manager owns the
        // ManageApps privilege. Neither can be uninstalled from the UI/API.
        if matches!(id.as_str(), "a-assistant" | "a-app-manager") {
            return Err(format!(
                "{id} is a built-in system agent and cannot be removed"
            ));
        }
        if id == &self.default_agent {
            return Err("cannot remove the default agent".to_string());
        }
        if self.processes.contains_key(id) {
            self.stop_agent(id)?;
        }
        let path = self.catalog_dir.join(format!("{id}.json"));
        if path.is_file() {
            fs::remove_file(&path).map_err(|err| format!("remove {}: {err}", path.display()))?;
        }
        if self.registry.get(id).is_some() {
            let _ = self.registry.transition(id, AgentState::Terminated);
        }
        self.audit("agent", "agent.remove", json!({"id": id.as_str()}));
        Ok(())
    }

    pub fn has_spawn_grant(&self, parent: &AgentId, digest: &Digest) -> bool {
        let now = now_ms();
        self.spawn_grants.iter().any(|grant| {
            &grant.parent == parent && &grant.digest == digest && grant.expires_ms > now
        })
    }

    pub(crate) fn add_spawn_grant(
        &mut self,
        parent: &AgentId,
        digest: &Digest,
        name: &str,
        approval: &str,
    ) {
        let now = now_ms();
        self.spawn_grants.retain(|grant| {
            !(grant.parent == *parent && grant.digest == *digest) && grant.expires_ms > now
        });
        self.spawn_grants.push(SpawnGrant {
            parent: parent.clone(),
            digest: digest.clone(),
            name: name.to_string(),
            granted_ms: now,
            expires_ms: now + SPAWN_GRANT_TTL_MS.min(MAX_SPAWN_GRANT_TTL_MS),
            approval: approval.to_string(),
        });
        self.save_spawn_grants();
    }

    pub fn spawn_grants_json(&self, parent: Option<&str>) -> Value {
        let now = now_ms();
        Value::Array(
            self.spawn_grants
                .iter()
                .filter(|grant| grant.expires_ms > now)
                .filter(|grant| parent.map(|id| grant.parent.as_str() == id).unwrap_or(true))
                .map(SpawnGrant::to_json)
                .collect(),
        )
    }

    pub fn revoke_spawn_grants(&mut self, parent: Option<&str>, digest: Option<&str>) -> usize {
        let before = self.spawn_grants.len();
        self.spawn_grants.retain(|grant| {
            let parent_matches = parent.map(|id| grant.parent.as_str() == id).unwrap_or(true);
            let digest_matches = digest
                .map(|value| grant.digest.as_str() == value)
                .unwrap_or(true);
            !(parent_matches && digest_matches)
        });
        let removed = before - self.spawn_grants.len();
        if removed > 0 {
            self.save_spawn_grants();
        }
        removed
    }

    fn save_spawn_grants(&self) {
        if self.state_dir.as_os_str().is_empty() {
            return;
        }
        let path = self.state_dir.join(SPAWN_GRANTS_FILE);
        let body = serde_json::to_vec_pretty(&self.spawn_grants_json(None))
            .unwrap_or_else(|_| b"[]".to_vec());
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, body).is_err() {
            return;
        }
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        let _ = fs::rename(&tmp, &path);
    }

    /// Start one agent from its manifest. The only agent-specific behaviour is
    /// the explicit U1 compat layer for the built-in assistant.
    fn start_agent(&mut self, id: &AgentId, manifest: AgentManifest) -> Result<(), String> {
        let Some(binary) = self.binary.clone() else {
            let _ = self
                .registry
                .set_error(id, format!("agentd binary missing: {AGENTD_BIN}"));
            return Err(format!("agentd binary missing: {AGENTD_BIN}"));
        };
        let socket = agent_socket_path(id);
        let state_dir = agent_state_dir_path(id);

        if is_builtin_assistant(id) {
            // Compat layer (U1): the built-in assistant keeps its legacy
            // identity and wire contract — role label `assistant` (agentd then
            // keeps the harness.toml tool allowlist instead of the manifest
            // subset), the `ctx-assistant`/`t-assistant` ACB fixup, a one-time
            // migration of the pre-P1.5 shared state, and the
            // `/run/harness/agent.sock` symlink. Every other agent uses the
            // generic path below.
            prepare_assistant_state(&self.state_dir, &state_dir)?;
            let record = prepare_assistant_record(&mut self.registry, &manifest)?;
            let allowed_tools = allowed_tools_for(&manifest);
            return self.launch(
                &binary,
                record.acb,
                manifest,
                "assistant",
                allowed_tools,
                &socket,
                &state_dir,
                true,
            );
        }

        let old = self.registry.get(id).cloned();
        let generation = old
            .as_ref()
            .map(|record| record.acb.generation.get().saturating_add(1))
            .unwrap_or(1);
        let context = old
            .as_ref()
            .map(|record| record.acb.context.clone())
            .unwrap_or_else(|| {
                harnessos_agent_core::ContextId::parse(format!("ctx-{id}")).unwrap_or_else(|_| {
                    harnessos_agent_core::ContextId::parse("ctx-default").unwrap()
                })
            });
        let trace = harnessos_agent_core::TraceId::parse(format!("t-{id}-{generation}"))
            .map_err(|err| err.to_string())?;
        let mut acb = manifest
            .to_acb(id.clone(), context, trace)
            .map_err(|err| err.to_string())?;
        acb.generation = harnessos_agent_core::Generation::new(generation);
        acb.restart = manifest.spec.restart;
        self.registry.upsert(AgentRecord::new(acb.clone()))?;
        let allowed_tools = allowed_tools_for(&manifest);
        self.launch(
            &binary,
            acb,
            manifest,
            "user",
            allowed_tools,
            &socket,
            &state_dir,
            true,
        )
    }

    fn load_installed(&self, id: &AgentId) -> Result<Option<AgentManifest>, String> {
        self.load_installed_str(id.as_str())
    }

    fn load_installed_str(&self, stem: &str) -> Result<Option<AgentManifest>, String> {
        let path = self.catalog_dir.join(format!("{stem}.json"));
        if !path.is_file() {
            return Ok(None);
        }
        let text =
            fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|err| format!("parse {}: {err}", path.display()))?;
        let manifest = AgentManifest::from_json(&value).map_err(|err| err.to_string())?;
        Ok(Some(manifest))
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(
        &mut self,
        binary: &Path,
        acb: AgentControlBlock,
        manifest: AgentManifest,
        role_label: &str,
        allowed_tools: Vec<String>,
        socket: &Path,
        state_dir: &Path,
        compat_symlink: bool,
    ) -> Result<(), String> {
        let id = acb.id.clone();
        let origin = manifest.metadata.origin;
        let trace_id = trace_id_for_agent(id.as_str());
        let mut spawn_span = self.obs.as_ref().map(|obs| {
            let mut attrs = serde_json::Map::new();
            attrs.insert("harness.agent.id".to_string(), json!(id.as_str()));
            attrs.insert("harness.agent.role".to_string(), json!(role_label));
            attrs.insert(
                "harness.agent.manifest".to_string(),
                json!(manifest.metadata.name),
            );
            obs.start(&trace_id, None, "agent.spawn", attrs)
        });
        let cgroup = self.cgroup_root.join(id.as_str());
        crate::say_err(format_args!(
            "agent launch: {} role={} cgroup={}\n",
            id,
            role_label,
            cgroup.display()
        ));
        create_cgroup(&cgroup)?;
        let cgroup_id = cgroup_inode(&cgroup)?;
        fs::create_dir_all(state_dir)
            .map_err(|err| format!("create {}: {err}", state_dir.display()))?;
        if let Some(parent) = socket.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o755))
                .map_err(|err| format!("chmod {}: {err}", parent.display()))?;
            set_owner(parent, AGENT_UID, AGENT_GID)?;
        }
        set_owner(state_dir, AGENT_UID, AGENT_GID)?;
        // The agent's default model comes only from its root-owned passport
        // setting. System bootstrap is applied before start by
        // `seed_agent_default_models`; newly installed agents fall back to
        // their signed factory profile once and persist it.
        let manifest_profile = manifest.spec.model.profile.clone().unwrap_or_default();
        let (profiles, _) = gateway_model_state();
        let model_profile = if manifest.spec.model.mode == ModelMode::None {
            String::new()
        } else {
            let selected = self.ensure_agent_default_profile(&id, &manifest)?;
            self.allowed_profile_value(&id, &manifest, &selected)?;
            selected
        };
        let allowed_profiles = if manifest.spec.model.mode == ModelMode::None {
            Vec::new()
        } else {
            let allowed = self.allowed_model_profiles(&id, &manifest);
            if allowed.is_empty() {
                let reason = format!("agent {id} has no installed model profile allowed by policy");
                let _ = self.registry.set_error(&id, reason.clone());
                return Err(reason);
            }
            allowed
        };
        // Remember the decision so status/UI can report the model the agent
        // actually uses by default, plus the full selectable set.
        self.model_resolutions.insert(
            id.clone(),
            json!({
                "agent": id.as_str(),
                "manifest_profile": manifest_profile,
                "profile": model_profile,
                "default_profile": model_profile,
                "source": if manifest.spec.model.mode == ModelMode::None { "none" } else { "agent_default" },
                "allowed_profiles": allowed_profiles,
                "known": profiles.contains_key(&model_profile),
                "kind": profiles.get(&model_profile).and_then(|p| p.get("kind")).cloned(),
                "model": profiles.get(&model_profile).and_then(|p| p.get("model")).cloned(),
                "data_egress": profiles
                    .get(&model_profile)
                    .and_then(|p| p.get("data_egress"))
                    .cloned(),
                "thinking": profiles.get(&model_profile).and_then(|p| p.get("thinking")).cloned(),
            }),
        );
        let mut token_acb = acb.clone();
        if manifest.spec.model.mode != ModelMode::None {
            token_acb.caps = caps_with_model_access(&acb.caps);
            self.audit(
                "model",
                "agent.model_profile",
                json!({
                    "id": id.as_str(),
                    "manifest_profile": manifest_profile,
                    "profile": model_profile,
                    "source": "agent_default",
                    "allowed_profiles": allowed_profiles,
                }),
            );
        }
        let token_path = write_agent_token(
            state_dir,
            &self.state_dir,
            &token_acb,
            &self.cap_key,
            origin,
        )?;
        self.registry.attach_cgroup(&id, cgroup_id)?;
        self.registry.transition(&id, AgentState::Admitted)?;
        self.registry.transition(&id, AgentState::Ready)?;

        let log_path = self.log_dir.join(format!("{id}.log"));
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .ok();
        let (stdout, stderr) = match log {
            Some(file) => match file.try_clone() {
                Ok(clone) => (Stdio::from(clone), Stdio::from(file)),
                Err(_) => (Stdio::null(), Stdio::null()),
            },
            None => (Stdio::null(), Stdio::null()),
        };
        let mut command = Command::new(binary);
        command
            .arg("--socket")
            .arg(socket)
            .arg("--state-dir")
            .arg(state_dir)
            .arg("--agent-id")
            .arg(id.as_str())
            .arg("--role")
            .arg(role_label);
        // An empty list means "no tools", not "the global harness.toml list":
        // only the built-in assistant inherits the global allowlist. Without
        // this, a manifest with zero Tool caps would silently receive every
        // enabled tool.
        if !allowed_tools.is_empty() || role_label != "assistant" {
            command.arg("--allowed-tools").arg(allowed_tools.join(","));
        }
        // SAFETY: the closure only calls async-signal-safe libc namespace
        // primitives in the forked child.
        unsafe {
            command.pre_exec(prepare_child);
        }
        let mut child = command
            .env("HARNESS_AGENT_ID", id.as_str())
            .env("HARNESS_AGENT_ROLE", role_label)
            .env("HARNESS_AGENT_CGROUP", &cgroup)
            .env("HARNESS_AGENT_STATE_DIR", state_dir)
            .env("HARNESS_OTEL_LOG", state_dir.join("otel.jsonl"))
            .env("HARNESS_AGENT_MODEL_PROFILE", model_profile.clone())
            .env("HARNESS_AGENT_GOAL", &manifest.spec.goal)
            .env("HARNESS_AGENT_NAME", &manifest.metadata.name)
            .env("HARNESS_AGENT_VERSION", &manifest.metadata.version)
            .env("HARNESS_AGENT_DESCRIPTION", &manifest.spec.goal)
            .env(
                "HARNESS_AGENT_THINKING",
                manifest
                    .spec
                    .thinking
                    .map(|value| if value { "enabled" } else { "disabled" })
                    .unwrap_or(""),
            )
            .env("HARNESSOS_AGENT_ID", id.as_str())
            .env("HARNESSOS_AUDIT_LOG", "ipc")
            .env("HARNESS_AGENT_TOKEN_FILE", &token_path)
            .env("HARNESS_AGENT_IPC", "/run/harness/ipc.sock")
            .env(
                "HARNESS_AGENT_ACCESS",
                manifest.spec.access.as_deref().unwrap_or(""),
            )
            .env("HARNESS_AGENT_DIGEST", manifest.metadata.digest.to_string())
            .env(
                "HARNESS_AGENT_PINNED_FILE",
                agent_state_dir_path(&id).join("pinned.json"),
            )
            .env(
                "HARNESS_AGENT_UI",
                if manifest.spec.ui.is_some() || manifest.spec.window.is_some() {
                    "1"
                } else {
                    ""
                },
            )
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .current_dir("/")
            .spawn()
            .map_err(|err| format!("spawn {role_label} {id}: {err}"))?;
        let pid = child.id();
        crate::say_err(format_args!("agent launch: {} spawned pid={}\n", id, pid));
        if let Err(err) = fs::write(cgroup.join("cgroup.procs"), pid.to_string()) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = self
                .registry
                .set_error(&id, format!("cgroup attach: {err}"));
            return Err(format!("cgroup attach: {err}"));
        }
        if let Err(err) = self.registry.attach_pid(&id, pid) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        if compat_symlink {
            let _ = fs::remove_file(COMPAT_SOCKET);
            std::os::unix::fs::symlink(socket, COMPAT_SOCKET)
                .map_err(|err| format!("compat socket: {err}"))?;
        }
        if let Err(err) = self.registry.transition(&id, AgentState::Running) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        self.processes.insert(
            id.clone(),
            AgentProcess {
                child,
                cgroup,
                socket: socket.to_path_buf(),
                state_dir: state_dir.to_path_buf(),
                manifest,
                role_label: role_label.to_string(),
                intentional_stop: false,
            },
        );
        if let Some(span) = spawn_span.take() {
            span.end_with([
                ("harness.agent.pid".to_string(), json!(pid)),
                ("harness.cgroup.id".to_string(), json!(cgroup_id)),
            ]);
        }
        self.audit(
            "agent",
            "agent.spawn",
            json!({"id": id.as_str(), "role": role_label, "pid": pid, "cgroup_id": cgroup_id}),
        );
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.intentional_stop = true;
        self.stop_agent(&self.default_agent.clone())
    }

    pub fn restart(&mut self) -> Result<(), String> {
        self.stop()?;
        self.intentional_stop = false;
        self.start()
    }

    /// Resolve an installed manifest by name (`xlsx-worker`), id
    /// (`a-xlsx-worker`) or digest (`sha256:…`). Built-in system agents
    /// (worker-coder, assistant, app-manager) have no catalog file and are
    /// always resolvable.
    pub fn resolve_installed(&self, name: &str) -> Result<AgentManifest, String> {
        if name == "worker-coder" {
            let manifest = if let Some(manifest) = builtin_manifest_from_image("worker-coder")? {
                manifest
            } else {
                worker_coder_manifest().map_err(|err| err.to_string())?
            };
            return self.apply_override_for_manifest(manifest);
        }
        if matches!(name, "assistant" | "a-assistant") {
            let manifest = if let Some(manifest) = builtin_manifest_from_image("assistant")? {
                manifest
            } else {
                let worker = worker_coder_manifest().map_err(|err| err.to_string())?;
                assistant_manifest(&worker).map_err(|err| err.to_string())?
            };
            return self.apply_override_for_manifest(manifest);
        }
        if matches!(name, "app-manager" | "a-app-manager") {
            let manifest = if let Some(manifest) = builtin_manifest_from_image("app-manager")? {
                manifest
            } else {
                let worker = worker_coder_manifest().map_err(|err| err.to_string())?;
                app_manager_manifest(&worker).map_err(|err| err.to_string())?
            };
            return self.apply_override_for_manifest(manifest);
        }
        if name.starts_with("sha256:") {
            if let Ok(entries) = fs::read_dir(&self.catalog_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                        continue;
                    }
                    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                        continue;
                    };
                    if let Some(manifest) = self.load_installed_str(stem)? {
                        if manifest.metadata.digest.as_str() == name {
                            return self.apply_override_for_manifest(manifest);
                        }
                    }
                }
            }
            return Err(format!("manifest '{name}' is not installed"));
        }
        let bare = name.strip_prefix("a-").unwrap_or(name);
        let manifest = self
            .load_installed_str(bare)?
            .or_else(|| self.load_installed_str(name).ok().flatten())
            .or_else(|| self.load_installed_str(&format!("a-{bare}")).ok().flatten())
            .ok_or_else(|| format!("manifest '{name}' is not installed"))?;
        self.apply_override_for_manifest(manifest)
    }

    fn apply_override_for_manifest(
        &self,
        manifest: AgentManifest,
    ) -> Result<AgentManifest, String> {
        let id = AgentId::parse(format!("a-{}", manifest.metadata.name))
            .map_err(|err| err.to_string())?;
        self.apply_agent_override(&id, &manifest)
    }

    fn agent_depth(&self, id: &AgentId) -> usize {
        let mut depth = 0usize;
        let mut current = id.clone();
        for _ in 0..16 {
            let Some(record) = self.registry.get(&current) else {
                break;
            };
            let Some(parent) = record.acb.parent.clone() else {
                break;
            };
            depth += 1;
            current = parent;
        }
        depth
    }

    pub fn spawn_manifest(
        &mut self,
        manifest: AgentManifest,
        parent: AgentId,
    ) -> Result<AgentId, String> {
        let parent_record = self
            .registry
            .get(&parent)
            .cloned()
            .ok_or_else(|| format!("parent {parent} is not registered"))?;
        let parent_caps = caps_with_developer_grants(
            &self.state_dir,
            parent.as_str(),
            &caps_with_effective_network(
                &self.state_dir,
                parent.as_str(),
                &parent_record.acb.caps,
            )?,
        )?;
        if !manifest.spec.capabilities.is_subset_of(&parent_caps) {
            return Err("child caps are not a subset of parent caps".to_string());
        }
        let spawn_ok = parent_record
            .acb
            .caps
            .as_slice()
            .iter()
            .any(|cap| match cap {
                Capability::Spawn { manifest_digest } => {
                    manifest_digest == &manifest.metadata.digest
                }
                _ => false,
            });
        // A 24h operator-approved spawn grant for the exact digest is an
        // alternative to a capability baked into the parent manifest. The
        // grant is issued only by agent.define after root approval.
        if !spawn_ok && !self.has_spawn_grant(&parent, &manifest.metadata.digest) {
            return Err(
                "parent lacks Cap::Spawn for manifest digest (no capability or active spawn grant)"
                    .to_string(),
            );
        }
        let child_count = self
            .registry
            .list()
            .iter()
            .filter(|record| record.acb.parent.as_ref() == Some(&parent))
            .count();
        let parent_manifest = self
            .manifest_for(&parent)?
            .ok_or_else(|| format!("parent {parent} manifest is not installed"))?;
        let max_children = parent_manifest.spec.orchestration.max_children;
        if child_count >= max_children as usize {
            return Err("parent max_children exceeded".to_string());
        }
        let depth = self.agent_depth(&parent);
        let max_depth = parent_manifest.spec.orchestration.max_depth as usize;
        if depth + 1 > max_depth {
            return Err(format!(
                "parent max_depth exceeded (depth {} > max {})",
                depth + 1,
                max_depth
            ));
        }
        let id = new_worker_id()?;
        let context = harnessos_agent_core::ContextId::parse(format!("ctx-{id}"))
            .map_err(|err| err.to_string())?;
        let trace = harnessos_agent_core::TraceId::parse(format!("t-{id}"))
            .map_err(|err| err.to_string())?;
        let mut acb = manifest
            .to_acb(id.clone(), context, trace)
            .map_err(|err| err.to_string())?;
        acb.parent = Some(parent);
        let socket = agent_socket_path(&id);
        let state_dir = agent_state_dir_path(&id);
        let allowed_tools = allowed_tools_for(&manifest);
        self.registry.insert(acb.clone())?;
        self.launch(
            self.binary
                .clone()
                .ok_or_else(|| "agentd binary missing".to_string())?
                .as_path(),
            acb,
            manifest,
            "worker",
            allowed_tools,
            &socket,
            &state_dir,
            false,
        )?;
        Ok(id)
    }

    /// Socket of a live agent process, for callers that must run the RPC
    /// *without* holding the manager lock (the main loop heartbeat and other
    /// control clients would otherwise stall for the whole LLM call).
    /// The RPC itself is `rpc_chat`.
    pub fn worker_socket(&self, id: &AgentId) -> Result<PathBuf, String> {
        self.processes
            .get(id)
            .map(|process| process.socket.clone())
            .ok_or_else(|| format!("unknown agent {id}"))
    }

    #[allow(dead_code)]
    pub fn approve(
        &self,
        agent_id: &AgentId,
        session: &str,
        allow: bool,
        state_digest: Option<&str>,
        scope: Option<&str>,
    ) -> Result<Value, String> {
        let socket = self.approve_socket(agent_id)?;
        Self::approve_at(&socket, session, allow, state_digest, scope)
    }

    /// Approval RPC on an already resolved socket.
    ///
    /// Callers must resolve the socket under a short manager lock and then drop
    /// it: the decision resumes the agent's ReAct loop, and that loop may call
    /// back into harnessd over IPC (`agent.define`, `agent.spawn`). Holding the
    /// manager lock across the RPC deadlocks the whole control plane.
    pub fn approve_at(
        socket: &Path,
        session: &str,
        allow: bool,
        state_digest: Option<&str>,
        scope: Option<&str>,
    ) -> Result<Value, String> {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "approve",
            "params": {"session": session, "allow": allow, "state_digest": state_digest, "scope": scope}
        });
        rpc_socket_indefinite(socket, &request)
    }

    /// Pending approval view for one agent/session (read-only polling for UI).
    pub fn pending_at(socket: &Path, session: Option<&str>) -> Result<Value, String> {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "pending",
            "params": {"session": session}
        });
        rpc_socket(socket, &request)
    }

    /// Socket used for approvals of `agent_id` (running process or compat).
    pub fn approve_socket_for(&self, agent_id: &AgentId) -> Result<PathBuf, String> {
        self.approve_socket(agent_id)
    }

    /// Deliver a user's answer to a blocked `ask_user` on an already resolved
    /// socket. The chat stream stays open while agentd waits for this file, so
    /// the call must not hold the manager lock (same rule as approvals).
    pub fn answer_at(socket: &Path, session: &str, answer: &str) -> Result<Value, String> {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "answer",
            "params": {"session": session, "answer": answer}
        });
        rpc_socket(socket, &request)
    }

    /// Socket used for answers of `agent_id` (running process or compat).
    pub fn answer_socket_for(&self, agent_id: &AgentId) -> Result<PathBuf, String> {
        self.approve_socket(agent_id)
    }

    /// Session grants in force for one agent (read-only, no decision).
    pub fn grants(&self, agent_id: &AgentId, session: Option<&str>) -> Result<Value, String> {
        let socket = self.approve_socket(agent_id)?;
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "grants",
            "params": {"session": session}
        });
        rpc_socket(&socket, &request)
    }

    /// Revoke session grants. `tool` selects one tool; `None` clears the
    /// whole session. agentd enforces the root/console principal already.
    pub fn revoke_grant(
        &self,
        agent_id: &AgentId,
        session: &str,
        tool: Option<&str>,
    ) -> Result<Value, String> {
        let socket = self.approve_socket(agent_id)?;
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "grants.revoke",
            "params": {"session": session, "tool": tool}
        });
        rpc_socket(&socket, &request)
    }

    /// Socket an approval is delivered to: the live process socket, with the
    /// legacy `/run/harness/agent.sock` as a fallback for the default agent
    /// while it is not running (restart window).
    fn approve_socket(&self, agent_id: &AgentId) -> Result<PathBuf, String> {
        if let Some(process) = self.processes.get(agent_id) {
            return Ok(process.socket.clone());
        }
        if agent_id == &self.default_agent {
            return Ok(PathBuf::from(COMPAT_SOCKET));
        }
        Err(format!("agent {agent_id} is not running"))
    }

    /// Back-compat `grants` / `grants.revoke` wrappers for the default agent.
    pub fn grants_assistant(&self, session: Option<&str>) -> Result<Value, String> {
        let id = self.default_agent.clone();
        self.grants(&id, session)
    }

    pub fn revoke_grant_assistant(
        &self,
        session: &str,
        tool: Option<&str>,
    ) -> Result<Value, String> {
        let id = self.default_agent.clone();
        self.revoke_grant(&id, session, tool)
    }

    /// Restart an agent at generation+1. Persistent agents use the default
    /// start path; ephemeral workers are recreated with the same AgentId.
    pub fn restart_agent(&mut self, id: &AgentId) -> Result<(), String> {
        let trace_id = trace_id_for_agent(id.as_str());
        let mut restart_span = self.obs.as_ref().map(|obs| {
            let mut attrs = serde_json::Map::new();
            attrs.insert("harness.agent.id".to_string(), json!(id.as_str()));
            obs.start(&trace_id, None, "agent.restart", attrs)
        });
        if id == &self.default_agent {
            return self.restart();
        }
        let record = self
            .registry
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown agent {id}"))?;
        let process = self
            .processes
            .get(id)
            .ok_or_else(|| format!("agent {id} is not running"))?;
        let manifest = process.manifest.clone();
        let parent = record
            .acb
            .parent
            .clone()
            .ok_or_else(|| format!("agent {id} has no parent"))?;
        let next_generation = record.acb.generation.get().saturating_add(1);
        self.stop_agent(id)?;
        let context = record.acb.context.clone();
        let trace = harnessos_agent_core::TraceId::parse(format!("t-{id}-{next_generation}"))
            .map_err(|err| err.to_string())?;
        let mut acb = manifest
            .to_acb(id.clone(), context, trace)
            .map_err(|err| err.to_string())?;
        acb.parent = Some(parent);
        acb.generation = harnessos_agent_core::Generation::new(next_generation);
        acb.restart = manifest.spec.restart;
        self.registry.upsert(AgentRecord::new(acb.clone()))?;
        let allowed_tools = allowed_tools_for(&manifest);
        let socket = agent_socket_path(id);
        let state_dir = agent_state_dir_path(id);
        self.launch(
            self.binary
                .clone()
                .ok_or_else(|| "agentd binary missing".to_string())?
                .as_path(),
            acb,
            manifest,
            "worker",
            allowed_tools,
            &socket,
            &state_dir,
            false,
        )?;
        self.audit(
            "agent",
            "agent.restart",
            json!({"id": id.as_str(), "generation": next_generation}),
        );
        if let Some(span) = restart_span.take() {
            span.end_with([(
                "harness.agent.generation".to_string(),
                json!(next_generation),
            )]);
        }
        Ok(())
    }

    pub fn revoke_agent(&mut self, id: &AgentId) -> Result<(), String> {
        self.stop_agent(id)?;
        if let Some(record) = self.registry.get(id).cloned() {
            if !record.acb.state.is_terminal() {
                let _ = self.registry.transition(id, AgentState::Terminated);
            }
        }
        self.audit("security", "agent.revoke", json!({"id": id.as_str()}));
        Ok(())
    }

    pub fn stop_agent(&mut self, id: &AgentId) -> Result<(), String> {
        let trace_id = trace_id_for_agent(id.as_str());
        let mut stop_span = self.obs.as_ref().map(|obs| {
            let mut attrs = serde_json::Map::new();
            attrs.insert("harness.agent.id".to_string(), json!(id.as_str()));
            obs.start(&trace_id, None, "agent.stop", attrs)
        });
        let Some(mut process) = self.processes.remove(id) else {
            return Ok(());
        };
        process.intentional_stop = true;
        let _ = process.child.kill();
        let _ = process.child.wait();
        let _ = fs::write(process.cgroup.join("cgroup.kill"), "1");
        let _ = fs::remove_dir(&process.cgroup);
        let _ = fs::remove_file(&process.socket);
        // Ephemeral agents have no state worth keeping; persistent agents keep
        // their sessions across restarts.
        if process.manifest.spec.lifecycle == Lifecycle::Ephemeral {
            let _ = fs::remove_dir_all(&process.state_dir);
        }
        if is_builtin_assistant(id) {
            // Compat layer (U1): the legacy alias belongs to the built-in
            // assistant only.
            let _ = fs::remove_file(COMPAT_SOCKET);
        }
        self.restarts.remove(id);
        if let Some(record) = self.registry.get(id).cloned() {
            if !record.acb.state.is_terminal() {
                let _ = self.registry.transition(id, AgentState::Terminated);
            }
        }
        if let Some(span) = stop_span.take() {
            span.end_with([("harness.agent.role".to_string(), json!(process.role_label))]);
        }
        self.audit(
            "agent",
            "agent.stop",
            json!({"id": id.as_str(), "role": process.role_label}),
        );
        Ok(())
    }

    pub fn freeze_agent(&mut self, id: &AgentId) -> Result<(), String> {
        let process = self
            .processes
            .get(id)
            .ok_or_else(|| format!("unknown agent {id}"))?;
        fs::write(process.cgroup.join("cgroup.freeze"), "1")
            .map_err(|err| format!("freeze {}: {err}", process.cgroup.display()))?;
        self.registry.transition(id, AgentState::Suspended)?;
        self.audit("agent", "agent.freeze", json!({"id": id.as_str()}));
        Ok(())
    }

    pub fn resume_agent(&mut self, id: &AgentId) -> Result<(), String> {
        let process = self
            .processes
            .get(id)
            .ok_or_else(|| format!("unknown agent {id}"))?;
        fs::write(process.cgroup.join("cgroup.freeze"), "0")
            .map_err(|err| format!("resume {}: {err}", process.cgroup.display()))?;
        self.registry.transition(id, AgentState::Ready)?;
        self.registry.transition(id, AgentState::Running)?;
        self.audit("agent", "agent.resume", json!({"id": id.as_str()}));
        Ok(())
    }

    pub fn tick(&mut self) {
        let mut dead = Vec::new();
        for (id, process) in self.processes.iter_mut() {
            if let Ok(Some(status)) = process.child.try_wait() {
                crate::say_err(format_args!("agent exit: {} status={status}\n", id));
                dead.push(id.clone());
            }
        }
        for id in dead {
            let Some(process) = self.processes.remove(&id) else {
                continue;
            };
            let _ = fs::remove_file(&process.socket);
            let _ = fs::remove_dir(&process.cgroup);
            if let Some(record) = self.registry.get(&id).cloned() {
                if !record.acb.state.is_terminal() {
                    let _ = self.registry.transition(&id, AgentState::Failed);
                }
            }
            self.audit(
                "agent",
                "agent.exit",
                json!({"id": id.as_str(), "role": process.role_label}),
            );
            if !process.intentional_stop {
                self.schedule_restart(&id);
            }
        }
        // Fire the earliest due restart. A dead process is gone from the map,
        // so this also covers agents that were reaped above.
        let due = self
            .restarts
            .iter()
            .find(|(id, state)| {
                !self.processes.contains_key(*id)
                    && state
                        .next_restart
                        .map(|at| Instant::now() >= at)
                        .unwrap_or(false)
            })
            .map(|(id, _)| id.clone());
        if let Some(id) = due {
            if let Some(state) = self.restarts.get_mut(&id) {
                state.next_restart = None;
            }
            // The default agent restarts through the normal start path; other
            // agents go through generation+1 restart with their parent.
            let result = if id == self.default_agent {
                self.start()
            } else {
                self.restart_agent(&id)
            };
            if result.is_err() {
                self.schedule_restart(&id);
            }
        }
    }

    /// Arm a restart for `id` according to its own policy and attempt count.
    fn schedule_restart(&mut self, id: &AgentId) {
        if self.intentional_stop {
            return;
        }
        let Some(policy) = self.registry.get(id).map(|record| record.acb.restart) else {
            return;
        };
        let attempts = self
            .restarts
            .get(id)
            .map(|state| state.attempts)
            .unwrap_or(0);
        let allowed = match policy {
            RestartPolicy::Never => false,
            RestartPolicy::Once => attempts == 0,
            RestartPolicy::NTimes { max_restarts }
            | RestartPolicy::Exponential { max_restarts, .. } => attempts < max_restarts,
        };
        if !allowed {
            return;
        }
        let base = match policy {
            RestartPolicy::Exponential { base_ms, .. } => Duration::from_millis(base_ms),
            _ => Duration::from_secs(1),
        };
        let shift = attempts.min(5);
        let delay = (base * (1u32 << shift)).min(MAX_RESTART_BACKOFF);
        let state = self.restarts.entry(id.clone()).or_default();
        state.attempts = attempts.saturating_add(1);
        state.next_restart = Some(Instant::now() + delay);
    }

    fn audit(&self, session: &str, event_type: &str, detail: Value) {
        if let Some(audit) = self.audit.as_ref() {
            if let Err(err) = audit.append(session, event_type, detail) {
                crate::say_err(format_args!("harnessd: audit {event_type}: {err}\n"));
            }
        }
    }

    /// Append an agent-reported event to the trusted hash-chain. Used by the
    /// `audit.append` IPC method; the caller identity is bound by the broker,
    /// not by the payload.
    pub fn audit_event(
        &self,
        session: &str,
        event_type: &str,
        detail: Value,
    ) -> Result<Value, String> {
        match self.audit.as_ref() {
            Some(audit) => audit.append(session, event_type, detail),
            None => Err("audit log unavailable".to_string()),
        }
    }

    /// Per-agent default model from the root-owned state layer. Agent state
    /// directories are writable by the agent itself, so this setting lives in
    /// a separate root-only tree.
    fn agent_model_profile(&self, id: &AgentId) -> Option<String> {
        harnessos_llm_config::read_agent_default_profile(&self.state_dir, id.as_str())
    }

    /// Validate that a profile exists, is installed, and is allowed by the
    /// signed agent's egress policy.
    fn allowed_profile_value(
        &self,
        id: &AgentId,
        manifest: &AgentManifest,
        profile: &str,
    ) -> Result<Value, String> {
        let (profiles, _) = gateway_model_state();
        let Some(value) = profiles.get(profile) else {
            return Err(format!("unknown profile '{profile}'"));
        };
        let local_model = harnessos_llm_config::local_model_path();
        if !harnessos_llm_config::is_installed(value, &local_model) {
            return Err(format!(
                "profile '{profile}' is not installed (model, key or egress missing)"
            ));
        }
        if !harnessos_llm_config::profile_visible_to_agent(value, id.as_str()) {
            return Err(format!(
                "profile '{profile}' is not available to agent {id}"
            ));
        }
        if value["data_egress"].as_bool().unwrap_or(false)
            && manifest.spec.security.egress == "none"
        {
            return Err(format!(
                "profile '{profile}' requires egress but agent egress is none"
            ));
        }
        Ok(value.clone())
    }

    /// Installed profiles this agent may use, in deterministic order.
    pub fn allowed_model_profiles(&self, id: &AgentId, manifest: &AgentManifest) -> Vec<String> {
        let (profiles, _) = gateway_model_state();
        let local_model = harnessos_llm_config::local_model_path();
        let allow_egress = manifest.spec.security.egress != "none";
        let mut names: Vec<String> = profiles
            .iter()
            .filter(|(_, value)| {
                harnessos_llm_config::is_installed(value, &local_model)
                    && harnessos_llm_config::profile_visible_to_agent(value, id.as_str())
                    && (allow_egress || !value["data_egress"].as_bool().unwrap_or(false))
            })
            .map(|(name, _)| name.clone())
            .collect();
        names.sort();
        names
    }

    fn ensure_agent_default_profile(
        &mut self,
        id: &AgentId,
        manifest: &AgentManifest,
    ) -> Result<String, String> {
        if manifest.spec.model.mode == ModelMode::None {
            return Err(format!("agent {id} has no model"));
        }
        if let Some(profile) = self.agent_model_profile(id) {
            self.allowed_profile_value(id, manifest, &profile)?;
            return Ok(profile);
        }
        let profile = manifest
            .spec
            .model
            .profile
            .as_deref()
            .filter(|profile| !profile.trim().is_empty())
            .ok_or_else(|| format!("agent {id} has no default model profile"))?
            .to_string();
        self.allowed_profile_value(id, manifest, &profile)?;
        harnessos_llm_config::write_agent_default_profile(&self.state_dir, id.as_str(), &profile)?;
        self.audit(
            "agent",
            "agent.model_default_seeded",
            json!({
                "id": id.as_str(),
                "profile": profile,
                "source": "manifest",
            }),
        );
        Ok(profile)
    }

    /// Materialize the bootstrap model for installed agents that do not have a
    /// default yet. This is the only place where `llm-active` is consulted:
    /// after seeding, system-model changes never touch configured agents.
    pub fn seed_agent_default_models(&mut self) -> Result<(), String> {
        let (profiles, active) = gateway_model_state();
        let local_model = harnessos_llm_config::local_model_path();
        let mut ids: Vec<AgentId> = vec![self.default_agent.clone()];
        if let Ok(app_manager) = AgentId::parse("a-app-manager") {
            ids.push(app_manager);
        }
        if let Ok(entries) = fs::read_dir(&self.catalog_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                    if let Ok(id) = AgentId::parse(stem) {
                        ids.push(id);
                    }
                }
            }
        }
        ids.sort();
        ids.dedup();
        for id in ids {
            let Ok(Some(manifest)) = self.manifest_for(&id) else {
                continue;
            };
            if manifest.spec.model.mode == ModelMode::None
                || self.agent_model_profile(&id).is_some()
            {
                continue;
            }
            let allow_egress = manifest.spec.security.egress != "none";
            let candidates = [
                active.as_deref().map(|value| (value, "system_bootstrap")),
                manifest
                    .spec
                    .model
                    .profile
                    .as_deref()
                    .map(|value| (value, "manifest")),
            ];
            let mut chosen: Option<(&str, &str)> = None;
            for (candidate, source) in candidates.into_iter().flatten() {
                let Some(value) = profiles.get(candidate) else {
                    continue;
                };
                if !harnessos_llm_config::is_installed(value, &local_model) {
                    continue;
                }
                if !allow_egress && value["data_egress"].as_bool().unwrap_or(false) {
                    continue;
                }
                chosen = Some((candidate, source));
                break;
            }
            let Some((profile, source)) = chosen else {
                crate::say_err(format_args!(
                    "harnessd: agent {} has no usable default model profile\n",
                    id.as_str()
                ));
                continue;
            };
            if let Err(err) = harnessos_llm_config::write_agent_default_profile(
                &self.state_dir,
                id.as_str(),
                profile,
            ) {
                crate::say_err(format_args!(
                    "harnessd: cannot seed default model for {}: {err}\n",
                    id.as_str()
                ));
                continue;
            }
            self.audit(
                "agent",
                "agent.model_default_seeded",
                json!({"id": id.as_str(), "profile": profile, "source": source}),
            );
        }
        Ok(())
    }

    /// Effective default profile for an agent; seeds from the manifest if the
    /// operator setting was never created (newly installed agents).
    pub fn agent_default_model(&mut self, id: &AgentId) -> Result<String, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        self.ensure_agent_default_profile(id, &manifest)
    }

    /// Change one agent's default model. Existing sessions keep their own
    /// selection; new chats/sessions inherit this value.
    pub fn set_agent_default_model(
        &mut self,
        id: &AgentId,
        profile: &str,
    ) -> Result<Value, String> {
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        if manifest.spec.model.mode == ModelMode::None {
            return Err(format!("agent {id} has no model"));
        }
        self.allowed_profile_value(id, &manifest, profile)?;
        let previous = self.agent_model_profile(id);
        harnessos_llm_config::write_agent_default_profile(&self.state_dir, id.as_str(), profile)?;
        self.audit(
            "agent",
            "agent.default_model_set",
            json!({
                "id": id.as_str(),
                "profile": profile,
                "previous": previous,
            }),
        );
        let existing = self.model_resolutions.get(id).cloned();
        let mut resolution = existing.unwrap_or_else(|| json!({}));
        resolution["agent"] = json!(id.as_str());
        resolution["profile"] = json!(profile);
        resolution["source"] = json!("agent_default");
        resolution["manifest_profile"] = manifest
            .spec
            .model
            .profile
            .clone()
            .map_or(Value::Null, Value::String);
        self.model_resolutions.insert(id.clone(), resolution);
        Ok(json!({
            "id": id.as_str(),
            "profile": profile,
            "previous": previous,
            "source": "agent_default",
            "restart_required": false,
        }))
    }

    fn new_session_id(&self, id: &AgentId) -> String {
        for attempt in 0..8u64 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let candidate = format!(
                "s-{:x}",
                nanos ^ (std::process::id() as u128) ^ ((attempt as u128) << 96)
            );
            if harnessos_llm_config::session_model_path(&self.state_dir, id.as_str(), &candidate)
                .is_ok()
            {
                return candidate;
            }
        }
        format!("s-{:x}", std::process::id())
    }

    /// Ensure the root-owned per-session model record exists and return its
    /// effective profile. New sessions copy the agent's default.
    pub fn create_session_model(
        &mut self,
        id: &AgentId,
        requested_session: Option<&str>,
    ) -> Result<Value, String> {
        let session = match requested_session {
            Some(session) => {
                harnessos_llm_config::validate_session_id(session)?;
                session.to_string()
            }
            None => self.new_session_id(id),
        };
        if let Some(existing) =
            harnessos_llm_config::read_session_model(&self.state_dir, id.as_str(), &session)
        {
            return Ok(json!({
                "agent": id.as_str(),
                "session": session,
                "profile": existing.profile,
                "source": existing.source,
            }));
        }
        let profile = self.agent_default_model(id)?;
        harnessos_llm_config::write_session_model(
            &self.state_dir,
            id.as_str(),
            &session,
            &profile,
            "agent_default",
        )?;
        self.audit(
            "session",
            "session.model_created",
            json!({
                "agent": id.as_str(),
                "session": session,
                "profile": profile,
                "source": "agent_default",
            }),
        );
        Ok(json!({
            "agent": id.as_str(),
            "session": session,
            "profile": profile,
            "source": "agent_default",
        }))
    }

    pub fn session_model_get(&mut self, id: &AgentId, session: &str) -> Result<Value, String> {
        self.create_session_model(id, Some(session))
    }

    /// Change the session's selected model. This never mutates the agent's
    /// default model and does not restart the agent.
    pub fn session_model_set(
        &mut self,
        id: &AgentId,
        session: &str,
        profile: &str,
    ) -> Result<Value, String> {
        harnessos_llm_config::validate_session_id(session)?;
        let manifest = self
            .manifest_for(id)?
            .ok_or_else(|| format!("agent {id} is not installed"))?;
        self.allowed_profile_value(id, &manifest, profile)?;
        let previous =
            harnessos_llm_config::read_session_model(&self.state_dir, id.as_str(), session);
        harnessos_llm_config::write_session_model(
            &self.state_dir,
            id.as_str(),
            session,
            profile,
            "user",
        )?;
        self.audit(
            "session",
            "session.model_set",
            json!({
                "agent": id.as_str(),
                "session": session,
                "profile": profile,
                "previous": previous.as_ref().map(|model| model.profile.clone()),
            }),
        );
        Ok(json!({
            "agent": id.as_str(),
            "session": session,
            "profile": profile,
            "source": "user",
            "previous": previous.map(|model| model.profile),
        }))
    }
}

/// Blocking chat RPC to an agent socket (read timeout 3600s). Callers must
/// NOT hold the manager lock across this call: under TCG a single generation
/// can outlast the pid1 heartbeat watchdog (300s).
/// Root-originated chat with an already-created session selection. The
/// session id and model are passed to agentd so direct CLI/IPC calls follow
/// the same gateway authorization as UI sessions.
pub fn rpc_chat_session(
    socket: &Path,
    message: &str,
    traceparent: Option<&str>,
    session: Option<&Value>,
) -> Result<Value, String> {
    let mut params = json!({"message": message});
    if let Some(traceparent) = traceparent {
        params["traceparent"] = json!(traceparent);
    }
    if let Some(session) = session {
        params["session"] = session["session"].clone();
        params["model"] = session["profile"].clone();
        params["model_source"] = session["source"].clone();
    }
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "chat",
        "params": params
    });
    for _ in 0..40 {
        match UnixStream::connect(socket) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3600)));
                let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
                writer
                    .write_all(format!("{request}\n").as_bytes())
                    .map_err(|err| format!("write {socket:?}: {err}"))?;
                writer.flush().ok();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader
                    .read_line(&mut line)
                    .map_err(|err| format!("read {socket:?}: {err}"))?;
                let response: Value = serde_json::from_str(line.trim())
                    .map_err(|err| format!("invalid agent response: {err}"))?;
                if let Some(error) = response.get("error") {
                    return Err(format!("agent error: {error}"));
                }
                return Ok(response["result"].clone());
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    Err(format!("agent {socket:?} is not reachable"))
}

/// Direct `call_tool` RPC to one agent socket. Used by UI actions; the
/// agent's own approval policy still applies (an approval-required tool is
/// never executed here).
/// Execute an A2UI action through the agent runtime. The action may be
/// deterministic (no LLM turn), but policy/approval/audit belong to agentd.
#[allow(clippy::too_many_arguments)]
pub fn rpc_ui_action(
    socket: &Path,
    session: &str,
    action: &str,
    target: &str,
    tool: &str,
    arguments: &Value,
    context: &Value,
    source: Option<&Value>,
    requires_approval: bool,
) -> Result<Value, String> {
    let mut params = json!({
        "session": session,
        "action": action,
        "target": target,
        "tool": tool,
        "arguments": arguments,
        "context": context,
        "requires_approval": requires_approval,
    });
    if let Some(source) = source {
        params["source"] = source.clone();
    }
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "ui_action",
        "params": params
    });
    let stream = UnixStream::connect(socket)
        .map_err(|err| format!("agent {socket:?} is not reachable: {err}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(180)));
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write {socket:?}: {err}"))?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read {socket:?}: {err}"))?;
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("agent json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("agent error: {error}"));
    }
    Ok(response["result"].clone())
}

/// Materialize MCP Apps assets from the signed manifest into an immutable
/// content-addressed directory. The manifest digest binds every byte, so the
/// host never serves mutable package content.
fn install_mcp_assets(digest: &str, app: &harnessos_agent_ui::McpAppSpec) -> Result<(), String> {
    let root = PathBuf::from("/var/lib/harness/ui").join(digest.trim_start_matches("sha256:"));
    fs::create_dir_all(&root).map_err(|err| format!("create {}: {err}", root.display()))?;
    for (relative, content) in &app.assets {
        let target = root.join(relative);
        let parent = target
            .parent()
            .ok_or_else(|| format!("invalid asset path '{relative}'"))?;
        fs::create_dir_all(parent).map_err(|err| format!("create {}: {err}", parent.display()))?;
        fs::write(&target, content).map_err(|err| format!("write {}: {err}", target.display()))?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644))
            .map_err(|err| format!("chmod {}: {err}", target.display()))?;
    }
    Ok(())
}

fn prepare_child() -> std::io::Result<()> {
    isolate_mounts()?;
    // SAFETY: called in the forked child before exec; drop supplementary
    // groups and switch to the agent uid/gid after namespace setup.
    unsafe {
        if libc::setgroups(0, std::ptr::null()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::setgid(AGENT_GID) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::setuid(AGENT_UID) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

fn isolate_mounts() -> std::io::Result<()> {
    // Private mount namespace: remount /etc read-only and keep the rest of the
    // rootfs private to the agent. Landlock is the file-level ceiling.
    // SAFETY: unshare/mount take integer/string arguments; called in the child
    // before exec, while harnessd is still privileged.
    unsafe {
        if libc::unshare(libc::CLONE_NEWNS) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let root = std::ffi::CString::new("/").unwrap();
        let none = std::ffi::CString::new("none").unwrap();
        if libc::mount(
            std::ptr::null(),
            root.as_ptr(),
            std::ptr::null(),
            libc::MS_REC | libc::MS_PRIVATE,
            std::ptr::null(),
        ) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let etc = std::ffi::CString::new("/etc").unwrap();
        if libc::mount(
            etc.as_ptr(),
            etc.as_ptr(),
            std::ptr::null(),
            libc::MS_BIND | libc::MS_REC,
            std::ptr::null(),
        ) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        if libc::mount(
            none.as_ptr(),
            etc.as_ptr(),
            std::ptr::null(),
            libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY,
            std::ptr::null(),
        ) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

fn load_or_create_cap_key() -> Result<Vec<u8>, String> {
    let path = Path::new(CAP_KEY_PATH);
    if let Ok(key) = harnessos_cap_token::read_key(path) {
        return Ok(key);
    }
    let mut key = [0u8; 32];
    use std::io::Read;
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

fn load_spawn_grants(state_dir: &Path) -> Vec<SpawnGrant> {
    let path = state_dir.join(SPAWN_GRANTS_FILE);
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    value
        .as_array()
        .map(|items| items.iter().filter_map(SpawnGrant::from_json).collect())
        .unwrap_or_default()
}

/// Tool capabilities every agent token carries on top of the signed manifest.
///
/// MCP tools are discovered dynamically from toold and the read-only system
/// tools are namespaced under their role agent; the signed built-in manifests
/// do not enumerate them, so harnessd mints them into the token (which is what
/// toold/system-agent actually verify). `system.netd` covers `net.status`
/// (`system.<role>` = role-wide read access).
const AGENT_EXTRA_TOOL_CAPS: &[&str] = &[
    "fs.list",
    "fs.mkdir",
    "fs.delete",
    "fs.move",
    "apply_patch",
    "ask_user",
    "todo_write",
    "session.search",
    "memory.read",
    "memory.write",
    "memory.search",
    "memory.recall",
    "skill.list",
    "skill",
    "team.read",
    "team.write",
    "schedule.create",
    "schedule.list",
    "schedule.delete",
    "storage.status",
    "storage.list",
    "storage.checkpoint",
    "storage.cleanup",
    "storage.restore",
    "audit.verify",
    "audit.tail",
    "audit.rotate",
    "audit.export",
    "security.status",
    "security.freeze",
    "security.resume",
    "security.revoke",
    "update.status",
    "update.list",
    "update.verify",
    "system.netd",
    "goal.set",
    "goal.status",
    "goal.clear",
    "ui.update",
];

/// Manifest caps plus the dynamic tool namespace above, in manifest order.
fn dynamic_tool_role(name_or_id: &str) -> Option<&'static str> {
    match name_or_id {
        "a-assistant" | "assistant" => Some("assistant"),
        "a-app-manager" | "app-manager" => Some("app-manager"),
        _ => None,
    }
}

fn regular_catalog_tools() -> Vec<String> {
    harnessos_toolhub::names()
        .into_iter()
        .filter(|name| !harnessos_toolhub::is_critical(name))
        .map(ToString::to_string)
        .collect()
}

fn normalize_pinned_items(items: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for item in items {
        let name = harnessos_toolhub::canonicalize_grant(item.trim());
        if name.is_empty() {
            continue;
        }
        if !harnessos_toolhub::valid_tool_grant(&name) {
            return Err(format!("unknown tool '{name}'"));
        }
        if !out.iter().any(|existing| existing == &name) {
            out.push(name);
        }
    }
    Ok(out)
}

/// `None` = `pinned` absent (leave unchanged); `Some(None)` = explicit null
/// (clear per-agent file, fall back to global); `Some(Some(list))` = set.
#[allow(clippy::option_option)]
fn parse_pinned_setting(settings: &Value) -> Result<Option<Option<Vec<String>>>, String> {
    let Some(value) = settings.get("pinned") else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(Some(None)),
        Value::Array(items) => {
            let mut names = Vec::new();
            for item in items {
                let Some(name) = item.as_str() else {
                    return Err("pinned entries must be strings".to_string());
                };
                names.push(name.to_string());
            }
            Ok(Some(Some(normalize_pinned_items(&names)?)))
        }
        _ => Err("pinned must be an array or null".to_string()),
    }
}

/// Write/remove `<agent-state>/pinned.json`. Returns the stored list.
fn write_agent_pinned(
    id: &AgentId,
    pinned: Option<&[String]>,
) -> Result<Option<Vec<String>>, String> {
    let path = pinned_path(id);
    match pinned {
        Some(items) => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("mkdir {}: {err}", parent.display()))?;
            }
            let body = serde_json::to_vec(&json!({"pinned": items}))
                .map_err(|err| format!("encode pinned: {err}"))?;
            let tmp = path.with_extension("json.tmp");
            fs::write(&tmp, body).map_err(|err| format!("write {}: {err}", tmp.display()))?;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
                .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
            fs::rename(&tmp, &path).map_err(|err| format!("rename {}: {err}", path.display()))?;
            Ok(Some(items.to_vec()))
        }
        None => {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(format!("remove {}: {err}", path.display())),
            }
            Ok(None)
        }
    }
}

/// Per-agent pinned tool list: `<agent-state>/pinned.json`. When present it
/// replaces the global `[tools] pinned` list in harness.toml.
fn pinned_path(id: &AgentId) -> PathBuf {
    agent_state_dir_path(id).join("pinned.json")
}

pub fn read_agent_pinned(id: &AgentId) -> Option<Vec<String>> {
    let text = fs::read_to_string(pinned_path(id)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let items = value.get("pinned")?.as_array()?;
    let mut out = Vec::new();
    for item in items {
        let Some(name) = item.as_str() else { continue };
        let name = harnessos_toolhub::canonicalize_grant(name);
        if harnessos_toolhub::valid_tool_grant(&name)
            && !out.iter().any(|existing| existing == &name)
        {
            out.push(name);
        }
    }
    Some(out)
}

/// Tool grant for the two user-facing shipped agents. Identity, ManageApps,
/// Spawn and critical tool caps still come from the signed manifest; ordinary
/// tools come from the live catalog so new regular tools need no re-sign.
fn tools_override_path(id: &AgentId) -> PathBuf {
    agent_state_dir_path(id).join("tools.override.json")
}

fn read_regular_override(id: &AgentId) -> Option<Vec<String>> {
    let text = fs::read_to_string(tools_override_path(id)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let items = value.get("tools")?.as_array()?;
    let mut out = Vec::new();
    for item in items {
        let Some(name) = item.as_str() else { continue };
        if harnessos_toolhub::is_critical(name) {
            continue;
        }
        let name = harnessos_toolhub::canonicalize_grant(name);
        if !harnessos_toolhub::valid_tool_grant(&name) {
            continue;
        }
        if !out.iter().any(|existing| existing == &name) {
            out.push(name);
        }
    }
    Some(out)
}

fn dynamic_tools_for(
    role: &str,
    signed_caps: &[String],
    regular_override: Option<&[String]>,
) -> Vec<String> {
    let mut tools = match regular_override {
        Some(selected) => {
            let mut out = Vec::new();
            for name in selected {
                let name = harnessos_toolhub::canonicalize_grant(name);
                if harnessos_toolhub::valid_tool_grant(&name)
                    && !out.iter().any(|existing| existing == &name)
                {
                    out.push(name);
                }
            }
            out
        }
        None => regular_catalog_tools(),
    };
    for name in signed_caps {
        if !harnessos_toolhub::is_critical(name) {
            continue;
        }
        let allowed = match role {
            "app-manager" => true,
            // The signed assistant manifest grants the full catalog; honor
            // every signed critical cap except the app-forge set (app.*,
            // pkg.install), which stays app-manager-only. agent.define is
            // admitted like the rest of the spawn family: agentd keeps it
            // approval-gated (only a-app-manager auto-approves), and the
            // forge compiler still attenuates drafts against the caller.
            // Irreversible tools cannot be bypassed even in Full access.
            "assistant" => !matches!(name.as_str(), "pkg.install") && !name.starts_with("app."),
            _ => false,
        };
        if allowed && !tools.iter().any(|existing| existing == name) {
            tools.push(name.clone());
        }
    }
    tools
}

fn token_caps_for(acb: &harnessos_agent_core::AgentControlBlock, origin: Origin) -> CapabilitySet {
    let mut items = acb.caps.as_slice().to_vec();
    if origin == Origin::Package {
        if let Some(role) = dynamic_tool_role(acb.id.as_str()) {
            let signed: Vec<String> = acb
                .caps
                .as_slice()
                .iter()
                .filter_map(|cap| match cap {
                    Capability::Tool { name } => Some(name.clone()),
                    _ => None,
                })
                .collect();
            items.retain(|cap| !matches!(cap, Capability::Tool { .. }));
            for name in dynamic_tools_for(role, &signed, read_regular_override(&acb.id).as_deref())
            {
                items.push(Capability::Tool { name });
            }
            if !items
                .iter()
                .any(|cap| matches!(cap, Capability::Tool { name } if name == "system.netd"))
            {
                items.push(Capability::Tool {
                    name: "system.netd".to_string(),
                });
            }
            return CapabilitySet::new(items);
        }
        // Runtime-only tool caps exist for other signed package agents.
        for name in AGENT_EXTRA_TOOL_CAPS {
            if !items
                .iter()
                .any(|cap| matches!(cap, Capability::Tool { name: existing } if existing == name))
            {
                items.push(Capability::Tool {
                    name: (*name).to_string(),
                });
            }
        }
    }
    CapabilitySet::new(items)
}

fn network_entry(cap: &Capability) -> Option<String> {
    match cap {
        Capability::Net { host, port, .. } => {
            if host == "*" && *port == 0 {
                Some("*".to_string())
            } else {
                Some(format!("{host}:{port}"))
            }
        }
        _ => None,
    }
}

fn network_entries(caps: &CapabilitySet) -> Vec<String> {
    caps.as_slice().iter().filter_map(network_entry).collect()
}

fn parse_network_entries(entries: &[String]) -> Result<Vec<Capability>, String> {
    if entries.len() > 64 {
        return Err("too many network entries (max 64)".to_string());
    }
    let mut caps: Vec<Capability> = Vec::new();
    for entry in entries {
        let text = entry.trim();
        if text.is_empty() {
            return Err("network entry must not be empty".to_string());
        }
        let cap = crate::agent_forge::parse_network_grant(&json!(text))?;
        cap.validate().map_err(|err| err.to_string())?;
        if !caps.contains(&cap) {
            caps.push(cap);
        }
    }
    Ok(caps)
}

fn network_override_path(state_root: &Path, id: &str) -> PathBuf {
    state_root.join("agent-network").join(format!("{id}.json"))
}

fn read_network_override(state_root: &Path, id: &str) -> Result<Option<Vec<Capability>>, String> {
    let path = network_override_path(state_root, id);
    if !path.exists() {
        return Ok(None);
    }
    let text =
        fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value: Value =
        serde_json::from_str(&text).map_err(|err| format!("parse {}: {err}", path.display()))?;
    let entries = value
        .get("network")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{}: missing network array", path.display()))?;
    let mut list = Vec::new();
    for entry in entries {
        list.push(
            entry
                .as_str()
                .ok_or_else(|| format!("{}: network entry must be a string", path.display()))?
                .to_string(),
        );
    }
    Ok(Some(parse_network_entries(&list)?))
}

fn write_network_override(state_root: &Path, id: &str, entries: &[String]) -> Result<(), String> {
    let dir = state_root.join("agent-network");
    fs::create_dir_all(&dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let path = dir.join(format!("{id}.json"));
    let tmp = dir.join(format!(".{id}.json.tmp"));
    let body = json!({"network": entries}).to_string();
    fs::write(&tmp, body).map_err(|err| format!("write {}: {err}", tmp.display()))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|err| format!("rename {}: {err}", path.display()))?;
    Ok(())
}

/// Default network policy for the two user-facing built-in agents: allow all
/// destinations through the HTTP tools (still bounded by `policies.allow_net`
/// and approval). A root-owned override file, including an empty one, wins.
fn default_network_entries(agent_id: &str) -> Option<Vec<String>> {
    matches!(agent_id, "a-assistant" | "a-app-manager").then(|| vec!["*".to_string()])
}

fn effective_network_override(
    state_root: &Path,
    id: &str,
    manifest_has_network: bool,
) -> Result<Option<Vec<Capability>>, String> {
    if let Some(override_caps) = read_network_override(state_root, id)? {
        return Ok(Some(override_caps));
    }
    if manifest_has_network {
        return Ok(None);
    }
    match default_network_entries(id) {
        Some(entries) => Ok(Some(parse_network_entries(&entries)?)),
        None => Ok(None),
    }
}

/// Parent-side capability view used for delegation checks. The runtime
/// network override (and the built-in wildcard default) is part of what the
/// agent can delegate to child applications; otherwise the app-manager could
/// never create a network-enabled app even though its own token has network.
fn caps_with_effective_network(
    state_root: &Path,
    id: &str,
    caps: &CapabilitySet,
) -> Result<CapabilitySet, String> {
    let manifest_has_network = caps
        .as_slice()
        .iter()
        .any(|cap| matches!(cap, Capability::Net { .. }));
    match effective_network_override(state_root, id, manifest_has_network)? {
        Some(network) => Ok(replace_network_caps(caps, &network)),
        None => Ok(caps.clone()),
    }
}

fn skill_name_valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn validate_skill_list(skills: &[String]) -> Result<Vec<String>, String> {
    if skills.len() > 64 {
        return Err("too many skills (max 64)".to_string());
    }
    let mut out: Vec<String> = Vec::new();
    for raw in skills {
        let name = raw.trim();
        if name == "*" {
            return Ok(vec!["*".to_string()]);
        }
        if !skill_name_valid(name) {
            return Err(format!("invalid skill name '{raw}'"));
        }
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    Ok(out)
}

fn skills_policy_path(state_root: &Path, id: &str) -> PathBuf {
    state_root.join("agent-skills").join(format!("{id}.json"))
}

fn read_skills_policy(state_root: &Path, id: &str) -> Result<Option<Vec<String>>, String> {
    let path = skills_policy_path(state_root, id);
    if !path.exists() {
        return Ok(None);
    }
    let text =
        fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|err| format!("parse {}: {err}", path.display()))?;
    let entries = value
        .get("skills")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{}: missing skills array", path.display()))?;
    let mut list = Vec::new();
    for entry in entries {
        list.push(
            entry
                .as_str()
                .ok_or_else(|| format!("{}: skill entries must be strings", path.display()))?
                .to_string(),
        );
    }
    validate_skill_list(&list).map(Some)
}

fn write_skills_policy(state_root: &Path, id: &str, skills: &[String]) -> Result<(), String> {
    let dir = state_root.join("agent-skills");
    fs::create_dir_all(&dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let path = dir.join(format!("{id}.json"));
    let tmp = dir.join(format!(".{id}.json.tmp"));
    let body = json!({"skills": skills}).to_string();
    {
        let mut file =
            fs::File::create(&tmp).map_err(|err| format!("write {}: {err}", tmp.display()))?;
        std::io::Write::write_all(&mut file, body.as_bytes())
            .map_err(|err| format!("write {}: {err}", tmp.display()))?;
        file.sync_all()
            .map_err(|err| format!("sync {}: {err}", tmp.display()))?;
    }
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|err| format!("rename {}: {err}", path.display()))?;
    if let Ok(dir) = fs::File::open(&dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

fn skill_description(text: &str) -> String {
    let Some(rest) = text.strip_prefix("---") else {
        return String::new();
    };
    let Some(end) = rest.find("\n---") else {
        return String::new();
    };
    for line in rest[..end].lines() {
        if let Some(value) = line.strip_prefix("description:") {
            return value
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
        }
    }
    String::new()
}

pub(crate) fn available_skills() -> Vec<Value> {
    let mut names: Vec<(String, String)> = Vec::new();
    for root in [
        "/usr/share/harness/skills",
        "/var/lib/harness/skills",
        "/work/.harness/skills",
    ] {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            let Ok(text) = fs::read_to_string(dir.join("SKILL.md")) else {
                continue;
            };
            let name = dir
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !skill_name_valid(&name) {
                continue;
            }
            if !names.iter().any(|(existing, _)| existing == &name) {
                names.push((name, skill_description(&text)));
            }
        }
    }
    names.sort_by(|left, right| left.0.cmp(&right.0));
    names
        .into_iter()
        .map(|(name, description)| json!({"name": name, "description": description}))
        .collect()
}

/// Operator developer policy is an allowlist for independent applications:
/// MCP servers explicitly catalogued for this builder, plus optional tool or
/// network grants. It supplements the builder's manifest capabilities for the
/// attenuation check; it never modifies the signed manifest itself.
fn caps_with_developer_grants(
    state_root: &Path,
    id: &str,
    caps: &CapabilitySet,
) -> Result<CapabilitySet, String> {
    let policy = crate::developer::read_policy(state_root, id)?;
    if !policy.developer {
        return Ok(caps.clone());
    }
    let mut items = caps.as_slice().to_vec();
    let mut add = |cap: Capability| {
        if !items.iter().any(|existing| existing == &cap) {
            items.push(cap);
        }
    };
    for server in &policy.mcp_servers {
        add(Capability::Tool {
            name: format!("mcp.{server}.*"),
        });
    }
    for tool in &policy.app_tools {
        add(Capability::Tool { name: tool.clone() });
    }
    for entry in &policy.app_network {
        if let Ok(net) = crate::agent_forge::parse_network_grant(&json!(entry)) {
            if matches!(net, Capability::Net { .. }) {
                add(net);
            }
        }
    }
    Ok(CapabilitySet::new(items))
}

fn replace_network_caps(caps: &CapabilitySet, network: &[Capability]) -> CapabilitySet {
    let mut items: Vec<Capability> = caps
        .as_slice()
        .iter()
        .filter(|cap| !matches!(cap, Capability::Net { .. }))
        .cloned()
        .collect();
    items.extend(network.iter().cloned());
    CapabilitySet::new(items)
}

fn write_agent_token(
    state_dir: &Path,
    state_root: &Path,
    acb: &harnessos_agent_core::AgentControlBlock,
    key: &[u8],
    origin: Origin,
) -> Result<PathBuf, String> {
    if key.len() != 32 {
        return Err("cap key is not initialized".to_string());
    }
    let mut caps = token_caps_for(acb, origin);
    let manifest_has_network = acb
        .caps
        .as_slice()
        .iter()
        .any(|cap| matches!(cap, Capability::Net { .. }));
    if let Some(network) =
        effective_network_override(state_root, acb.id.as_str(), manifest_has_network)?
    {
        caps = replace_network_caps(&caps, &network);
    }
    let skills = read_skills_policy(state_root, acb.id.as_str())?;
    let payload = CapabilityToken::new(
        acb.id.as_str(),
        acb.generation.get(),
        now_ms() + 86_400_000,
        caps,
    )
    .map_err(|err| err.to_string())?
    .with_skills(skills)?;
    // HMAC-sign the final payload: the widened cap set is covered by the
    // signature, so brokers accept it without trusting the file on disk.
    let encoded = mint(key, &payload)?;
    let path = state_dir.join("agent.token");
    fs::write(&path, encoded).map_err(|err| format!("write {}: {err}", path.display()))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", path.display()))?;
    set_owner(&path, AGENT_UID, AGENT_GID)?;
    Ok(path)
}

fn version_satisfies(requirement: Option<&str>, version: &str) -> Result<bool, String> {
    match requirement {
        None => Ok(true),
        Some(value) => Ok(VersionReq::parse(value)?.matches(version)),
    }
}

fn ensure_installed_dependency(
    kind: &str,
    name: &str,
    requirement: Option<&str>,
    versions: &[String],
) -> Result<(), String> {
    if versions.is_empty() {
        return Err(format!("{kind} dependency '{name}' is not installed"));
    }
    if let Some(requirement) = requirement {
        let parsed = VersionReq::parse(requirement)?;
        if !versions.iter().any(|version| parsed.matches(version)) {
            return Err(format!(
                "{kind} dependency '{name}' version '{requirement}' is not satisfied (installed: {})",
                versions.join(", ")
            ));
        }
    }
    Ok(())
}

fn tool_dependency_versions(name: &str) -> Vec<String> {
    let mut versions = Vec::new();
    for root in ["/usr/lib/harness/tools", "/var/lib/harness/tools"] {
        let dir = Path::new(root).join(name);
        let Ok(text) = fs::read_to_string(dir.join("tool.toml")) else {
            continue;
        };
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(value) = trimmed.strip_prefix("version") {
                if let Some((_, value)) = value.split_once('=') {
                    let value = value.trim().trim_matches('"');
                    if !value.is_empty() {
                        versions.push(value.to_string());
                        break;
                    }
                }
            }
        }
    }
    versions
}

fn runtime_dependency_versions(name: &str) -> Vec<String> {
    let mut versions = Vec::new();
    for root in ["/usr/lib/harness/runtimes", "/var/lib/harness/runtimes"] {
        let dir = Path::new(root).join(name);
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                let version = entry.file_name().to_string_lossy().into_owned();
                if !version.starts_with('.') {
                    versions.push(version);
                }
            }
        }
    }
    versions.sort();
    versions.dedup();
    versions
}

fn prepare_assistant_state(base_state: &Path, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    // One-time migration from the pre-P1.5 shared state. New state wins.
    let old_db = base_state.join("sessions.db");
    let new_db = dir.join("sessions.db");
    let old_transcripts = base_state.join("transcripts");
    let new_transcripts = dir.join("transcripts");
    let migrate_db = !new_db.exists() && old_db.exists();
    let migrate_transcripts = !new_transcripts.exists() && old_transcripts.is_dir();
    if migrate_db || migrate_transcripts {
        // Keep the pre-migration state so a failed upgrade can be rolled back
        // without losing sessions. Best effort: migration itself must still
        // proceed if the backup cannot be written (e.g. read-only state).
        let backup = base_state.join(format!("migration-backup-{}", now_ms()));
        if fs::create_dir_all(&backup).is_ok() {
            if migrate_db {
                let _ = fs::copy(&old_db, backup.join("sessions.db"));
            }
            if migrate_transcripts {
                let _ = copy_dir(&old_transcripts, &backup.join("transcripts"));
            }
        }
    }
    if migrate_db {
        let _ = fs::copy(&old_db, &new_db);
    }
    if migrate_transcripts {
        let _ = copy_dir(&old_transcripts, &new_transcripts);
    }
    chown_tree(dir, AGENT_UID, AGENT_GID)?;
    Ok(())
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn chown_tree(path: &Path, uid: u32, gid: u32) -> Result<(), String> {
    set_owner(path, uid, gid)?;
    if path.is_dir() {
        for entry in fs::read_dir(path).map_err(|err| format!("read {}: {err}", path.display()))? {
            let entry = entry.map_err(|err| err.to_string())?;
            chown_tree(&entry.path(), uid, gid)?;
        }
    }
    Ok(())
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn set_owner(path: &Path, uid: u32, gid: u32) -> Result<(), String> {
    use std::ffi::CString;
    let c_path = CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| format!("path contains NUL: {}", path.display()))?;
    // SAFETY: chown on a valid NUL-terminated path; no memory is retained.
    let rc = unsafe { libc::chown(c_path.as_ptr(), uid, gid) };
    if rc != 0 {
        return Err(format!(
            "chown {}: {}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn rpc_socket(socket: &Path, request: &Value) -> Result<Value, String> {
    rpc_socket_with_timeout(socket, request, Some(Duration::from_secs(3600)))
}

/// Approval decisions resume the agent loop and may wait until the next
/// approval or the final answer; there is intentionally no read timeout.
fn rpc_socket_indefinite(socket: &Path, request: &Value) -> Result<Value, String> {
    rpc_socket_with_timeout(socket, request, None)
}

fn rpc_socket_with_timeout(
    socket: &Path,
    request: &Value,
    timeout: Option<Duration>,
) -> Result<Value, String> {
    let stream = UnixStream::connect(socket)
        .map_err(|err| format!("cannot connect {}: {err}", socket.display()))?;
    if let Some(timeout) = timeout {
        let _ = stream.set_read_timeout(Some(timeout));
    }
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write {}: {err}", socket.display()))?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read {}: {err}", socket.display()))?;
    let response: Value = serde_json::from_str(line.trim())
        .map_err(|err| format!("invalid response from {}: {err}", socket.display()))?;
    if let Some(error) = response.get("error") {
        return Err(format!("rpc error: {error}"));
    }
    Ok(response["result"].clone())
}

fn new_worker_id() -> Result<AgentId, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    AgentId::parse(format!("a-worker-{nanos:x}")).map_err(|err| err.to_string())
}

fn create_cgroup(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|err| format!("create {}: {err}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|err| format!("chmod {}: {err}", path.display()))?;
    Ok(())
}

fn cgroup_inode(path: &Path) -> Result<u64, String> {
    fs::metadata(path)
        .map(|meta| meta.ino())
        .map_err(|err| format!("stat {}: {err}", path.display()))
}

/// Installed gateway profiles and their egress flag. The forge uses this to
/// validate a chosen model profile and derive `security.egress`.
fn gateway_model_catalog() -> crate::agent_forge::ModelCatalog {
    let mut catalog = crate::agent_forge::ModelCatalog::new();
    let config_path =
        std::env::var("HARNESSOS_LLMGW_CONFIG").unwrap_or_else(|_| "/etc/llmgw.json".to_string());
    if let Ok(effective) = harnessos_llm_config::load(&config_path) {
        for (name, profile) in &effective.profiles {
            catalog.insert(
                name.clone(),
                profile["data_egress"].as_bool().unwrap_or(false),
            );
        }
    }
    catalog
}

/// Gateway profiles from the merged gateway config (base + state overlay) and
/// the installed system active profile.
fn gateway_model_state() -> (HashMap<String, Value>, Option<String>) {
    let config_path =
        std::env::var("HARNESSOS_LLMGW_CONFIG").unwrap_or_else(|_| "/etc/llmgw.json".to_string());
    let Ok(effective) = harnessos_llm_config::load(&config_path) else {
        return (HashMap::new(), None);
    };
    let local_model = harnessos_llm_config::local_model_path();
    let profiles = effective
        .profiles
        .iter()
        .map(|(name, profile)| (name.clone(), profile.clone()))
        .collect();
    let active = effective.active_installed(&local_model);
    (profiles, active)
}

/// Replace the manifest's single model pin with model-service access (`*`).
/// The gateway still checks the root-owned agent default/session selection and
/// the policy-validated profile; the token is the capability ceiling, not the
/// active choice, and does not go stale when a new OS model is installed.
fn caps_with_model_access(caps: &CapabilitySet) -> CapabilitySet {
    let mut max_tokens = 0u32;
    let mut had_model = false;
    for cap in caps.as_slice() {
        if let Capability::Model {
            max_tokens: tokens, ..
        } = cap
        {
            had_model = true;
            max_tokens = max_tokens.max(*tokens);
        }
    }
    if !had_model {
        return caps.clone();
    }
    let mut items: Vec<Capability> = caps
        .as_slice()
        .iter()
        .filter(|cap| !matches!(cap, Capability::Model { .. }))
        .cloned()
        .collect();
    items.push(Capability::Model {
        profile: "*".to_string(),
        max_tokens,
    });
    CapabilitySet::new(items)
}

/// Tool names handed to `agentd --allowed-tools`.
///
/// A `Capability::Spawn` grant already authorizes `agent.spawn`/`agent.call`/
/// `agent.stop` in the IPC broker, but the model only learns that a tool exists
/// from this list. The signed built-in manifest carries the spawn cap without
/// per-tool entries, so the orchestration tools follow the cap instead of
/// requiring a re-signed manifest.
fn allowed_tools_for(manifest: &AgentManifest) -> Vec<String> {
    let caps = manifest.spec.capabilities.as_slice();
    let signed: Vec<String> = caps
        .iter()
        .filter_map(|cap| match cap {
            Capability::Tool { name } => Some(name.clone()),
            _ => None,
        })
        .collect();
    if manifest.metadata.origin == Origin::Package {
        if let Some(role) = dynamic_tool_role(manifest.metadata.name.as_str()) {
            return dynamic_tools_for(
                role,
                &signed,
                read_regular_override(
                    &AgentId::parse(format!("a-{}", manifest.metadata.name))
                        .unwrap_or_else(|_| AgentId::parse("a-assistant").expect("assistant id")),
                )
                .as_deref(),
            );
        }
    }
    let mut tools = signed;
    // Runtime-only tool caps (memory.*, session.search, ...) are minted into
    // the token by token_caps_for() but are not part of the signed built-in
    // manifests; keep the agentd allowlist aligned with the token.
    let extras: &[&str] = if manifest.metadata.origin == Origin::Package {
        AGENT_EXTRA_TOOL_CAPS
    } else {
        &[]
    };
    for name in extras {
        if !tools.iter().any(|tool| tool == name) {
            tools.push((*name).to_string());
        }
    }
    if !caps
        .iter()
        .any(|cap| matches!(cap, Capability::Spawn { .. }))
    {
        return tools;
    }
    for name in [
        "agent.list",
        "agent.wait",
        "agent.interrupt",
        "agent.spawn",
        "agent.call",
        "agent.stop",
        "agent.define",
        "agent.catalog",
    ] {
        if !tools.iter().any(|tool| tool == name) {
            tools.push(name.to_string());
        }
    }
    tools
}

impl AgentManager {
    fn memory_store_for(&self, id: &AgentId) -> Result<harnessos_memory::MemoryStore, String> {
        let dir = self
            .state_dir
            .join("agents")
            .join(id.as_str())
            .join("memory");
        harnessos_memory::MemoryStore::open(&dir)
    }

    pub fn memory_list_json(
        &self,
        id: &AgentId,
        scope: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Value, String> {
        let store = self.memory_store_for(id)?;
        let scope = scope.filter(|value| !value.trim().is_empty());
        if let Some(scope) = scope {
            if !harnessos_memory::SCOPES.contains(&scope) {
                return Err(format!("unknown memory scope '{scope}'"));
            }
        }
        let limit = limit.clamp(1, 200);
        let cells = match query.filter(|value| !value.trim().is_empty()) {
            Some(query) => store.search(query, scope, limit)?,
            None => store.list(scope, limit, 0)?,
        };
        let stats = store.stats()?;
        let goals = store.open_goals(scope.unwrap_or("session"), 20)?;
        Ok(json!({
            "agent": id.as_str(),
            "cells": cells,
            "stats": stats,
            "goals": goals,
        }))
    }

    pub fn memory_show_json(&self, id: &AgentId, cell_id: &str) -> Result<Value, String> {
        let store = self.memory_store_for(id)?;
        let Some(cell) = store.get(cell_id)? else {
            return Err(format!("memory cell '{cell_id}' not found"));
        };
        let refs = store.links_to(cell_id, None)?;
        Ok(json!({ "agent": id.as_str(), "cell": cell, "links_to": refs }))
    }

    pub fn memory_stats_json(&self, id: &AgentId) -> Result<Value, String> {
        let store = self.memory_store_for(id)?;
        Ok(json!({ "agent": id.as_str(), "stats": store.stats()? }))
    }

    pub fn memory_evict_json(
        &self,
        id: &AgentId,
        scope: &str,
        keep: usize,
    ) -> Result<Value, String> {
        if !harnessos_memory::SCOPES.contains(&scope) {
            return Err(format!("unknown memory scope '{scope}'"));
        }
        let store = self.memory_store_for(id)?;
        let removed = store.evict(scope, keep.clamp(0, 100_000))?;
        self.audit(
            "memory",
            "memory.evict",
            json!({ "agent": id.as_str(), "scope": scope, "keep": keep, "removed": removed.len() }),
        );
        Ok(json!({ "agent": id.as_str(), "scope": scope, "removed": removed }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that point HARNESSOS_LOCAL_AGENT_PUB at a temporary key file
    /// must not run in parallel: signature verification reads the env var
    /// process-wide.
    static LOCAL_PUB_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn pinned_settings_are_normalized_and_validated() {
        use serde_json::json;
        let cleared = parse_pinned_setting(&json!({"pinned": null})).unwrap();
        assert_eq!(cleared, Some(None));
        assert_eq!(parse_pinned_setting(&json!({})).unwrap(), None);
        let set = parse_pinned_setting(&json!({"pinned": ["mcp.mcp-demo", "fs.read", "fs.read"]}))
            .unwrap();
        assert_eq!(
            set,
            Some(Some(vec![
                "mcp.mcp-demo.*".to_string(),
                "fs.read".to_string()
            ]))
        );
        assert!(parse_pinned_setting(&json!({"pinned": ["nope.tool"]})).is_err());
        assert!(parse_pinned_setting(&json!({"pinned": "fs.read"})).is_err());
    }

    #[test]
    fn extra_tool_caps_are_known_and_never_include_mcp() {
        let catalog: std::collections::BTreeSet<&str> =
            harnessos_toolhub::names().into_iter().collect();
        let mut covered: std::collections::BTreeSet<&str> =
            harnessos_agent_core::manifest::ALL_TOOLS
                .iter()
                .copied()
                .collect();
        for name in AGENT_EXTRA_TOOL_CAPS {
            assert!(*name != "mcp.*", "MCP must be an explicit operator grant");
            assert!(
                catalog.contains(name) || *name == "system.netd",
                "unknown extra cap {name}"
            );
            if *name != "system.netd" {
                covered.insert(name);
            }
        }
        assert_eq!(
            covered, catalog,
            "catalog drift: DEFINITIONS must equal ALL_TOOLS ∪ AGENT_EXTRA_TOOL_CAPS"
        );
        assert!(!regular_catalog_tools()
            .iter()
            .any(|tool| tool.starts_with("mcp.")));
    }

    #[test]
    fn in_memory_manager_is_empty_and_safe() {
        let manager = AgentManager::in_memory();
        assert_eq!(manager.list_json(), json!([]));
        assert!(manager
            .inspect_json(&AgentId::parse("a-missing").unwrap())
            .is_err());
    }

    #[test]
    fn builtin_app_manager_resolves_without_catalog_copy() {
        let manager = AgentManager::in_memory();
        let id = AgentId::parse("a-app-manager").unwrap();
        let manifest = manager
            .manifest_for(&id)
            .expect("manifest lookup")
            .expect("built-in app-manager manifest");
        assert_eq!(manifest.metadata.name, "app-manager");
        assert_eq!(manifest.spec.security.egress, "allowlist");
        let models = manager.agent_models_json();
        assert!(models
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["agent"] == "a-app-manager"));
    }

    #[test]
    fn builtin_system_agents_cannot_be_removed() {
        let mut manager = AgentManager::in_memory();
        for raw in ["a-assistant", "a-app-manager"] {
            let id = AgentId::parse(raw).unwrap();
            let err = manager.remove_agent(&id).unwrap_err();
            assert!(err.contains("cannot be removed"), "{raw}: {err}");
        }
    }

    #[test]
    fn chat_rpc_forwards_traceparent() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let socket = std::env::temp_dir().join(format!("harness-chat-{nanos}.sock"));
        let listener = UnixListener::bind(&socket).unwrap();
        let traceparent = "00-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-bbbbbbbbbbbbbbbb-01";
        let expected = traceparent.to_string();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.contains(&expected), "{line}");
            let response = json!({"jsonrpc":"2.0","id":1,"result":{"status":"final"}});
            stream
                .write_all(format!("{response}\n").as_bytes())
                .unwrap();
        });
        let result = rpc_chat_session(&socket, "hi", Some(traceparent), None).unwrap();
        assert_eq!(result["status"], "final");
        handle.join().unwrap();
        let _ = std::fs::remove_file(socket);
    }

    #[test]
    fn token_model_capability_grants_model_access_without_pinning() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let caps = caps_with_model_access(&assistant.spec.capabilities);
        let models: Vec<&str> = caps
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Model { profile, .. } => Some(profile.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(models, vec!["*"]);
        assert!(
            caps.as_slice()
                .iter()
                .any(|cap| matches!(cap, Capability::Spawn { .. })),
            "spawn cap must survive the model capability rewrite"
        );
        assert!(caps
            .as_slice()
            .iter()
            .any(|cap| matches!(cap, Capability::Tool { name } if name == "calc")));
    }

    #[test]
    fn agents_without_model_keep_caps_unchanged() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let no_model = CapabilitySet::new(
            assistant
                .spec
                .capabilities
                .as_slice()
                .iter()
                .filter(|cap| !matches!(cap, Capability::Model { .. }))
                .cloned()
                .collect(),
        );
        let caps = caps_with_model_access(&no_model);
        let models = caps
            .as_slice()
            .iter()
            .filter(|cap| matches!(cap, Capability::Model { .. }))
            .count();
        assert_eq!(models, 0);
        assert_eq!(caps.as_slice().len(), no_model.as_slice().len());
    }

    #[test]
    fn spawn_capability_advertises_orchestration_tools() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let assistant_tools = allowed_tools_for(&assistant);
        for name in [
            "agent.list",
            "agent.wait",
            "agent.interrupt",
            "agent.spawn",
            "agent.call",
            "agent.stop",
        ] {
            assert!(
                assistant_tools.iter().any(|tool| tool == name),
                "assistant must see {name}, got {assistant_tools:?}"
            );
        }
        assert!(assistant_tools.iter().any(|tool| tool == "calc"));

        // Workers hold no spawn cap, so they must not see the tools at all.
        let worker_tools = allowed_tools_for(&worker);
        assert!(!worker_tools.iter().any(|tool| tool.starts_with("agent.")));

        // An explicit tool entry must not be duplicated by the spawn mapping.
        let mut with_entry = assistant.clone();
        let mut caps = assistant.spec.capabilities.as_slice().to_vec();
        if !caps
            .iter()
            .any(|cap| matches!(cap, Capability::Tool { name } if name == "agent.spawn"))
        {
            caps.push(Capability::Tool {
                name: "agent.spawn".to_string(),
            });
        }
        with_entry.spec.capabilities = harnessos_agent_core::CapabilitySet::new(caps);
        let tools = allowed_tools_for(&with_entry);
        assert_eq!(
            tools
                .iter()
                .filter(|tool| tool.as_str() == "agent.spawn")
                .count(),
            1
        );
    }

    #[test]
    fn sh_agents_use_dynamic_regular_tools_and_signed_critical_core() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let assistant_tools = allowed_tools_for(&assistant);
        assert!(assistant_tools.iter().any(|tool| tool == "memory.search"));
        assert!(assistant_tools.iter().any(|tool| tool == "memory.recall"));
        assert!(assistant_tools.iter().any(|tool| tool == "agent.spawn"));
        // agent.define is part of the spawn family (agentd token_allows_tool):
        // the assistant may propose a draft, but agentd keeps it approval-
        // gated and only a-app-manager auto-approves. App installation stays
        // app-manager-only.
        assert!(assistant_tools.iter().any(|tool| tool == "agent.define"));
        assert!(assistant_tools.iter().any(|tool| tool == "storage.cleanup"));
        assert!(!assistant_tools.iter().any(|tool| tool == "app.install"));
        assert!(!assistant_tools.iter().any(|tool| tool == "pkg.install"));

        let manager = app_manager_manifest(&worker).unwrap();
        let manager_tools = allowed_tools_for(&manager);
        for name in ["app.install", "app.update", "app.remove", "agent.define"] {
            assert!(manager_tools.iter().any(|tool| tool == name), "{name}");
        }
        assert!(manager_tools.iter().any(|tool| tool == "memory.search"));
    }

    #[test]
    fn package_override_canonicalizes_granular_mcp_grants() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let signed: Vec<String> = assistant
            .spec
            .capabilities
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Tool { name } => Some(name.clone()),
                _ => None,
            })
            .collect();
        let selected = vec![
            "fs.read".to_string(),
            "mcp.mcp-demo".to_string(),
            "mcp.other.echo".to_string(),
        ];
        let tools = dynamic_tools_for("assistant", &signed, Some(&selected));
        assert!(tools.iter().any(|tool| tool == "fs.read"));
        assert!(
            tools.iter().any(|tool| tool == "mcp.mcp-demo.*"),
            "{tools:?}"
        );
        assert!(
            tools.iter().any(|tool| tool == "mcp.other.echo"),
            "{tools:?}"
        );
    }

    #[test]
    fn package_regular_tool_override_cannot_grant_critical_tools() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let signed: Vec<String> = assistant
            .spec
            .capabilities
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Tool { name } => Some(name.clone()),
                _ => None,
            })
            .collect();
        let selected = vec!["fs.read".to_string(), "mcp.*".to_string()];
        let tools = dynamic_tools_for("assistant", &signed, Some(&selected));
        assert!(tools.iter().any(|tool| tool == "fs.read"));
        assert!(tools.iter().any(|tool| tool == "mcp.*"));
        assert!(tools.iter().any(|tool| tool == "agent.spawn"));
        assert!(!tools.iter().any(|tool| tool == "memory.search"));
        assert!(!tools.iter().any(|tool| tool == "app.install"));
        let manager_signed: Vec<String> = app_manager_manifest(&worker)
            .unwrap()
            .spec
            .capabilities
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Tool { name } => Some((*name).to_string()),
                _ => None,
            })
            .collect();
        let manager_tools = dynamic_tools_for("app-manager", &manager_signed, Some(&selected));
        assert!(manager_tools.iter().any(|tool| tool == "app.install"));
        assert!(manager_tools.iter().any(|tool| tool == "agent.define"));
        assert!(!manager_tools.iter().any(|tool| tool == "memory.search"));
    }

    #[test]
    fn app_manager_token_caps_include_regular_and_critical_tools() {
        let worker = worker_coder_manifest().unwrap();
        let manager = app_manager_manifest(&worker).unwrap();
        let acb = manager
            .to_acb(
                AgentId::parse("a-app-manager").unwrap(),
                harnessos_agent_core::ContextId::parse("ctx-app-manager").unwrap(),
                harnessos_agent_core::TraceId::parse("t-app-manager").unwrap(),
            )
            .unwrap();
        let caps = token_caps_for(&acb, Origin::Package);
        let tools: Vec<&str> = caps
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Tool { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        for name in [
            "skill",
            "app.verify",
            "agent.define",
            "app.install",
            "memory.search",
        ] {
            assert!(tools.contains(&name), "missing {name}: {tools:?}");
        }
    }

    #[test]
    fn local_agent_tools_come_only_from_manifest() {
        let mut local = worker_coder_manifest().unwrap();
        local.metadata.origin = Origin::Local;
        let tools = allowed_tools_for(&local);
        // Runtime extras are only for signed package agents; local T3 settings
        // (the manifest tool checkboxes) are authoritative.
        assert!(!tools.iter().any(|tool| tool == "memory.read"), "{tools:?}");
        assert!(!tools.iter().any(|tool| tool == "skill"), "{tools:?}");

        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let package_tools = allowed_tools_for(&assistant);
        assert!(package_tools.iter().any(|tool| tool == "memory.read"));
    }

    #[test]
    fn agent_define_from_agent_installs_local_t3_manifest() {
        let _env_guard = LOCAL_PUB_ENV_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("harness-forge-{nanos}"));
        fs::create_dir_all(root.join("manifests")).unwrap();
        let seed = [7u8; 32];
        let public_hex = hex_lower(&harnessos_oci::public_key_from_seed(&seed));
        let pub_path = root.join("agent-local.pub");
        fs::write(&pub_path, format!("{public_hex}\n")).unwrap();
        std::env::set_var("HARNESSOS_LOCAL_AGENT_PUB", &pub_path);

        let mut manager = AgentManager::in_memory();
        manager.state_dir = root.clone();
        manager.catalog_dir = root.join("manifests");
        manager.local_signer = Some(LocalSigner {
            seed,
            public_hex: public_hex.clone(),
        });
        let caller = AgentId::parse("a-assistant").unwrap();
        let value = manager
            .define_from_agent(
                &caller,
                &json!({
                    "name": "test-worker",
                    "goal": "Do a bounded job inside the work directory",
                    "tools": ["fs.read", "fs.write"],
                    "paths": ["/work"],
                    "spawn": true
                }),
            )
            .unwrap();
        assert_eq!(value["id"], json!("a-test-worker"));
        assert_eq!(value["spawnable"], json!(true));
        let installed = manager.catalog_json();
        assert_eq!(installed[0]["origin"], json!("local"));
        assert_eq!(installed[0]["trust"], json!("T3"));
        assert_eq!(installed[0]["exposure"], json!("none"));
        let digest =
            harnessos_agent_core::Digest::parse(value["digest"].as_str().unwrap()).unwrap();
        assert!(manager.has_spawn_grant(&caller, &digest));

        // Operator-reserved tools remain un-grantable even when the built-in
        // assistant holds every ordinary tool cap.
        let err = manager
            .define_from_agent(
                &caller,
                &json!({
                    "name": "pkg-worker",
                    "goal": "Install a package from a draft",
                    "tools": ["pkg.install"],
                    "paths": ["/work"]
                }),
            )
            .unwrap_err();
        assert!(err.contains("reserved"), "{err}");

        std::env::remove_var("HARNESSOS_LOCAL_AGENT_PUB");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn promote_local_refreshes_the_running_process_manifest() {
        let _env_guard = LOCAL_PUB_ENV_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("harness-promote-{nanos}"));
        fs::create_dir_all(root.join("manifests")).unwrap();
        let seed = [11u8; 32];
        let public_hex = hex_lower(&harnessos_oci::public_key_from_seed(&seed));
        let pub_path = root.join("agent-local.pub");
        fs::write(&pub_path, format!("{public_hex}\n")).unwrap();
        std::env::set_var("HARNESSOS_LOCAL_AGENT_PUB", &pub_path);

        let mut manager = AgentManager::in_memory();
        manager.state_dir = root.clone();
        manager.catalog_dir = root.join("manifests");
        manager.local_signer = Some(LocalSigner { seed, public_hex });
        let caller = AgentId::parse("a-assistant").unwrap();
        let value = manager
            .define_from_agent(
                &caller,
                &json!({
                    "name": "promo-worker",
                    "goal": "Do a bounded job inside the work directory",
                    "tools": ["fs.read"],
                    "paths": ["/work"]
                }),
            )
            .unwrap();
        let id = AgentId::parse(value["id"].as_str().unwrap()).unwrap();
        let installed = manager.load_installed(&id).unwrap().unwrap();
        assert_eq!(installed.spec.exposure, Exposure::None);

        // Simulate a running process that still holds the pre-promote
        // manifest copy, exactly like `agent spawn` before `agent promote`.
        let child = Command::new("sh")
            .arg("-c")
            .arg("sleep 5")
            .spawn()
            .expect("spawn helper");
        manager.processes.insert(
            id.clone(),
            AgentProcess {
                child,
                cgroup: PathBuf::new(),
                socket: PathBuf::new(),
                state_dir: PathBuf::new(),
                manifest: installed,
                role_label: "user".to_string(),
                intentional_stop: false,
            },
        );

        let promoted = manager.promote_local(&id, "user").unwrap();
        assert_eq!(promoted["exposure"], json!("user"));
        // `manifest_for` prefers the running process copy: it must now see
        // exposure=user, otherwise `agent use` refuses the fresh promote.
        let visible = manager.manifest_for(&id).unwrap().unwrap();
        assert_eq!(visible.spec.exposure, Exposure::User);

        if let Some(mut process) = manager.processes.remove(&id) {
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
        std::env::remove_var("HARNESSOS_LOCAL_AGENT_PUB");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn spawn_grants_are_scoped_expiring_and_revocable() {
        let mut manager = AgentManager::in_memory();
        let worker = worker_coder_manifest().unwrap();
        let parent = AgentId::parse("a-assistant").unwrap();
        let digest = worker.metadata.digest.clone();
        manager.add_spawn_grant(&parent, &digest, "worker-coder", "approval-1");
        assert!(manager.has_spawn_grant(&parent, &digest));
        assert!(!manager.has_spawn_grant(&AgentId::parse("a-other").unwrap(), &digest));

        // Expired grants are ignored and pruned from the listing.
        manager.spawn_grants[0].expires_ms = 1;
        assert!(!manager.has_spawn_grant(&parent, &digest));
        assert_eq!(manager.spawn_grants_json(Some(parent.as_str())), json!([]));

        manager.add_spawn_grant(&parent, &digest, "worker-coder", "approval-2");
        assert_eq!(manager.revoke_spawn_grants(Some(parent.as_str()), None), 1);
        assert!(!manager.has_spawn_grant(&parent, &digest));
    }

    #[test]
    fn resolve_installed_resolves_builtin_and_rejects_unknown() {
        let manager = AgentManager::in_memory();
        let worker = manager.resolve_installed("worker-coder").unwrap();
        assert_eq!(worker.metadata.name, "worker-coder");
        assert_eq!(
            manager
                .resolve_installed("a-assistant")
                .unwrap()
                .metadata
                .name,
            "assistant"
        );
        assert_eq!(
            manager
                .resolve_installed("assistant")
                .unwrap()
                .metadata
                .name,
            "assistant"
        );
        assert_eq!(
            manager
                .resolve_installed("a-app-manager")
                .unwrap()
                .metadata
                .name,
            "app-manager"
        );
        assert_eq!(
            manager
                .resolve_installed("app-manager")
                .unwrap()
                .metadata
                .name,
            "app-manager"
        );
        assert!(manager.resolve_installed("a-missing").is_err());
        assert!(manager
            .resolve_installed(
                "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            )
            .is_err());
    }

    #[test]
    fn in_memory_stop_is_idempotent() {
        let mut manager = AgentManager::in_memory();
        manager.stop().unwrap();
        manager.stop().unwrap();
    }

    fn register_agent(manager: &mut AgentManager, id: &str, restart: RestartPolicy) -> AgentId {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let agent_id = AgentId::parse(id).unwrap();
        let context = harnessos_agent_core::ContextId::parse(format!("ctx-{id}")).unwrap();
        let trace = harnessos_agent_core::TraceId::parse(format!("t-{id}")).unwrap();
        let mut acb = assistant.to_acb(agent_id.clone(), context, trace).unwrap();
        acb.restart = restart;
        manager.registry.insert(acb).unwrap();
        agent_id
    }

    #[test]
    fn restart_backoff_is_tracked_per_agent() {
        let mut manager = AgentManager::in_memory();
        manager.intentional_stop = false;
        let exponential = RestartPolicy::Exponential {
            max_restarts: 5,
            base_ms: 500,
        };
        let a = register_agent(&mut manager, "a-assistant", exponential);
        let b = register_agent(&mut manager, "a-other", exponential);
        let once = register_agent(
            &mut manager,
            "a-once",
            RestartPolicy::NTimes { max_restarts: 1 },
        );
        let never = register_agent(&mut manager, "a-worker-1", RestartPolicy::Never);

        manager.schedule_restart(&a);
        manager.schedule_restart(&a);
        manager.schedule_restart(&b);
        manager.schedule_restart(&once);
        manager.schedule_restart(&once);
        manager.schedule_restart(&never);

        let state_a = manager.restarts.get(&a).expect("a scheduled");
        let state_b = manager.restarts.get(&b).expect("b scheduled");
        // Each agent owns its attempt counter: a was rescheduled twice, b once.
        assert_eq!(state_a.attempts, 2);
        assert_eq!(state_b.attempts, 1);
        // Exponential backoff grows with the per-agent attempt count
        // (base<<shift): a's second arming waits longer than b's first.
        assert!(state_a.next_restart.expect("a timer") > state_b.next_restart.expect("b timer"));
        // A capped policy stops arming after its budget.
        assert_eq!(manager.restarts.get(&once).expect("once armed").attempts, 1);
        // `Never` agents are never scheduled at all.
        assert!(!manager.restarts.contains_key(&never));
    }

    #[test]
    fn approve_uses_the_registered_agent_socket() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let socket = std::env::temp_dir().join(format!("harness-approve-{nanos}.sock"));
        let listener = UnixListener::bind(&socket).unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.contains("\"method\":\"approve\""), "{line}");
            assert!(line.contains("s-42"), "{line}");
            let response = json!({"jsonrpc":"2.0","id":1,"result":{"status":"approved"}});
            stream
                .write_all(format!("{response}\n").as_bytes())
                .unwrap();
        });
        let mut manager = AgentManager::in_memory();
        manager.intentional_stop = false;
        let worker = worker_coder_manifest().unwrap();
        let manifest = assistant_manifest(&worker).unwrap();
        let id = AgentId::parse("a-worker-1").unwrap();
        let context = harnessos_agent_core::ContextId::parse("ctx-worker").unwrap();
        let trace = harnessos_agent_core::TraceId::parse("t-worker").unwrap();
        let acb = manifest.to_acb(id.clone(), context, trace).unwrap();
        let child = Command::new("sh")
            .arg("-c")
            .arg("sleep 5")
            .spawn()
            .expect("spawn helper");
        manager.processes.insert(
            id.clone(),
            AgentProcess {
                child,
                cgroup: PathBuf::new(),
                socket: socket.clone(),
                state_dir: PathBuf::new(),
                manifest,
                role_label: "worker".to_string(),
                intentional_stop: false,
            },
        );
        let _ = acb;

        // The generic approve finds the process socket by agent id.
        let value = manager.approve(&id, "s-42", true, None, None).unwrap();
        assert_eq!(value["status"], "approved");
        handle.join().unwrap();

        // A non-default agent without a live process has no socket.
        let ghost = AgentId::parse("a-ghost").unwrap();
        assert!(manager.approve(&ghost, "s-1", true, None, None).is_err());

        if let Some(mut process) = manager.processes.remove(&id) {
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
        let _ = std::fs::remove_file(socket);
    }

    #[test]
    fn agent_token_caps_roundtrip_include_system_netd() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let id = AgentId::parse("a-assistant").unwrap();
        let context = harnessos_agent_core::ContextId::parse("ctx-assistant").unwrap();
        let trace = harnessos_agent_core::TraceId::parse("t-assistant").unwrap();
        let acb = assistant.to_acb(id, context, trace).unwrap();
        let token = CapabilityToken::new(
            acb.id.as_str(),
            acb.generation.get(),
            now_ms() + 60_000,
            token_caps_for(&acb, Origin::Package),
        )
        .unwrap();
        let key = [9u8; 32];
        let encoded = mint(&key, &token).unwrap();
        let verified = harnessos_cap_token::verify(&key, &encoded, now_ms()).unwrap();
        // S1 tail: net.status is authorised by the `system.netd` role cap.
        assert!(verified.has_tool("system.netd"));
        // Manifest caps survive; MCP is absent unless the operator grants it.
        assert!(verified.has_tool("calc"));
        assert!(!verified.has_tool("mcp.echo.echo"));
        assert!(verified
            .caps
            .as_slice()
            .iter()
            .any(|cap| matches!(cap, Capability::Spawn { .. })));
        // A cap listed twice by the manifest is not duplicated by the extras.
        let calc = verified
            .caps
            .as_slice()
            .iter()
            .filter(|cap| matches!(cap, Capability::Tool { name } if name == "calc"))
            .count();
        assert_eq!(calc, 1);
    }

    #[test]
    fn dependency_version_and_presence_checks() {
        assert!(version_satisfies(None, "1.0.0").unwrap());
        assert!(version_satisfies(Some("^1.2.0"), "1.5.0").unwrap());
        assert!(!version_satisfies(Some("^2.0.0"), "1.5.0").unwrap());
        assert!(version_satisfies(Some("not-a-version"), "1.0.0").is_err());
        assert!(ensure_installed_dependency("runtime", "missing", None, &[]).is_err());
        assert!(ensure_installed_dependency(
            "runtime",
            "rust",
            Some("^1.90.0"),
            &["1.92.0".to_string()]
        )
        .is_ok());
        assert!(ensure_installed_dependency(
            "runtime",
            "rust",
            Some("^1.99.0"),
            &["1.92.0".to_string()]
        )
        .is_err());
    }

    #[test]
    fn network_override_roundtrip_specific_and_wildcard() {
        let base = std::env::temp_dir().join(format!("harness-network-test-{}", now_ms()));
        let specific = vec![
            "static.rust-lang.org:443".to_string(),
            "wttr.in:443".to_string(),
        ];
        let caps = parse_network_entries(&specific).unwrap();
        let canonical: Vec<String> = caps.iter().filter_map(network_entry).collect();
        assert_eq!(canonical, specific);
        write_network_override(&base, "a-assistant", &canonical).unwrap();
        let read = read_network_override(&base, "a-assistant")
            .unwrap()
            .expect("override");
        assert_eq!(read.len(), 2);
        assert!(read.iter().any(|cap| matches!(
            cap,
            Capability::Net { host, port: 443, .. } if host == "static.rust-lang.org"
        )));

        let wildcard = parse_network_entries(&["*".to_string()]).unwrap();
        assert!(matches!(
            wildcard.as_slice(),
            [Capability::Net { host, port: 0, .. }] if host == "*"
        ));
        write_network_override(&base, "a-app-manager", &["*".to_string()]).unwrap();
        let read = read_network_override(&base, "a-app-manager")
            .unwrap()
            .expect("wildcard override");
        assert!(matches!(
            read.as_slice(),
            [Capability::Net { host, port: 0, .. }] if host == "*"
        ));
        assert!(parse_network_entries(&["example.com:0".to_string()]).is_err());
        assert!(parse_network_entries(&["*:443".to_string()]).is_err());
        // Built-in defaults: assistant and app-manager get wildcard when no
        // override and no manifest network; other agents keep the manifest.
        let _ = fs::remove_file(network_override_path(&base, "a-assistant"));
        let _ = fs::remove_file(network_override_path(&base, "a-app-manager"));
        let default = effective_network_override(&base, "a-assistant", false)
            .unwrap()
            .expect("assistant default");
        assert!(matches!(
            default.as_slice(),
            [Capability::Net { host, port: 0, .. }] if host == "*"
        ));
        assert!(effective_network_override(&base, "a-worker", false)
            .unwrap()
            .is_none());
        assert!(effective_network_override(&base, "a-app-manager", true)
            .unwrap()
            .is_none());
        let parent_caps = CapabilitySet::new(vec![Capability::Tool {
            name: "http.fetch".to_string(),
        }]);
        let delegated = caps_with_effective_network(&base, "a-app-manager", &parent_caps).unwrap();
        assert!(delegated
            .as_slice()
            .iter()
            .any(|cap| matches!(cap, Capability::Net { host, port: 0, .. } if host == "*")));
        let child = Capability::Net {
            host: "github.com".to_string(),
            port: 443,
            proto: harnessos_agent_core::cap::NetProto::Tcp,
        };
        assert!(child.covered_by(
            &delegated
                .as_slice()
                .iter()
                .find(|cap| matches!(cap, Capability::Net { .. }))
                .unwrap()
                .clone()
        ));

        // Skills policy: absent means all; explicit list filters; empty hides.
        assert!(read_skills_policy(&base, "a-assistant").unwrap().is_none());
        write_skills_policy(
            &base,
            "a-assistant",
            &[
                "harnessos-basics".to_string(),
                "harnessos-app-manager".to_string(),
            ],
        )
        .unwrap();
        let stored = read_skills_policy(&base, "a-assistant")
            .unwrap()
            .expect("skills override");
        assert_eq!(stored, vec!["harnessos-basics", "harnessos-app-manager"]);
        write_skills_policy(&base, "a-assistant", &[]).unwrap();
        assert_eq!(
            read_skills_policy(&base, "a-assistant").unwrap(),
            Some(Vec::new())
        );
        assert_eq!(validate_skill_list(&["*".to_string()]).unwrap(), vec!["*"]);
        assert!(validate_skill_list(&["bad/skill".to_string()]).is_err());

        // Developer policy MCP catalog is the only source of MCP grants for
        // independent applications; unrelated servers stay denied.
        crate::developer::write_policy(
            &base,
            "a-app-manager",
            &crate::developer::DeveloperPolicy {
                developer: true,
                mcp_servers: vec!["mcp-demo".to_string()],
                ..crate::developer::DeveloperPolicy::default()
            },
        )
        .unwrap();
        let parent = CapabilitySet::new(vec![Capability::Tool {
            name: "http.fetch".to_string(),
        }]);
        let with_mcp = caps_with_developer_grants(&base, "a-app-manager", &parent).unwrap();
        let allowed = CapabilitySet::new(vec![Capability::Tool {
            name: "mcp.mcp-demo.weather".to_string(),
        }]);
        assert!(allowed.is_subset_of(&with_mcp));
        let denied = CapabilitySet::new(vec![Capability::Tool {
            name: "mcp.other.tool".to_string(),
        }]);
        assert!(!denied.is_subset_of(&with_mcp));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn package_agent_settings_are_saved_as_operator_override() {
        let base = std::env::temp_dir().join(format!("harness-override-test-{}", now_ms()));
        fs::create_dir_all(&base).unwrap();
        // in_memory() keeps the test off the runtime paths: new_with_default
        // creates the cap key under /run/harness, which an unprivileged CI
        // runner cannot write.
        let mut manager = AgentManager::in_memory();
        manager.state_dir = base.clone();
        manager.catalog_dir = base.join("manifests");
        let id = AgentId::parse("a-app-manager").unwrap();
        let before = manager.settings_json(&id).unwrap();
        assert_eq!(before["editable"], json!(false));
        assert_eq!(before["override_editable"], json!(true));
        let updated = manager
            .update_local_agent(
                &id,
                &json!({
                    "goal": "Updated app manager operator goal",
                    "access": "workspace",
                    "limits": {"cpu_ms": 5000, "mem_mb": 256},
                }),
            )
            .unwrap();
        assert_eq!(updated["override_editable"], json!(true));
        let after = manager.settings_json(&id).unwrap();
        assert_eq!(after["editable"], json!(false));
        assert_eq!(after["override_editable"], json!(true));
        assert_eq!(
            after["manifest"]["spec"]["goal"],
            json!("Updated app manager operator goal")
        );
        assert_eq!(after["manifest"]["spec"]["access"], json!("workspace"));
        assert_eq!(
            after["manifest"]["spec"]["resources"]["cpu_ms"],
            json!(5000)
        );
        assert_eq!(after["manifest"]["spec"]["resources"]["mem_mb"], json!(256));
        // Validation still applies to overrides.
        assert!(manager
            .update_local_agent(&id, &json!({"lifecycle": "forever"}))
            .is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migration_backup_preserves_legacy_state() {
        // prepare_assistant_state chowns to the agent uid; only root can run
        // this test (CI runs inside the Linux workspace container).
        if unsafe { libc::geteuid() } != 0 {
            return;
        }
        let base = std::env::temp_dir().join(format!("harness-migration-test-{}", now_ms()));
        let dir = base.join("agents/a-assistant");
        fs::create_dir_all(base.join("transcripts")).unwrap();
        fs::write(base.join("sessions.db"), b"db").unwrap();
        fs::write(base.join("transcripts/s1.jsonl"), b"tx").unwrap();
        prepare_assistant_state(&base, &dir).unwrap();
        assert_eq!(fs::read(dir.join("sessions.db")).unwrap(), b"db");
        assert_eq!(fs::read(dir.join("transcripts/s1.jsonl")).unwrap(), b"tx");
        let backups = fs::read_dir(&base)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("migration-backup-")
            })
            .collect::<Vec<_>>();
        assert_eq!(backups.len(), 1);
        let backup = backups[0].path();
        assert_eq!(fs::read(backup.join("sessions.db")).unwrap(), b"db");
        assert_eq!(
            fs::read(backup.join("transcripts/s1.jsonl")).unwrap(),
            b"tx"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
