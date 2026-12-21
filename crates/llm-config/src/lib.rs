//! Shared LLM profile loading for HarnessOS.
//!
//! The OS ships *protocol adapters* (`local`, `openai`, `anthropic`, `gemini`)
//! and a minimal base config (`/etc/llmgw.json`) that keeps only the local
//! engine and the `deepseek` test default. Everything else is user data:
//!
//! - `/etc/llmgw.json` — base config, owned by the image (slot rootfs);
//! - `/var/lib/harness/llm/profiles.json` — overlay with user profiles, state
//!   partition, survives A/B updates;
//! - `/var/lib/harness/llm/<name>.key` — secrets (path only in the profile);
//! - `/var/lib/harness/llm-active` — system active profile.
//!
//! A profile is "installed" when the model is really reachable: the local GGUF
//! exists, or a cloud profile has a key file and an explicit egress grant.
//! Only installed profiles are shown by the UI/CLI and used as defaults.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG: &str = "/etc/llmgw.json";
pub const DEFAULT_PROFILES: &str = "/var/lib/harness/llm/profiles.json";
pub const DEFAULT_ACTIVE: &str = "/var/lib/harness/llm-active";
pub const HARNESS_TOML: &str = "/etc/harness.toml";
pub const DEFAULT_LOCAL_MODEL: &str = "/models/model.gguf";
pub const DEFAULT_STATE_ROOT: &str = "/var/lib/harness";
pub const AGENT_MODEL_DIR: &str = "agent-model";
pub const SESSION_MODEL_DIR: &str = "session-model";

/// Root of mutable HarnessOS state. Services launched by the image use the
/// default; unit tests and tools may override it explicitly.
pub fn state_root() -> PathBuf {
    std::env::var("HARNESSOS_STATE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_STATE_ROOT))
}

fn valid_state_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Validate an agent id used in a state path.
pub fn validate_agent_id(value: &str) -> Result<(), String> {
    if valid_state_id(value) {
        Ok(())
    } else {
        Err(format!("invalid agent id '{value}'"))
    }
}

/// Validate a session id used in a state path.
pub fn validate_session_id(value: &str) -> Result<(), String> {
    if valid_state_id(value) {
        Ok(())
    } else {
        Err(format!("invalid session id '{value}'"))
    }
}

/// Root-owned per-agent default model file:
/// `<state>/agent-model/<agent>`.
pub fn agent_model_path(state_root: &Path, agent: &str) -> Result<PathBuf, String> {
    validate_agent_id(agent)?;
    Ok(state_root.join(AGENT_MODEL_DIR).join(agent))
}

/// Read the agent's default model profile (if explicitly configured).
pub fn read_agent_default_profile(state_root: &Path, agent: &str) -> Option<String> {
    let path = agent_model_path(state_root, agent).ok()?;
    let text = fs::read_to_string(path).ok()?;
    let profile = text.trim();
    if profile.is_empty() {
        None
    } else {
        Some(profile.to_string())
    }
}

/// Atomically persist the agent's default model profile (root-owned, 0600).
pub fn write_agent_default_profile(
    state_root: &Path,
    agent: &str,
    profile: &str,
) -> Result<(), String> {
    if profile.is_empty()
        || profile.len() > 64
        || !profile.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
    {
        return Err(format!("invalid profile name '{profile}'"));
    }
    let path = agent_model_path(state_root, agent)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("create {}: {err}", parent.display()))?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    write_atomic_private(&path, format!("{profile}\n").as_bytes())
}

/// Per-session selected model, stored outside the agent's writable state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionModel {
    pub profile: String,
    pub source: String,
}

/// Root-owned per-session model file:
/// `<state>/session-model/<agent>/<session>`.
pub fn session_model_path(
    state_root: &Path,
    agent: &str,
    session: &str,
) -> Result<PathBuf, String> {
    validate_agent_id(agent)?;
    validate_session_id(session)?;
    Ok(state_root.join(SESSION_MODEL_DIR).join(agent).join(session))
}

/// Read the operator-selected model for a session.
pub fn read_session_model(state_root: &Path, agent: &str, session: &str) -> Option<SessionModel> {
    let path = session_model_path(state_root, agent, session).ok()?;
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if let Some(profile) = value["profile"].as_str().filter(|p| !p.is_empty()) {
            return Some(SessionModel {
                profile: profile.to_string(),
                source: value["source"].as_str().unwrap_or("user").to_string(),
            });
        }
    }
    // Compatibility with a plain-text file written by older tools.
    Some(SessionModel {
        profile: trimmed.to_string(),
        source: "user".to_string(),
    })
}

/// Atomically persist a session's selected model (root-owned, 0600).
pub fn write_session_model(
    state_root: &Path,
    agent: &str,
    session: &str,
    profile: &str,
    source: &str,
) -> Result<(), String> {
    if profile.is_empty()
        || profile.len() > 64
        || !profile.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
    {
        return Err(format!("invalid profile name '{profile}'"));
    }
    if source != "agent_default" && source != "user" {
        return Err(format!("invalid model source '{source}'"));
    }
    let path = session_model_path(state_root, agent, session)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("create {}: {err}", parent.display()))?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let body = serde_json::json!({
        "profile": profile,
        "source": source,
    })
    .to_string();
    write_atomic_private(&path, format!("{body}\n").as_bytes())
}

fn strip_revision(profile: &Value) -> Value {
    let mut value = profile.clone();
    if let Some(object) = value.as_object_mut() {
        object.remove("revision");
    }
    value
}

fn write_atomic_private(path: &Path, body: &[u8]) -> Result<(), String> {
    let temp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&temp, body).map_err(|err| format!("write {}: {err}", temp.display()))?;
    fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", temp.display()))?;
    fs::rename(&temp, path).map_err(|err| format!("rename {}: {err}", path.display()))
}

const PROTOCOLS: [&str; 5] = ["local", "dmr", "openai", "anthropic", "gemini"];

/// Merged view of the gateway configuration.
#[derive(Debug, Clone)]
pub struct Effective {
    /// Base config with `profiles` replaced by the merged set.
    pub config: Value,
    /// Merged profiles (base first, then overlay overrides).
    pub profiles: BTreeMap<String, Value>,
    /// Raw active name: `llm-active`, else `default`.
    pub active: Option<String>,
    /// Non-fatal problems (bad overlay entries, ignored overrides).
    pub errors: Vec<String>,
}

impl Effective {
    pub fn profile(&self, name: &str) -> Option<&Value> {
        self.profiles.get(name)
    }

    /// Active profile filtered to installed profiles.
    ///
    /// Chain: active -> default -> fallback -> first installed (name order).
    pub fn active_installed(&self, local_model: &Path) -> Option<String> {
        let mut candidates: Vec<&str> = Vec::new();
        if let Some(active) = self.active.as_deref() {
            candidates.push(active);
        }
        for key in ["default", "fallback"] {
            if let Some(name) = self.config[key].as_str() {
                candidates.push(name);
            }
        }
        for name in candidates {
            if self
                .profiles
                .get(name)
                .is_some_and(|profile| is_installed(profile, local_model))
            {
                return Some(name.to_string());
            }
        }
        self.profiles
            .iter()
            .find(|(_, profile)| is_installed(profile, local_model))
            .map(|(name, _)| name.clone())
    }
}

/// Load `config_path` and its overlay.
pub fn load(config_path: &str) -> Result<Effective, String> {
    let text = fs::read_to_string(config_path)
        .map_err(|err| format!("cannot read {config_path}: {err}"))?;
    let config: Value =
        serde_json::from_str(&text).map_err(|err| format!("invalid {config_path}: {err}"))?;
    let overlay_path = overlay_path(&config);
    load_merged(config, &overlay_path)
}

fn overlay_path(config: &Value) -> PathBuf {
    std::env::var("HARNESSOS_LLMGW_PROFILES")
        .map(PathBuf::from)
        .ok()
        .or_else(|| config["profiles_file"].as_str().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PROFILES))
}

fn load_merged(mut config: Value, overlay_path: &Path) -> Result<Effective, String> {
    let mut profiles: BTreeMap<String, Value> = BTreeMap::new();
    let mut errors = Vec::new();
    let mut overlay_thinking: Option<bool> = None;

    if let Some(base) = config["profiles"].as_object() {
        for (name, profile) in base {
            match validate(name, profile) {
                Ok(()) => {
                    profiles.insert(name.clone(), profile.clone());
                }
                Err(err) => {
                    return Err(format!("profile '{name}' in base config: {err}"));
                }
            }
        }
    }

    if let Ok(text) = fs::read_to_string(overlay_path) {
        match serde_json::from_str::<Value>(&text) {
            Ok(overlay) => {
                if let Some(thinking) = overlay["thinking"].as_bool() {
                    overlay_thinking = Some(thinking);
                }
                if let Some(entries) = overlay["profiles"].as_object() {
                    for (name, profile) in entries {
                        if name == "local" {
                            errors.push(format!(
                                "overlay profile '{name}' is reserved by the base config"
                            ));
                            continue;
                        }
                        match validate(name, profile) {
                            Ok(()) => {
                                profiles.insert(name.clone(), profile.clone());
                            }
                            Err(err) => errors.push(format!("overlay profile '{name}': {err}")),
                        }
                    }
                }
            }
            Err(err) => errors.push(format!("invalid {}: {err}", overlay_path.display())),
        }
    } else if overlay_path.exists() {
        errors.push(format!("cannot read {}", overlay_path.display()));
    }

    let merged = Value::Object(
        profiles
            .iter()
            .fold(Map::new(), |mut map, (name, profile)| {
                map.insert(name.clone(), profile.clone());
                map
            }),
    );
    if config.get("profiles").is_some() {
        config["profiles"] = merged;
    } else if let Some(object) = config.as_object_mut() {
        object.insert("profiles".to_string(), merged);
    }
    if let Some(thinking) = overlay_thinking {
        config["thinking"] = Value::Bool(thinking);
    }

    let active_file = config["active_file"].as_str().unwrap_or(DEFAULT_ACTIVE);
    let active = fs::read_to_string(active_file)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| config["default"].as_str().map(ToString::to_string));

    Ok(Effective {
        config,
        profiles,
        active,
        errors,
    })
}

/// Protocol (new name) with `kind` accepted as a deprecated alias.
pub fn protocol_of(profile: &Value) -> Option<&str> {
    profile["protocol"]
        .as_str()
        .or_else(|| profile["kind"].as_str())
}

/// Coarse model type exposed to agents and the UI.
pub fn profile_type(profile: &Value) -> &'static str {
    match protocol_of(profile) {
        Some("local") => "local",
        Some("dmr") => "dmr",
        _ => "cloud",
    }
}

/// Monotonic revision of a stored profile (base profiles default to 0).
pub fn profile_revision(profile: &Value) -> u64 {
    profile["revision"].as_u64().unwrap_or(0)
}

/// Revision of a currently merged profile by name.
pub fn profile_revision_named(name: &str) -> u64 {
    let config_path =
        std::env::var("HARNESSOS_LLMGW_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.to_string());
    load(&config_path)
        .ok()
        .and_then(|effective| effective.profile(name).map(profile_revision))
        .unwrap_or(0)
}

/// Profile visibility: `os` (default) or `agent:<id>`.
pub fn profile_scope(profile: &Value) -> &str {
    profile["scope"].as_str().unwrap_or("os")
}

/// True when an agent may select this model profile.
pub fn profile_visible_to_agent(profile: &Value, agent: &str) -> bool {
    match profile_scope(profile) {
        "os" => true,
        scope => scope
            .strip_prefix("agent:")
            .is_some_and(|owner| owner == agent),
    }
}

/// Sanitize a user-supplied provider label for display.
pub fn sanitize_provider(label: &str) -> String {
    let cleaned: String = label
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect();
    cleaned.trim().to_string()
}

/// Derive `allow_host` from a base URL (host:port).
pub fn allow_host_for(base_url: &str) -> Result<String, String> {
    let (rest, default_port) = if let Some(rest) = base_url.strip_prefix("https://") {
        (rest, 443)
    } else if let Some(rest) = base_url.strip_prefix("http://") {
        (rest, 80)
    } else {
        return Err("base_url must start with http:// or https://".to_string());
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.is_empty() {
        return Err("base_url has no host".to_string());
    }
    if authority.contains('@') {
        return Err("base_url must not contain userinfo".to_string());
    }
    if authority.starts_with(':') || authority.ends_with(':') {
        return Err("base_url has an invalid host:port".to_string());
    }
    if authority.contains(':') {
        Ok(authority.to_string())
    } else {
        Ok(format!("{authority}:{default_port}"))
    }
}

/// Validate a single profile object.
pub fn validate(name: &str, profile: &Value) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || name == "."
        || name == ".."
        || !name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
    {
        return Err(format!("invalid profile name '{name}'"));
    }
    let Some(protocol) = protocol_of(profile) else {
        return Err("missing protocol".to_string());
    };
    if !PROTOCOLS.contains(&protocol) {
        return Err(format!("unknown protocol '{protocol}'"));
    }
    if let Some(scope) = profile.get("scope") {
        let scope = scope
            .as_str()
            .ok_or_else(|| "scope must be a string".to_string())?;
        if scope != "os" {
            let owner = scope
                .strip_prefix("agent:")
                .ok_or_else(|| "scope must be 'os' or 'agent:<id>'".to_string())?;
            validate_agent_id(owner)?;
        }
    }
    if profile.get("provider").is_some() && !profile["provider"].is_string() {
        return Err("provider must be a string".to_string());
    }
    if let Some(provider) = profile["provider"].as_str() {
        if provider.chars().count() > 64 {
            return Err("provider is longer than 64 characters".to_string());
        }
    }
    if let Some(options) = profile.get("options") {
        if !options.is_object() {
            return Err("options must be an object".to_string());
        }
    }
    if let Some(minutes) = profile["timeout_s"].as_u64() {
        if !(1..=600).contains(&minutes) {
            return Err("timeout_s must be 1..=600".to_string());
        }
    }
    if let Some(retries) = profile["retries"].as_u64() {
        if retries > 5 {
            return Err("retries must be <= 5".to_string());
        }
    }
    if profile.get("data_egress").is_some() && !profile["data_egress"].is_boolean() {
        return Err("data_egress must be a boolean".to_string());
    }

    if protocol == "local" || protocol == "dmr" {
        let url = profile["url"]
            .as_str()
            .or_else(|| profile["base_url"].as_str())
            .unwrap_or_default();
        if url.is_empty() {
            return Err(format!("{protocol} profile needs 'url'"));
        }
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(format!(
                "{protocol} url must start with http:// or https://"
            ));
        }
        if protocol == "dmr" {
            let model = profile["model"].as_str().unwrap_or_default().trim();
            if model.is_empty() || model.len() > 200 {
                return Err("dmr profile needs 'model' (1..200 chars)".to_string());
            }
            if !model
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':'))
            {
                return Err("dmr model id has invalid characters".to_string());
            }
        }
        return Ok(());
    }

    let Some(base_url) = profile["base_url"].as_str() else {
        return Err("cloud profile needs 'base_url'".to_string());
    };
    if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
        return Err("base_url must start with http:// or https://".to_string());
    }
    if base_url.starts_with("http://") {
        return Err("cloud profiles must use https://".to_string());
    }
    let derived = allow_host_for(base_url)?;
    if let Some(allow_host) = profile["allow_host"].as_str() {
        if allow_host.is_empty() || allow_host != derived {
            return Err(format!("allow_host must be '{derived}'"));
        }
    }
    let Some(key_file) = profile["key_file"].as_str() else {
        return Err("cloud profile needs 'key_file'".to_string());
    };
    if !key_file.starts_with('/') {
        return Err("key_file must be an absolute path".to_string());
    }
    Ok(())
}

/// A profile is installed when its model is really usable on this machine.
fn local_external() -> bool {
    fs::read_to_string(HARNESS_TOML)
        .ok()
        .and_then(|text| harnessos_config::parse(&text).ok())
        .map(|config| config.model.external)
        .unwrap_or(false)
}

pub fn is_installed(profile: &Value, local_model: &Path) -> bool {
    match protocol_of(profile) {
        Some("local") => local_model.is_file() || local_external(),
        Some("dmr") => validate("profile", profile).is_ok(),
        Some(_) => {
            validate("profile", profile).is_ok()
                && profile["data_egress"].as_bool().unwrap_or(false)
                && profile["key_file"]
                    .as_str()
                    .map(|path| Path::new(path).is_file())
                    .unwrap_or(false)
        }
        None => false,
    }
}

/// Local GGUF path from `harness.toml` (fallback to the image default).
pub fn local_model_path() -> PathBuf {
    fs::read_to_string(HARNESS_TOML)
        .ok()
        .and_then(|text| harnessos_config::parse(&text).ok())
        .map(|config| PathBuf::from(config.model.path))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_LOCAL_MODEL))
}

/// Read the overlay as a name -> profile map.
pub fn read_overlay(path: &Path) -> Result<BTreeMap<String, Value>, String> {
    let text =
        fs::read_to_string(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let overlay: Value =
        serde_json::from_str(&text).map_err(|err| format!("invalid {}: {err}", path.display()))?;
    let mut profiles = BTreeMap::new();
    if let Some(entries) = overlay["profiles"].as_object() {
        for (name, profile) in entries {
            if name == "local" {
                continue;
            }
            validate(name, profile)?;
            profiles.insert(name.clone(), profile.clone());
        }
    }
    Ok(profiles)
}

/// Atomically write the overlay (root writes only; 0600 file, 0700 dir).
pub fn write_overlay(path: &Path, profiles: &BTreeMap<String, Value>) -> Result<(), String> {
    write_overlay_ext(path, profiles, None)
}

/// Overlay write with an optional global `thinking` flag.
pub fn write_overlay_ext(
    path: &Path,
    profiles: &BTreeMap<String, Value>,
    thinking: Option<bool>,
) -> Result<(), String> {
    let previous = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["profiles"].as_object().cloned());
    let mut stamped = BTreeMap::new();
    for (name, profile) in profiles {
        let prev = previous.as_ref().and_then(|entries| entries.get(name));
        let prev_rev = prev.map(profile_revision).unwrap_or(0);
        let changed = prev.is_none() || strip_revision(prev.unwrap()) != strip_revision(profile);
        let revision = if changed {
            prev_rev.saturating_add(1).max(1)
        } else if prev_rev == 0 {
            1
        } else {
            prev_rev
        };
        let mut value = profile.clone();
        if let Some(object) = value.as_object_mut() {
            object.insert("revision".to_string(), Value::from(revision));
        }
        stamped.insert(name.clone(), value);
    }
    let map = stamped.iter().fold(Map::new(), |mut map, (name, profile)| {
        map.insert(name.clone(), profile.clone());
        map
    });
    let mut body = serde_json::json!({"version": 1, "profiles": Value::Object(map)});
    if let Some(thinking) = thinking {
        body["thinking"] = Value::Bool(thinking);
    }
    let text = serde_json::to_string_pretty(&body).map_err(|err| err.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let temp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&temp, format!("{text}\n"))
        .map_err(|err| format!("cannot write {}: {err}", temp.display()))?;
    fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("cannot chmod {}: {err}", temp.display()))?;
    fs::rename(&temp, path).map_err(|err| format!("cannot replace {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("llm-config-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cloud_profile(key: &Path) -> Value {
        serde_json::json!({
            "provider": "Test",
            "protocol": "openai",
            "base_url": "https://api.example.com/v1",
            "model": "m",
            "key_file": key.to_string_lossy(),
            "allow_host": "api.example.com:443",
            "data_egress": true
        })
    }

    fn local_profile() -> Value {
        serde_json::json!({"provider": "Local", "protocol": "local", "url": "http://127.0.0.1:8081"})
    }

    #[test]
    fn global_local_thinking_does_not_rewrite_profile_thinking() {
        let dir = temp_dir();
        let path = dir.join("profiles.json");
        let mut profiles = BTreeMap::new();
        let mut one = cloud_profile(&dir.join("one.key"));
        one["thinking"] = serde_json::json!("enabled");
        let mut two = cloud_profile(&dir.join("two.key"));
        two["thinking"] = serde_json::json!("disabled");
        profiles.insert("one".to_string(), one);
        profiles.insert("two".to_string(), two);
        write_overlay_ext(&path, &profiles, Some(false)).unwrap();
        // Only the top-level local flag changed; profile thinking survives.
        let effective = load_merged(
            serde_json::json!({
                "default": "one",
                "fallback": "local",
                "active_file": dir.join("active").to_string_lossy(),
                "profiles_file": path.to_string_lossy(),
                "profiles": {
                    "local": local_profile(),
                    "one": {"provider":"Test","protocol":"openai","base_url":"https://api.example.com/v1","model":"m","key_file":dir.join("one.key").to_string_lossy(),"allow_host":"api.example.com:443","data_egress":true},
                    "two": {"provider":"Test","protocol":"openai","base_url":"https://api.example.com/v1","model":"m","key_file":dir.join("two.key").to_string_lossy(),"allow_host":"api.example.com:443","data_egress":true}
                }
            }),
            &path,
        )
        .unwrap();
        assert_eq!(effective.config["thinking"], serde_json::json!(false));
        assert_eq!(
            effective.profiles["one"]["thinking"],
            serde_json::json!("enabled")
        );
        assert_eq!(
            effective.profiles["two"]["thinking"],
            serde_json::json!("disabled")
        );
    }

    #[test]
    fn merge_prefers_overlay_but_keeps_local() {
        let dir = temp_dir();
        let config_path = dir.join("llmgw.json");
        let overlay_path = dir.join("profiles.json");
        fs::write(
            &config_path,
            serde_json::json!({
                "default": "deepseek",
                "fallback": "local",
                "active_file": dir.join("active").to_string_lossy(),
                "profiles_file": overlay_path.to_string_lossy(),
                "profiles": {
                    "local": local_profile(),
                    "deepseek": cloud_profile(&dir.join("deepseek.key")),
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            &overlay_path,
            serde_json::json!({
                "version": 1,
                "profiles": {
                    "deepseek": {
                        "provider": "DeepSeek",
                        "protocol": "openai",
                        "base_url": "https://api.deepseek.com/v1",
                        "model": "deepseek-flash",
                        "key_file": dir.join("deepseek.key").to_string_lossy(),
                        "allow_host": "api.deepseek.com:443",
                        "data_egress": true
                    },
                    "local": local_profile(),
                    "work": cloud_profile(&dir.join("work.key"))
                }
            })
            .to_string(),
        )
        .unwrap();

        let effective = load(config_path.to_str().unwrap()).unwrap();
        assert_eq!(effective.active.as_deref(), Some("deepseek"));
        assert_eq!(
            effective.profiles["deepseek"]["base_url"],
            "https://api.deepseek.com/v1"
        );
        assert_eq!(effective.profiles["local"]["protocol"], "local");
        assert!(effective.profiles.contains_key("work"));
        assert!(effective.errors.iter().any(|err| err.contains("reserved")));
    }

    #[test]
    fn kind_alias_and_validation() {
        let profile =
            serde_json::json!({"kind": "openai", "base_url": "https://a.b/v1", "key_file": "/k"});
        assert_eq!(protocol_of(&profile), Some("openai"));
        assert!(validate("p", &profile).is_ok());
        assert!(validate("bad name", &profile).is_err());
        assert!(validate("p", &serde_json::json!({"protocol": "nope"})).is_err());
        assert!(validate(
            "p",
            &serde_json::json!({"protocol": "openai", "base_url": "http://a.b/v1", "key_file": "/k"})
        )
        .is_err());
        assert!(validate(
            "p",
            &serde_json::json!({"protocol": "openai", "base_url": "https://a.b/v1", "allow_host": "evil.b:443", "key_file": "/k"})
        )
        .is_err());
    }

    #[test]
    fn dmr_profile_validation_and_type() {
        let dmr = serde_json::json!({
            "provider": "Docker Model Runner",
            "protocol": "dmr",
            "url": "http://10.0.2.2:12434",
            "model": "ai/smollm2",
            "data_egress": false
        });
        assert_eq!(profile_type(&dmr), "dmr");
        assert!(validate("dmr-smollm2", &dmr).is_ok());
        assert!(is_installed(&dmr, Path::new("/does/not/exist")));
        assert!(validate(
            "bad",
            &serde_json::json!({"protocol": "dmr", "url": "http://10.0.2.2:12434"})
        )
        .is_err());
        assert!(validate(
            "bad",
            &serde_json::json!({"protocol": "dmr", "url": "ftp://host", "model": "ai/x"})
        )
        .is_err());
    }

    #[test]
    fn installed_requires_key_egress_and_local_model() {
        let dir = temp_dir();
        let key = dir.join("k.key");
        let profile = cloud_profile(&key);
        let local = dir.join("model.gguf");
        assert!(!is_installed(&profile, &local));
        fs::write(&key, "secret").unwrap();
        assert!(is_installed(&profile, &local));
        let mut no_egress = profile.clone();
        no_egress["data_egress"] = Value::Bool(false);
        assert!(!is_installed(&no_egress, &local));

        assert!(!is_installed(&local_profile(), &local));
        fs::write(&local, b"gguf").unwrap();
        assert!(is_installed(&local_profile(), &local));
    }

    #[test]
    fn provider_is_sanitized_and_not_routing() {
        assert_eq!(sanitize_provider("  Deep\u{0007}Seek  "), "DeepSeek");
        assert_eq!(sanitize_provider(&"x".repeat(80)).len(), 64);
        let profile = cloud_profile(Path::new("/k"));
        assert!(validate("p", &profile).is_ok());
        assert_eq!(
            allow_host_for("https://api.example.com/v1").unwrap(),
            "api.example.com:443"
        );
    }

    #[test]
    fn active_falls_back_to_local_when_cloud_key_missing() {
        let dir = temp_dir();
        let config_path = dir.join("llmgw.json");
        let overlay_path = dir.join("profiles.json");
        fs::write(
            &config_path,
            serde_json::json!({
                "default": "deepseek",
                "fallback": "local",
                "active_file": dir.join("active").to_string_lossy(),
                "profiles_file": overlay_path.to_string_lossy(),
                "profiles": {
                    "local": local_profile(),
                    "deepseek": cloud_profile(&dir.join("deepseek.key")),
                }
            })
            .to_string(),
        )
        .unwrap();
        let model = dir.join("model.gguf");
        fs::write(&model, b"gguf").unwrap();
        let effective = load(config_path.to_str().unwrap()).unwrap();
        assert_eq!(effective.active.as_deref(), Some("deepseek"));
        assert_eq!(effective.active_installed(&model).as_deref(), Some("local"));
    }

    #[test]
    fn overlay_revisions_increment_only_on_change() {
        let dir = temp_dir();
        let path = dir.join("profiles.json");
        let mut profiles = BTreeMap::new();
        profiles.insert(
            "work".to_string(),
            cloud_profile(Path::new("/tmp/work.key")),
        );
        write_overlay(&path, &profiles).unwrap();
        let first = read_overlay(&path).unwrap();
        assert_eq!(profile_revision(&first["work"]), 1);
        write_overlay(&path, &profiles).unwrap();
        let unchanged = read_overlay(&path).unwrap();
        assert_eq!(profile_revision(&unchanged["work"]), 1);
        let mut changed = profiles.clone();
        let mut value = changed.get("work").unwrap().clone();
        value["timeout_s"] = Value::from(30);
        changed.insert("work".to_string(), value);
        write_overlay(&path, &changed).unwrap();
        let next = read_overlay(&path).unwrap();
        assert_eq!(profile_revision(&next["work"]), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_scope_is_validated_and_applied() {
        let mut os = cloud_profile(Path::new("/k"));
        os["scope"] = Value::String("os".to_string());
        assert!(validate("p", &os).is_ok());
        let mut scoped = cloud_profile(Path::new("/k"));
        scoped["scope"] = Value::String("agent:a-assistant".to_string());
        assert!(validate("p", &scoped).is_ok());
        assert!(profile_visible_to_agent(&scoped, "a-assistant"));
        assert!(!profile_visible_to_agent(&scoped, "a-worker"));
        assert!(profile_visible_to_agent(&os, "a-worker"));
        let mut bad = cloud_profile(Path::new("/k"));
        bad["scope"] = Value::String("agent:../escape".to_string());
        assert!(validate("p", &bad).is_err());
        let mut with_options = cloud_profile(Path::new("/k"));
        with_options["options"] = serde_json::json!({"temperature": 0.2, "top_p": 0.9});
        assert!(validate("p", &with_options).is_ok());
        with_options["options"] = Value::String("not an object".to_string());
        assert!(validate("p", &with_options).is_err());
    }

    #[test]
    fn overlay_roundtrip() {
        let dir = temp_dir();
        let path = dir.join("profiles.json");
        let mut profiles = BTreeMap::new();
        profiles.insert(
            "work".to_string(),
            cloud_profile(Path::new("/tmp/work.key")),
        );
        write_overlay(&path, &profiles).unwrap();
        let read = read_overlay(&path).unwrap();
        assert_eq!(read["work"]["provider"], "Test");
    }

    #[test]
    fn agent_default_model_roundtrip_and_path_safety() {
        let dir = temp_dir();
        assert!(read_agent_default_profile(&dir, "a-assistant").is_none());
        write_agent_default_profile(&dir, "a-assistant", "deepseek").unwrap();
        assert_eq!(
            read_agent_default_profile(&dir, "a-assistant").as_deref(),
            Some("deepseek")
        );
        assert!(agent_model_path(&dir, "../escape").is_err());
        assert!(write_agent_default_profile(&dir, "a-assistant", "bad name").is_err());
        let mode = fs::metadata(agent_model_path(&dir, "a-assistant").unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_model_roundtrip_and_legacy_plain_text() {
        let dir = temp_dir();
        assert!(read_session_model(&dir, "a-assistant", "s-1").is_none());
        write_session_model(&dir, "a-assistant", "s-1", "work", "user").unwrap();
        let model = read_session_model(&dir, "a-assistant", "s-1").unwrap();
        assert_eq!(model.profile, "work");
        assert_eq!(model.source, "user");
        assert!(session_model_path(&dir, "a-assistant", "../s").is_err());
        assert!(write_session_model(&dir, "a-assistant", "s-1", "work", "bogus").is_err());

        let path = session_model_path(&dir, "a-assistant", "s-legacy").unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "local\n").unwrap();
        let legacy = read_session_model(&dir, "a-assistant", "s-legacy").unwrap();
        assert_eq!(legacy.profile, "local");
        assert_eq!(legacy.source, "user");
        let _ = fs::remove_dir_all(&dir);
    }
}
