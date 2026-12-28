//! Agent manifest contract: a durable description of an agent application.
//!
//! The manifest is authenticated by a SHA-256 digest over its JSON body
//! (excluding `metadata.digest`) plus an Ed25519 signature over the ASCII
//! digest string `sha256:…`. Both the digest binding and the signature are
//! enforced on admission; `harnessctl manifest sign` is the offline signer.

use crate::acb::AgentControlBlock;
use crate::cap::CapabilitySet;
use crate::error::{invalid, Result};
use crate::ids::{AgentId, ContextId, Digest, TraceId};
use crate::state::{get_u64, AgentKind, ModelPolicy, ResourceLimits, RestartPolicy, TrustTier};
use ed25519_compact::{PublicKey, Signature};
use harnessos_packages::PackageKind;
use serde_json::{json, Map, Value};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;

/// Canonical manifest wire version. AIOS Core v2 is intentionally not
/// backward-compatible with `harness/v1`; all built-ins are re-signed.
pub const MANIFEST_API_VERSION: &str = "harness/v2";

/// Development signing key. Production builds replace this with an offline
/// Ed25519 key; the digest/signature admission path is identical.
const DEV_PUBLIC_KEY: [u8; 32] = [
    0xea, 0x4a, 0x6c, 0x63, 0xe2, 0x9c, 0x52, 0x0a, 0xbe, 0xf5, 0x50, 0x7b, 0x13, 0x2e, 0xc5, 0xf9,
    0x95, 0x47, 0x76, 0xae, 0xbe, 0xbe, 0x7b, 0x92, 0x42, 0x1e, 0xea, 0x69, 0x14, 0x46, 0xd2, 0x2c,
];

/// Local provisioning key written by `harnessd` on first boot. It only signs
/// `origin=local` manifests and is never present in the image.
const LOCAL_PUBLIC_KEY_PATH: &str = "/var/lib/harness/trust/agent-local.pub";
const LOCAL_PUBLIC_KEY_ENV: &str = "HARNESSOS_LOCAL_AGENT_PUB";

// Built-in signatures are produced offline by the manifest signer, not at
// runtime; the private key does not ship in the OS image.
const WORKER_SIGNATURE: &str = "671df4f2c2ea298f8d682f09bfcb666a4bdcaf4400c06984117626d67999e81c0f162006adb1fc60dfad344dfbd4657068fd1e0a5bab60af13702261eb3cd905";
const APP_MANAGER_SIGNATURE: &str = "431dd19e15092d499f43f436a20bbd6c87a521d8e22de9ac6fdda89fc7aeb957028aca03032c27238be4e6849202c84e27b76d40f24761ba74361117ac5dc00e";
const ASSISTANT_SIGNATURE: &str = "28da448d82869ffeae6db15b2bc75f03a1a506ecabe1daee6ea5b9ffaee08a370562c143e880b1a49f43d3f0bb60dfef1e3bbca6652fbef9c813f313b1fdea0c";
/// Where a manifest's signature comes from.
///
/// `Package` manifests are signed offline by the release key that ships in
/// `/etc/harness/trust/agent.pub`. `Local` manifests are compiled and signed
/// on this machine by `harnessd` with the T3 provisioning key; that key is a
/// separate trust domain and can never validate a `Package` manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    #[default]
    Package,
    Local,
}

impl Origin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::Local => "local",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "package" => Ok(Self::Package),
            "local" => Ok(Self::Local),
            other => Err(invalid(format!("unknown manifest origin '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestMetadata {
    pub name: String,
    pub version: String,
    pub vendor: String,
    pub digest: Digest,
    /// Trust domain of the signature; local manifests are only admitted
    /// through the OS-local T3 key.
    pub origin: Origin,
    /// Optional desktop icon (data URI string or `{type, value}` object).
    pub icon: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    Boot,
    Ipc,
    Timer,
    Event,
    Demand,
}

impl Trigger {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Boot => "boot",
            Self::Ipc => "ipc",
            Self::Timer => "timer",
            Self::Event => "event",
            Self::Demand => "demand",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "boot" => Ok(Self::Boot),
            "ipc" => Ok(Self::Ipc),
            "timer" => Ok(Self::Timer),
            "event" => Ok(Self::Event),
            "demand" => Ok(Self::Demand),
            other => Err(invalid(format!("unknown trigger '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    User,
    Ipc,
    None,
}

impl Exposure {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Ipc => "ipc",
            Self::None => "none",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "user" => Ok(Self::User),
            "ipc" => Ok(Self::Ipc),
            "none" => Ok(Self::None),
            other => Err(invalid(format!("unknown exposure '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifecycle {
    Persistent,
    Ephemeral,
}

impl Lifecycle {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Persistent => "persistent",
            Self::Ephemeral => "ephemeral",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "persistent" => Ok(Self::Persistent),
            "ephemeral" => Ok(Self::Ephemeral),
            other => Err(invalid(format!("unknown lifecycle '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Orchestration {
    pub max_children: u32,
    pub max_depth: u32,
}

impl Orchestration {
    pub fn validate(&self) -> Result<()> {
        if self.max_children > 64 {
            return Err(invalid("orchestration.max_children must be <= 64"));
        }
        if self.max_depth > 8 {
            return Err(invalid("orchestration.max_depth must be <= 8"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecuritySpec {
    pub egress: String,
    pub secret_scope: String,
}

/// Optional window chrome for UI apps. The titlebar and app slot are always
/// rendered by HarnessOS; chat and the sessions sidebar are opt-in for apps
/// with a UI (agents without UI keep the classic chat window).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WindowSpec {
    pub chat: Option<bool>,
    pub sidebar: Option<bool>,
}

impl WindowSpec {
    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("window must be an object"))?;
        ensure_known(object, &["chat", "sidebar"])?;
        let chat = match object.get("chat") {
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => return Err(invalid("window.chat must be boolean")),
            None => None,
        };
        let sidebar = match object.get("sidebar") {
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => return Err(invalid("window.sidebar must be boolean")),
            None => None,
        };
        Ok(Self { chat, sidebar })
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        if let Some(chat) = self.chat {
            object.insert("chat".to_string(), json!(chat));
        }
        if let Some(sidebar) = self.sidebar {
            object.insert("sidebar".to_string(), json!(sidebar));
        }
        Value::Object(object)
    }

    /// Effective window flags: UI apps are app-only by default (titlebar +
    /// app slot), agents without UI keep chat and the sessions sidebar.
    pub fn effective(&self, has_ui: bool) -> (bool, bool) {
        let default = !has_ui;
        (
            self.chat.unwrap_or(default),
            self.sidebar.unwrap_or(default),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeRequirement {
    pub name: String,
    pub version: Option<String>,
}

impl RuntimeRequirement {
    pub fn validate(&self) -> Result<()> {
        validate_package_name("runtime name", &self.name)?;
        if let Some(version) = &self.version {
            validate_version_requirement("runtime version", version)?;
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("name".to_string(), json!(self.name));
        if let Some(version) = &self.version {
            object.insert("version".to_string(), json!(version));
        }
        Value::Object(object)
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("runtime requirement must be an object"))?;
        ensure_known(object, &["name", "version"])?;
        let requirement = Self {
            name: get_str(object, "name")?.to_string(),
            version: match object.get("version") {
                Some(Value::String(value)) => Some(value.clone()),
                Some(Value::Null) | None => None,
                Some(_) => return Err(invalid("runtime.version must be a string")),
            },
        };
        requirement.validate()?;
        Ok(requirement)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDependency {
    pub kind: PackageKind,
    pub name: String,
    pub version: Option<String>,
}

impl PackageDependency {
    pub fn validate(&self) -> Result<()> {
        validate_package_name("dependency name", &self.name)?;
        if let Some(version) = &self.version {
            validate_version_requirement("dependency version", version)?;
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("kind".to_string(), json!(self.kind.as_str()));
        object.insert("name".to_string(), json!(self.name));
        if let Some(version) = &self.version {
            object.insert("version".to_string(), json!(version));
        }
        Value::Object(object)
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("package dependency must be an object"))?;
        ensure_known(object, &["kind", "name", "version"])?;
        let dependency = Self {
            kind: PackageKind::parse(get_str(object, "kind")?).map_err(invalid)?,
            name: get_str(object, "name")?.to_string(),
            version: match object.get("version") {
                Some(Value::String(value)) => Some(value.clone()),
                Some(Value::Null) | None => None,
                Some(_) => return Err(invalid("dependency.version must be a string")),
            },
        };
        dependency.validate()?;
        Ok(dependency)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleSpec {
    pub every_s: u64,
    pub prompt: String,
    pub enabled: bool,
}

impl ScheduleSpec {
    pub fn validate(&self) -> Result<()> {
        if !(30..=86_400).contains(&self.every_s) {
            return Err(invalid("schedule.every_s must be 30..=86400"));
        }
        let chars = self.prompt.chars().count();
        if !(8..=2048).contains(&chars) {
            return Err(invalid("schedule.prompt must be 8..=2048 characters"));
        }
        if self.prompt.contains('\0') {
            return Err(invalid("schedule.prompt must not contain NUL"));
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "every_s": self.every_s,
            "prompt": self.prompt,
            "enabled": self.enabled,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("schedule entry must be an object"))?;
        ensure_known(object, &["every_s", "prompt", "enabled"])?;
        let schedule = Self {
            every_s: get_u64(object, "every_s")?,
            prompt: get_str(object, "prompt")?.to_string(),
            enabled: match object.get("enabled") {
                Some(Value::Bool(value)) => *value,
                Some(_) => return Err(invalid("schedule.enabled must be boolean")),
                None => true,
            },
        };
        schedule.validate()?;
        Ok(schedule)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceHealth {
    pub url: String,
    pub interval_s: u64,
}

impl ServiceHealth {
    pub fn validate(&self) -> Result<()> {
        validate_local_service_url(&self.url)?;
        if !(1..=3600).contains(&self.interval_s) {
            return Err(invalid("service.health.interval_s must be 1..=3600"));
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        json!({ "url": self.url, "interval_s": self.interval_s })
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("service health must be an object"))?;
        ensure_known(object, &["url", "interval_s"])?;
        let health = Self {
            url: get_str(object, "url")?.to_string(),
            interval_s: get_u64(object, "interval_s")?,
        };
        health.validate()?;
        Ok(health)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSpec {
    pub name: String,
    pub command: Vec<String>,
    pub cwd: Option<String>,
    pub ports: Vec<u16>,
    pub expose: Vec<u16>,
    pub data: Option<String>,
    pub env: BTreeMap<String, String>,
    pub health: Option<ServiceHealth>,
    pub restart: RestartPolicy,
}

impl ServiceSpec {
    pub fn validate(&self) -> Result<()> {
        validate_slug("service name", &self.name)?;
        if self.command.is_empty() || self.command.len() > 64 {
            return Err(invalid("service.command must contain 1..=64 arguments"));
        }
        if !self.command[0].starts_with('/') {
            return Err(invalid("service.command[0] must be an absolute path"));
        }
        for argument in &self.command {
            if argument.is_empty() || argument.len() > 1024 || argument.contains('\0') {
                return Err(invalid(
                    "service.command arguments must be non-empty, <=1024 bytes and NUL-free",
                ));
            }
        }
        if self.command[0].split('/').any(|part| part == "..") {
            return Err(invalid("service.command[0] must not contain '..'"));
        }
        if let Some(cwd) = &self.cwd {
            validate_work_path("service.cwd", cwd)?;
        }
        if let Some(data) = &self.data {
            validate_work_path("service.data", data)?;
        }
        if self.ports.len() > 8 || self.expose.len() > 8 {
            return Err(invalid(
                "service ports/expose may contain at most 8 entries",
            ));
        }
        if self.ports.contains(&0) {
            return Err(invalid("service.ports must not contain port 0"));
        }
        if self
            .ports
            .iter()
            .any(|port| self.ports.iter().filter(|other| *other == port).count() > 1)
        {
            return Err(invalid("service.ports must not contain duplicates"));
        }
        if self.expose.iter().any(|port| !self.ports.contains(port)) {
            return Err(invalid("service.expose must be a subset of service.ports"));
        }
        if self
            .expose
            .iter()
            .any(|port| self.expose.iter().filter(|other| *other == port).count() > 1)
        {
            return Err(invalid("service.expose must not contain duplicates"));
        }
        if self.env.len() > 32 {
            return Err(invalid("service.env may contain at most 32 entries"));
        }
        for (key, value) in &self.env {
            if key.is_empty()
                || key.len() > 64
                || !key
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_alphabetic() || c == '_')
                    .unwrap_or(false)
                || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return Err(invalid(format!("service.env has an invalid key '{key}'")));
            }
            if value.len() > 4096 || value.contains('\0') {
                return Err(invalid(
                    "service.env values must be <=4096 bytes and NUL-free",
                ));
            }
        }
        if let Some(health) = &self.health {
            health.validate()?;
        }
        self.restart.validate()?;
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("name".to_string(), json!(self.name));
        object.insert("command".to_string(), json!(self.command));
        if let Some(cwd) = &self.cwd {
            object.insert("cwd".to_string(), json!(cwd));
        }
        object.insert("ports".to_string(), json!(self.ports));
        object.insert("expose".to_string(), json!(self.expose));
        if let Some(data) = &self.data {
            object.insert("data".to_string(), json!(data));
        }
        object.insert("env".to_string(), json!(self.env));
        if let Some(health) = &self.health {
            object.insert("health".to_string(), health.to_json());
        }
        object.insert("restart".to_string(), self.restart.to_json());
        Value::Object(object)
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("service must be an object"))?;
        ensure_known(
            object,
            &[
                "name", "command", "cwd", "ports", "expose", "data", "env", "health", "restart",
            ],
        )?;
        let command = object
            .get("command")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("service.command must be an array"))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(ToString::to_string)
                    .ok_or_else(|| invalid("service.command entries must be strings"))
            })
            .collect::<Result<Vec<_>>>()?;
        let ports = parse_u16_list(object.get("ports"), "service.ports")?;
        let expose = parse_u16_list(object.get("expose"), "service.expose")?;
        let env = match object.get("env") {
            Some(Value::Object(values)) => values
                .iter()
                .map(|(key, value)| {
                    value
                        .as_str()
                        .map(|value| (key.clone(), value.to_string()))
                        .ok_or_else(|| invalid("service.env values must be strings"))
                })
                .collect::<Result<BTreeMap<_, _>>>()?,
            Some(Value::Null) | None => BTreeMap::new(),
            Some(_) => return Err(invalid("service.env must be an object")),
        };
        let service = Self {
            name: get_str(object, "name")?.to_string(),
            command,
            cwd: optional_string(object, "cwd", "service.cwd")?,
            ports,
            expose,
            data: optional_string(object, "data", "service.data")?,
            env,
            health: object
                .get("health")
                .filter(|value| !value.is_null())
                .map(ServiceHealth::from_json)
                .transpose()?,
            restart: object
                .get("restart")
                .map(RestartPolicy::from_json)
                .transpose()?
                .unwrap_or(RestartPolicy::Never),
        };
        service.validate()?;
        Ok(service)
    }
}

fn parse_u16_list(value: Option<&Value>, field: &str) -> Result<Vec<u16>> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                let value = item
                    .as_u64()
                    .ok_or_else(|| invalid(format!("{field} entries must be integers")))?;
                u16::try_from(value).map_err(|_| invalid(format!("{field} entry out of range")))
            })
            .collect(),
        Some(Value::Null) | None => Ok(Vec::new()),
        Some(_) => Err(invalid(format!("{field} must be an array"))),
    }
}

fn optional_string(object: &Map<String, Value>, key: &str, field: &str) -> Result<Option<String>> {
    match object.get(key) {
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err(invalid(format!("{field} must be a string"))),
    }
}

fn validate_package_name(kind: &str, value: &str) -> Result<()> {
    let valid = !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .next()
            .map(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            .unwrap_or(false)
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if !valid {
        return Err(invalid(format!(
            "{kind} must match ^[a-z0-9][a-z0-9._-]{{0,63}}$"
        )));
    }
    Ok(())
}

fn validate_slug(kind: &str, value: &str) -> Result<()> {
    let valid = value.len() >= 2
        && value.len() <= 32
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !value.ends_with('-');
    if !valid {
        return Err(invalid(format!(
            "{kind} must be a slug ^[a-z][a-z0-9-]{{1,31}}$ without a trailing '-'"
        )));
    }
    Ok(())
}

fn validate_version_requirement(kind: &str, value: &str) -> Result<()> {
    let valid = !value.is_empty()
        && value.len() <= 64
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '.' | '-' | '_' | '+' | '<' | '>' | '=' | '^' | '~' | '*' | ',' | '!'
                )
        });
    if !valid {
        return Err(invalid(format!(
            "{kind} must be a non-empty version requirement (<=64 chars)"
        )));
    }
    Ok(())
}

fn validate_work_path(kind: &str, value: &str) -> Result<()> {
    if value.len() > 512
        || !value.starts_with('/')
        || value.split('/').any(|part| part == "..")
        || value.contains('\0')
    {
        return Err(invalid(format!(
            "{kind} must be an absolute path without '..'"
        )));
    }
    if !(value == "/work" || value.starts_with("/work/")) {
        return Err(invalid(format!("{kind} must be under /work")));
    }
    Ok(())
}

fn validate_local_service_url(value: &str) -> Result<()> {
    if value.len() > 512 || value.chars().any(char::is_whitespace) || value.contains('\0') {
        return Err(invalid("service health URL is invalid"));
    }
    let rest = value
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| value.strip_prefix("http://localhost:"))
        .or_else(|| value.strip_prefix("tcp://127.0.0.1:"))
        .or_else(|| value.strip_prefix("tcp://localhost:"))
        .ok_or_else(|| {
            invalid("service health URL must target 127.0.0.1/localhost over http or tcp")
        })?;
    let port = rest.split('/').next().unwrap_or("");
    let parsed: u16 = port
        .parse()
        .map_err(|_| invalid("service health URL has an invalid port"))?;
    if parsed == 0 {
        return Err(invalid("service health URL port must be > 0"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManifestSpec {
    pub kind: AgentKind,
    pub exposure: Exposure,
    pub lifecycle: Lifecycle,
    pub orchestration: Orchestration,
    pub trust: TrustTier,
    pub image: Digest,
    pub entrypoint: String,
    pub goal: String,
    pub model: ModelPolicy,
    pub thinking: Option<bool>,
    pub capabilities: CapabilitySet,
    pub resources: ResourceLimits,
    /// Declarative runtime dependencies; execution/enforcement lands in Stage 1.
    pub runtimes: Vec<RuntimeRequirement>,
    /// Declarative long-running services; execution/supervision lands in Stage 1.
    pub services: Vec<ServiceSpec>,
    /// Per-app schedules (operator/app-manager authored).
    pub schedule: Vec<ScheduleSpec>,
    /// Package dependencies (agent/tool/runtime).
    pub dependencies: Vec<PackageDependency>,
    pub triggers: Vec<Trigger>,
    pub restart: RestartPolicy,
    pub security: SecuritySpec,
    /// Optional A2UI/MCP Apps interface contract. Absent manifests keep
    /// their historical digest byte-for-byte.
    pub ui: Option<harnessos_agent_ui::UiSpec>,
    /// Optional desktop icon alias (same schema as metadata.icon).
    pub icon: Option<Value>,
    /// Optional app window composition: chat/sidebar can be disabled.
    pub window: Option<WindowSpec>,
    /// Optional access level for app/agent sessions: read-only, workspace or full.
    pub access: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentManifest {
    pub metadata: ManifestMetadata,
    pub spec: ManifestSpec,
    pub signature: Option<String>,
}

impl AgentManifest {
    /// Desktop/window icon declared by this manifest (metadata.icon wins,
    /// spec.icon is accepted as a compatibility alias).
    pub fn icon(&self) -> Option<&Value> {
        self.metadata.icon.as_ref().or(self.spec.icon.as_ref())
    }

    pub fn validate(&self) -> Result<()> {
        validate_name("manifest name", &self.metadata.name)?;
        if let Some(icon) = self.metadata.icon.as_ref().or(self.spec.icon.as_ref()) {
            validate_manifest_icon(icon)?;
        }
        validate_name("manifest version", &self.metadata.version)?;
        validate_name("manifest vendor", &self.metadata.vendor)?;
        if self.spec.entrypoint.trim().is_empty() {
            return Err(invalid("entrypoint must not be empty"));
        }
        if self.spec.goal.trim().is_empty() {
            return Err(invalid("goal must not be empty"));
        }
        self.spec.orchestration.validate()?;
        self.spec.capabilities.validate()?;
        self.spec.resources.validate()?;
        self.spec.model.validate()?;
        self.spec.restart.validate()?;
        if self.spec.runtimes.len() > 16 {
            return Err(invalid("at most 16 runtime requirements are allowed"));
        }
        let mut runtime_names = std::collections::BTreeSet::new();
        for runtime in &self.spec.runtimes {
            runtime.validate()?;
            if !runtime_names.insert(runtime.name.clone()) {
                return Err(invalid(format!(
                    "duplicate runtime requirement '{}'",
                    runtime.name
                )));
            }
        }
        if self.spec.services.len() > 8 {
            return Err(invalid("at most 8 services are allowed"));
        }
        let mut service_names = std::collections::BTreeSet::new();
        for service in &self.spec.services {
            service.validate()?;
            if !service_names.insert(service.name.clone()) {
                return Err(invalid(format!("duplicate service '{}'", service.name)));
            }
        }
        if self.spec.schedule.len() > 8 {
            return Err(invalid("at most 8 schedule entries are allowed"));
        }
        for schedule in &self.spec.schedule {
            schedule.validate()?;
        }
        if self.spec.dependencies.len() > 32 {
            return Err(invalid("at most 32 package dependencies are allowed"));
        }
        let mut dependency_keys = std::collections::BTreeSet::new();
        for dependency in &self.spec.dependencies {
            dependency.validate()?;
            if !dependency_keys.insert((dependency.kind, dependency.name.clone())) {
                return Err(invalid(format!(
                    "duplicate {} dependency '{}'",
                    dependency.kind.as_str(),
                    dependency.name
                )));
            }
        }
        if let Some(ui) = &self.spec.ui {
            let tools: Vec<String> = self
                .spec
                .capabilities
                .as_slice()
                .iter()
                .filter_map(|cap| match cap {
                    crate::cap::Capability::Tool { name } => Some(name.clone()),
                    _ => None,
                })
                .collect();
            ui.validate(&tools)
                .map_err(|err| invalid(err.to_string()))?;
        }
        if self.spec.triggers.is_empty() {
            return Err(invalid("manifest needs at least one trigger"));
        }
        if self.spec.security.egress.trim().is_empty()
            || self.spec.security.secret_scope.trim().is_empty()
        {
            return Err(invalid("security egress/secret_scope must not be empty"));
        }
        let computed = self.compute_digest()?;
        if computed != self.metadata.digest {
            return Err(invalid(format!(
                "manifest digest mismatch: declared {}, computed {}",
                self.metadata.digest, computed
            )));
        }
        self.verify_signature()?;
        Ok(())
    }

    /// Digest over the manifest without `metadata.digest` (the digest itself
    /// cannot be part of its own input). Key order is stable because
    /// serde_json::Map uses sorted keys by default.
    pub fn compute_digest(&self) -> Result<Digest> {
        let body = self.body_json();
        let bytes = serde_json::to_vec(&body)
            .map_err(|err| invalid(format!("cannot canonicalize manifest: {err}")))?;
        let hash = Sha256::digest(bytes);
        Digest::parse(format!("sha256:{}", hex_lower(&hash)))
    }

    pub fn body_json(&self) -> Value {
        let mut metadata = json!({
            "name": self.metadata.name,
            "version": self.metadata.version,
            "vendor": self.metadata.vendor
        });
        // Only local manifests bind their origin into the digest, so the
        // built-in/package digests stay byte-identical to previous releases.
        if self.metadata.origin == Origin::Local {
            metadata["origin"] = Value::String("local".to_string());
        }
        if let Some(icon) = &self.metadata.icon {
            metadata["icon"] = icon.clone();
        }
        let spec = self.spec_json();
        json!({
            "apiVersion": MANIFEST_API_VERSION,
            "kind": "Agent",
            "metadata": metadata,
            "spec": spec
        })
    }

    pub fn to_json(&self) -> Value {
        let mut body = self.body_json();
        body["metadata"]["digest"] = Value::String(self.metadata.digest.to_string());
        if let Some(signature) = &self.signature {
            body["signature"] = Value::String(signature.clone());
        }
        body
    }

    pub fn verify_signature(&self) -> Result<()> {
        match self.metadata.origin {
            Origin::Package => {
                let public = public_key()?;
                self.verify_with_public_key(&public)
            }
            Origin::Local => {
                if self.spec.trust != crate::state::TrustTier::T3 {
                    return Err(invalid("local manifest must be trust T3"));
                }
                let public = local_public_key()?;
                self.verify_with_public_key(&public)
            }
        }
    }

    /// Verify the signature over `metadata.digest` against an explicit
    /// hex-encoded Ed25519 public key. Used by the offline signer's `verify`
    /// path and by tests; admission goes through [`Self::verify_signature`].
    pub fn verify_signature_with_key(&self, public_key_hex: &str) -> Result<()> {
        let key_hex = public_key_hex.trim().to_ascii_lowercase();
        let bytes = unhex(&key_hex)?;
        if bytes.len() != 32 {
            return Err(invalid(format!(
                "manifest public key must be 32 bytes, got {}",
                bytes.len()
            )));
        }
        let public = PublicKey::from_slice(&bytes)
            .map_err(|err| invalid(format!("invalid manifest public key: {err:?}")))?;
        self.verify_with_public_key(&public)
    }

    fn verify_with_public_key(&self, public: &PublicKey) -> Result<()> {
        let Some(signature) = self.signature.as_deref() else {
            return Err(invalid("manifest is not signed"));
        };
        let bytes = unhex(signature)?;
        let signature = Signature::from_slice(&bytes)
            .map_err(|err| invalid(format!("invalid manifest signature: {err:?}")))?;
        public
            .verify(self.metadata.digest.as_str().as_bytes(), &signature)
            .map_err(|_| invalid("manifest signature rejected"))
    }

    pub fn clear_signature(&mut self) {
        self.signature = None;
    }

    /// Recompute the canonical digest and sign it with an Ed25519 seed.
    ///
    /// Used by the offline signer and by the OS-local T3 signer; the signing
    /// key never appears in the manifest. Local manifests are forced to
    /// `trust: T3` and `origin: local` before signing.
    pub fn sign_with_seed(&mut self, seed: &[u8; 32]) -> Result<()> {
        self.metadata.digest = self.compute_digest()?;
        let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(*seed));
        let signature = key.sk.sign(self.metadata.digest.as_str().as_bytes(), None);
        self.signature = Some(hex_lower(signature.as_ref()));
        Ok(())
    }

    pub fn spec_json(&self) -> Value {
        let mut spec = json!({
            "kind": self.spec.kind.as_str(),
            "exposure": self.spec.exposure.as_str(),
            "lifecycle": self.spec.lifecycle.as_str(),
            "orchestration": {
                "max_children": self.spec.orchestration.max_children,
                "max_depth": self.spec.orchestration.max_depth
            },
            "trust": self.spec.trust.as_str(),
            "image": self.spec.image.as_str(),
            "entrypoint": self.spec.entrypoint,
            "goal": self.spec.goal,
            "model": self.spec.model.to_json(),
            "capabilities": self.spec.capabilities.to_json(),
            "tools": derived_tools(&self.spec.capabilities),
            "paths": derived_paths(&self.spec.capabilities),
            "network": derived_network(&self.spec.capabilities),
            "runtimes": self.spec.runtimes.iter().map(RuntimeRequirement::to_json).collect::<Vec<_>>(),
            "services": self.spec.services.iter().map(ServiceSpec::to_json).collect::<Vec<_>>(),
            "schedule": self.spec.schedule.iter().map(ScheduleSpec::to_json).collect::<Vec<_>>(),
            "dependencies": self.spec.dependencies.iter().map(PackageDependency::to_json).collect::<Vec<_>>(),
            "resources": self.spec.resources.to_json(),
            "triggers": self.spec.triggers.iter().map(Trigger::as_str).collect::<Vec<_>>(),
            "supervision": { "restart": self.spec.restart.to_json() },
            "security": {
                "egress": self.spec.security.egress,
                "secret_scope": self.spec.security.secret_scope
            }
        });
        if let Some(thinking) = self.spec.thinking {
            spec["thinking"] = json!(thinking);
        }
        if let Some(ui) = &self.spec.ui {
            spec["ui"] = ui.to_json();
        }
        if let Some(icon) = &self.spec.icon {
            spec["icon"] = icon.clone();
        }
        if let Some(window) = &self.spec.window {
            spec["window"] = window.to_json();
        }
        if let Some(access) = &self.spec.access {
            spec["access"] = Value::String(access.clone());
        }
        spec
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let manifest = Self::from_json_unverified(value)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Structural parse of a manifest JSON body **without** the digest and
    /// signature admission checks of [`Self::from_json`]. The offline signer
    /// uses it to compute the canonical digest of a not-yet-signed manifest.
    /// Never use this for admission decisions.
    pub fn from_json_unverified(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("manifest must be an object"))?;
        ensure_known(
            object,
            &["apiVersion", "kind", "metadata", "spec", "signature"],
        )?;
        if get_str(object, "apiVersion")? != MANIFEST_API_VERSION {
            return Err(invalid("unsupported apiVersion"));
        }
        if get_str(object, "kind")? != "Agent" {
            return Err(invalid("kind must be Agent"));
        }
        let metadata = object
            .get("metadata")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("manifest missing metadata"))?;
        ensure_known(
            metadata,
            &["name", "version", "vendor", "digest", "origin", "icon"],
        )?;
        let spec = object
            .get("spec")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("manifest missing spec"))?;
        ensure_known(
            spec,
            &[
                "kind",
                "exposure",
                "lifecycle",
                "orchestration",
                "trust",
                "image",
                "entrypoint",
                "goal",
                "model",
                "thinking",
                "capabilities",
                "tools",
                "paths",
                "network",
                "runtimes",
                "services",
                "schedule",
                "dependencies",
                "resources",
                "triggers",
                "supervision",
                "security",
                "ui",
                "icon",
                "window",
                "access",
            ],
        )?;
        let supervision = spec
            .get("supervision")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("manifest missing supervision"))?;
        ensure_known(supervision, &["restart"])?;
        let security = spec
            .get("security")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("manifest missing security"))?;
        ensure_known(security, &["egress", "secret_scope"])?;
        let orchestration_obj = spec
            .get("orchestration")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("manifest missing orchestration"))?;
        ensure_known(orchestration_obj, &["max_children", "max_depth"])?;
        let orchestration = Orchestration {
            max_children: orchestration_obj
                .get("max_children")
                .and_then(Value::as_u64)
                .ok_or_else(|| invalid("manifest missing max_children"))?
                as u32,
            max_depth: orchestration_obj
                .get("max_depth")
                .and_then(Value::as_u64)
                .ok_or_else(|| invalid("manifest missing max_depth"))?
                as u32,
        };
        let triggers = spec
            .get("triggers")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("manifest missing triggers"))?
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .ok_or_else(|| invalid("trigger must be a string"))
                    .and_then(Trigger::parse)
            })
            .collect::<Result<Vec<_>>>()?;
        let capabilities = CapabilitySet::from_json(
            spec.get("capabilities")
                .ok_or_else(|| invalid("manifest missing capabilities"))?,
        )?;
        let resources = ResourceLimits::from_json(
            spec.get("resources")
                .ok_or_else(|| invalid("manifest missing resources"))?,
        )?;
        let runtimes = parse_manifest_list(spec, "runtimes", RuntimeRequirement::from_json)?;
        let services = parse_manifest_list(spec, "services", ServiceSpec::from_json)?;
        let schedule = parse_manifest_list(spec, "schedule", ScheduleSpec::from_json)?;
        let dependencies = parse_manifest_list(spec, "dependencies", PackageDependency::from_json)?;
        validate_derived_manifest_fields(spec, &capabilities)?;
        let manifest = Self {
            signature: object
                .get("signature")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            metadata: ManifestMetadata {
                name: get_str(metadata, "name")?.to_string(),
                version: get_str(metadata, "version")?.to_string(),
                vendor: get_str(metadata, "vendor")?.to_string(),
                digest: Digest::parse(get_str(metadata, "digest")?)?,
                origin: metadata
                    .get("origin")
                    .and_then(Value::as_str)
                    .map(Origin::parse)
                    .transpose()?
                    .unwrap_or_default(),
                icon: metadata.get("icon").cloned(),
            },
            spec: ManifestSpec {
                kind: AgentKind::parse(get_str(spec, "kind")?)?,
                exposure: Exposure::parse(get_str(spec, "exposure")?)?,
                lifecycle: Lifecycle::parse(get_str(spec, "lifecycle")?)?,
                orchestration,
                trust: TrustTier::parse(get_str(spec, "trust")?)?,
                image: Digest::parse(get_str(spec, "image")?)?,
                entrypoint: get_str(spec, "entrypoint")?.to_string(),
                goal: get_str(spec, "goal")?.to_string(),
                model: ModelPolicy::from_json(
                    spec.get("model")
                        .ok_or_else(|| invalid("manifest missing model"))?,
                )?,
                thinking: spec.get("thinking").and_then(Value::as_bool),
                capabilities,
                resources,
                runtimes,
                services,
                schedule,
                dependencies,
                triggers,
                restart: RestartPolicy::from_json(
                    supervision
                        .get("restart")
                        .ok_or_else(|| invalid("manifest missing restart"))?,
                )?,
                security: SecuritySpec {
                    egress: get_str(security, "egress")?.to_string(),
                    secret_scope: get_str(security, "secret_scope")?.to_string(),
                },
                ui: spec
                    .get("ui")
                    .map(harnessos_agent_ui::UiSpec::from_json)
                    .transpose()
                    .map_err(|err| invalid(err.to_string()))?,
                icon: spec.get("icon").cloned(),
                window: spec.get("window").map(WindowSpec::from_json).transpose()?,
                access: match spec.get("access") {
                    Some(Value::String(value)) => {
                        if !matches!(value.as_str(), "read-only" | "workspace" | "full") {
                            return Err(invalid(
                                "spec.access must be read-only, workspace or full",
                            ));
                        }
                        Some(value.clone())
                    }
                    Some(_) => {
                        return Err(invalid("spec.access must be a string"));
                    }
                    None => None,
                },
            },
        };
        Ok(manifest)
    }

    pub fn to_acb(
        &self,
        id: AgentId,
        context: ContextId,
        trace: TraceId,
    ) -> Result<AgentControlBlock> {
        let mut acb = AgentControlBlock::new(
            id,
            self.spec.kind,
            self.spec.trust,
            self.metadata.digest.clone(),
            self.spec.image.clone(),
            self.spec.capabilities.clone(),
            context,
            self.spec.model.clone(),
            trace,
        )?;
        acb.resources = self.spec.resources;
        Ok(acb)
    }
}

/// Every system tool enabled in the default `harness.toml`. Built-in
/// assistant and app-manager are intentionally granted the full catalog;
/// ordinary agents still attenuate from their parent's capabilities.
pub const ALL_TOOLS: &[&str] = &[
    "fs.read",
    "fs.write",
    "fs.edit",
    "fs.list",
    "fs.mkdir",
    "fs.delete",
    "fs.move",
    "apply_patch",
    "ask_user",
    "todo_write",
    "ui.update",
    "session.search",
    "memory.read",
    "memory.write",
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
    "goal.set",
    "goal.status",
    "goal.clear",
    "glob",
    "grep",
    "bash",
    "job_output",
    "job_list",
    "job_kill",
    "shell_close",
    "shell_list",
    "shell_signal",
    "shell_resize",
    "calc",
    "http.fetch",
    "http.download",
    "git.fetch",
    "web.search",
    "tool.search",
    "tool.load",
    "net.ping",
    "pkg.list",
    "pkg.install",
    "pkg.sign",
    "dev.build",
    "dev.install",
    "agent.list",
    "agent.wait",
    "agent.interrupt",
    "agent.spawn",
    "agent.call",
    "agent.stop",
    "agent.define",
    "agent.catalog",
    "app.list",
    "app.search",
    "app.show",
    "app.check-updates",
    "app.verify",
    "app.pack",
    "app.install",
    "app.update",
    "app.rollback",
    "app.remove",
    "app.promote",
];

/// Built-in worker-coder manifest. It has no system caps and no spawn cap.
/// Worker manifest without its release signature (offline signer/tests only).
pub fn worker_coder_manifest_unsigned() -> Result<AgentManifest> {
    use crate::cap::{Capability, PathRights};
    use crate::state::ModelMode;
    let manifest = AgentManifest {
        metadata: ManifestMetadata {
            name: "worker-coder".to_string(),
            version: "1.0.0".to_string(),
            vendor: "harnessos".to_string(),
            digest: Digest::zero(),
            origin: Origin::Package,
            icon: None,
        },
        signature: None,
        spec: ManifestSpec {
            kind: AgentKind::App,
            exposure: Exposure::None,
            lifecycle: Lifecycle::Ephemeral,
            orchestration: Orchestration {
                max_children: 0,
                max_depth: 0,
            },
            trust: TrustTier::T2,
            image: Digest::zero(),
            entrypoint: "/usr/lib/harness/agentd".to_string(),
            goal: "Edit files and run tests in /work; return a structured result".to_string(),
            model: ModelPolicy {
                mode: ModelMode::Auto,
                profile: Some("local".to_string()),
                max_tokens: 8192,
            },
            thinking: None,
            capabilities: CapabilitySet::new(vec![
                Capability::Path {
                    path: "/work".to_string(),
                    rights: PathRights::READ_WRITE,
                },
                Capability::Tool {
                    name: "fs.read".to_string(),
                },
                Capability::Tool {
                    name: "fs.write".to_string(),
                },
                Capability::Tool {
                    name: "fs.edit".to_string(),
                },
                Capability::Tool {
                    name: "glob".to_string(),
                },
                Capability::Tool {
                    name: "grep".to_string(),
                },
                Capability::Tool {
                    name: "bash".to_string(),
                },
                Capability::Tool {
                    name: "calc".to_string(),
                },
                Capability::Tool {
                    name: "ui.update".to_string(),
                },
                Capability::Model {
                    profile: "local".to_string(),
                    max_tokens: 8192,
                },
            ]),
            resources: ResourceLimits {
                mem_mb: 512,
                tool_calls: 50,
                ..ResourceLimits::default()
            },
            runtimes: Vec::new(),
            services: Vec::new(),
            schedule: Vec::new(),
            dependencies: Vec::new(),
            triggers: vec![Trigger::Ipc, Trigger::Demand],
            restart: RestartPolicy::Never,
            security: SecuritySpec {
                egress: "none".to_string(),
                secret_scope: "none".to_string(),
            },
            ui: None,
            icon: None,
            window: None,
            access: None,
        },
    };
    Ok(manifest)
}

/// Built-in worker-coder with the release signature checked at admission.
pub fn worker_coder_manifest() -> Result<AgentManifest> {
    let mut manifest = worker_coder_manifest_unsigned()?;
    manifest.metadata.digest = manifest.compute_digest()?;
    manifest.signature = Some(WORKER_SIGNATURE.to_string());
    manifest.validate()?;
    Ok(manifest)
}

/// Built-in assistant manifest, including a narrowly scoped spawn cap for
/// exactly the worker-coder manifest digest.
/// Build the built-in assistant without its release signature. Only the
/// offline signer and tests use this; admission always goes through
/// [`assistant_manifest`].
pub fn assistant_manifest_unsigned(worker: &AgentManifest) -> Result<AgentManifest> {
    use crate::cap::{Capability, PathRights};
    use crate::state::ModelMode;
    let manifest = AgentManifest {
        metadata: ManifestMetadata {
            name: "assistant".to_string(),
            version: "1.0.0".to_string(),
            vendor: "harnessos".to_string(),
            digest: Digest::zero(),
            origin: Origin::Package,
            icon: Some(
                json!({"type": "svg", "value": "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" fill=\"#f2b45e\" class=\"bi bi-robot\" viewBox=\"0 0 16 16\"><path d=\"M6 12.5a.5.5 0 0 1 .5-.5h3a.5.5 0 0 1 0 1h-3a.5.5 0 0 1-.5-.5M3 8.062C3 6.76 4.235 5.765 5.53 5.886a26.6 26.6 0 0 0 4.94 0C11.765 5.765 13 6.76 13 8.062v1.157a.93.93 0 0 1-.765.935c-.845.147-2.34.346-4.235.346s-3.39-.2-4.235-.346A.93.93 0 0 1 3 9.219zm4.542-.827a.25.25 0 0 0-.217.068l-.92.9a25 25 0 0 1-1.871-.183.25.25 0 0 0-.068.495c.55.076 1.232.149 2.02.193a.25.25 0 0 0 .189-.071l.754-.736.847 1.71a.25.25 0 0 0 .404.062l.932-.97a25 25 0 0 0 1.922-.188.25.25 0 0 0-.068-.495c-.538.074-1.207.145-1.98.189a.25.25 0 0 0-.166.076l-.754.785-.842-1.7a.25.25 0 0 0-.182-.135\"/><path d=\"M8.5 1.866a1 1 0 1 0-1 0V3h-2A4.5 4.5 0 0 0 1 7.5V8a1 1 0 0 0-1 1v2a1 1 0 0 0 1 1v1a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-1a1 1 0 0 0 1-1V9a1 1 0 0 0-1-1v-.5A4.5 4.5 0 0 0 10.5 3h-2zM14 7.5V13a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V7.5A3.5 3.5 0 0 1 5.5 4h5A3.5 3.5 0 0 1 14 7.5\"/></svg>"}),
            ),
        },
        signature: None,
        spec: ManifestSpec {
            kind: AgentKind::App,
            exposure: Exposure::User,
            lifecycle: Lifecycle::Persistent,
            orchestration: Orchestration {
                max_children: 4,
                max_depth: 2,
            },
            trust: TrustTier::T2,
            image: Digest::zero(),
            entrypoint: "/usr/lib/harness/agentd".to_string(),
            goal: "User-facing assistant; orchestrate tools and worker agents".to_string(),
            model: ModelPolicy {
                mode: ModelMode::Auto,
                profile: Some("local".to_string()),
                max_tokens: 8192,
            },
            thinking: None,
            capabilities: CapabilitySet::new({
                let mut caps = vec![
                    Capability::Path {
                        path: "/work".to_string(),
                        rights: PathRights::READ_WRITE,
                    },
                    Capability::Model {
                        profile: "local".to_string(),
                        max_tokens: 8192,
                    },
                    Capability::Spawn {
                        manifest_digest: worker.metadata.digest.clone(),
                    },
                ];
                // Operator instruction: the built-in assistant gets the full
                // tool catalog. Child drafts are still attenuated by forge.
                for name in ALL_TOOLS {
                    caps.push(Capability::Tool {
                        name: (*name).to_string(),
                    });
                }
                caps
            }),
            resources: ResourceLimits::default(),
            runtimes: Vec::new(),
            services: Vec::new(),
            schedule: Vec::new(),
            dependencies: Vec::new(),
            triggers: vec![Trigger::Boot, Trigger::Ipc, Trigger::Demand],
            restart: RestartPolicy::Exponential {
                max_restarts: 5,
                base_ms: 500,
            },
            security: SecuritySpec {
                egress: "allowlist".to_string(),
                secret_scope: "llm".to_string(),
            },
            ui: None,
            icon: None,
            window: None,
            access: None,
        },
    };
    Ok(manifest)
}

/// Built-in assistant with the release signature checked at admission.
pub fn assistant_manifest(worker: &AgentManifest) -> Result<AgentManifest> {
    let mut manifest = assistant_manifest_unsigned(worker)?;
    manifest.metadata.digest = manifest.compute_digest()?;
    manifest.signature = Some(ASSISTANT_SIGNATURE.to_string());
    manifest.validate()?;
    Ok(manifest)
}

/// Built-in app-manager manifest (T2, package-signed). It owns the
/// `ManageApps` privilege: it may define app agents with tools from the
/// curated catalogue without holding every app tool itself. All mutating
/// operations remain approval-gated by toolhub/harnessd.
pub fn app_manager_manifest_unsigned(worker: &AgentManifest) -> Result<AgentManifest> {
    use crate::cap::{Capability, PathRights};
    use crate::state::ModelMode;
    let mut capabilities = vec![
        Capability::Path {
            path: "/work".to_string(),
            rights: PathRights::READ_WRITE,
        },
        Capability::Model {
            profile: "local".to_string(),
            max_tokens: 8192,
        },
        Capability::Spawn {
            manifest_digest: worker.metadata.digest.clone(),
        },
        Capability::ManageApps,
    ];
    for name in ALL_TOOLS {
        capabilities.push(Capability::Tool {
            name: (*name).to_string(),
        });
    }
    let manifest = AgentManifest {
        metadata: ManifestMetadata {
            name: "app-manager".to_string(),
            version: "1.0.0".to_string(),
            vendor: "harnessos".to_string(),
            digest: Digest::zero(),
            origin: Origin::Package,
            icon: Some(json!({"type": "svg", "value": "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" fill=\"#f2b45e\" class=\"bi bi-stars\" viewBox=\"0 0 16 16\"><path d=\"M7.657 6.247c.11-.33.576-.33.686 0l.645 1.937a2.89 2.89 0 0 0 1.829 1.828l1.936.645c.33.11.33.576 0 .686l-1.937.645a2.89 2.89 0 0 0-1.828 1.829l-.645 1.936a.361.361 0 0 1-.686 0l-.645-1.937a2.89 2.89 0 0 0-1.828-1.828l-1.937-.645a.361.361 0 0 1 0-.686l1.937-.645a2.89 2.89 0 0 0 1.828-1.828zM3.794 1.148a.217.217 0 0 1 .412 0l.387 1.162c.173.518.579.924 1.097 1.097l1.162.387a.217.217 0 0 1 0 .412l-1.162.387A1.73 1.73 0 0 0 4.593 5.69l-.387 1.162a.217.217 0 0 1-.412 0L3.407 5.69A1.73 1.73 0 0 0 2.31 4.593l-1.162-.387a.217.217 0 0 1 0-.412l1.162-.387A1.73 1.73 0 0 0 3.407 2.31zM10.863.099a.145.145 0 0 1 .274 0l.258.774c.115.346.386.617.732.732l.774.258a.145.145 0 0 1 0 .274l-.774.258a1.16 1.16 0 0 0-.732.732l-.258.774a.145.145 0 0 1-.274 0l-.258-.774a1.16 1.16 0 0 0-.732-.732L9.1 2.137a.145.145 0 0 1 0-.274l.774-.258c.346-.115.617-.386.732-.732z\"/></svg>"})),
        },
        signature: None,
        spec: ManifestSpec {
            kind: AgentKind::System,
            exposure: Exposure::User,
            lifecycle: Lifecycle::Persistent,
            orchestration: Orchestration {
                max_children: 16,
                max_depth: 2,
            },
            trust: TrustTier::T2,
            image: Digest::zero(),
            entrypoint: "/usr/lib/harness/agentd".to_string(),
            goal: "You are the HarnessOS app manager. Load the harnessos-app-manager skill first. Create, verify, install, update, roll back, promote and remove application agents from user prompts; ask clarifying questions with ask_user, ask permission through approvals, and follow plan-do-check-done. You are the only agent allowed to create apps or install packages. Use app.verify before install, smoke with agent.spawn/agent.call on safe tools, and report the final id, digest, tools and status."
                .to_string(),
            model: ModelPolicy {
                mode: ModelMode::Auto,
                profile: Some("local".to_string()),
                max_tokens: 8192,
            },
            thinking: None,
            capabilities: CapabilitySet::new(capabilities),
            resources: ResourceLimits {
                mem_mb: 1024,
                tool_calls: 100,
                ..ResourceLimits::default()
            },
            runtimes: Vec::new(),
            services: Vec::new(),
            schedule: Vec::new(),
            dependencies: Vec::new(),
            triggers: vec![Trigger::Ipc, Trigger::Demand],
            restart: RestartPolicy::Exponential {
                max_restarts: 5,
                base_ms: 500,
            },
            security: SecuritySpec {
                egress: "allowlist".to_string(),
                secret_scope: "llm".to_string(),
            },
            ui: None,
            icon: None,
            window: None,
            access: None,
        },
    };
    Ok(manifest)
}

/// Built-in app-manager with the release signature checked at admission.
pub fn app_manager_manifest(worker: &AgentManifest) -> Result<AgentManifest> {
    let mut manifest = app_manager_manifest_unsigned(worker)?;
    manifest.metadata.digest = manifest.compute_digest()?;
    manifest.signature = Some(APP_MANAGER_SIGNATURE.to_string());
    manifest.validate()?;
    Ok(manifest)
}

fn derived_tools(capabilities: &CapabilitySet) -> Vec<String> {
    capabilities
        .as_slice()
        .iter()
        .filter_map(|cap| match cap {
            crate::cap::Capability::Tool { name } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn derived_paths(capabilities: &CapabilitySet) -> Vec<Value> {
    capabilities
        .as_slice()
        .iter()
        .filter_map(|cap| match cap {
            crate::cap::Capability::Path { path, rights } => Some(json!({
                "path": path,
                "read": rights.read,
                "write": rights.write,
                "execute": rights.execute,
            })),
            _ => None,
        })
        .collect()
}

fn derived_network(capabilities: &CapabilitySet) -> Vec<Value> {
    capabilities
        .as_slice()
        .iter()
        .filter_map(|cap| match cap {
            crate::cap::Capability::Net { host, port, proto } => Some(json!({
                "host": host,
                "port": port,
                "proto": proto.as_str(),
            })),
            _ => None,
        })
        .collect()
}

fn validate_derived_manifest_fields(
    spec: &Map<String, Value>,
    capabilities: &CapabilitySet,
) -> Result<()> {
    let tools = spec
        .get("tools")
        .ok_or_else(|| invalid("manifest missing tools"))?;
    if tools != &json!(derived_tools(capabilities)) {
        return Err(invalid(
            "manifest tools must exactly match the Tool capabilities",
        ));
    }
    let paths = spec
        .get("paths")
        .ok_or_else(|| invalid("manifest missing paths"))?;
    if paths != &json!(derived_paths(capabilities)) {
        return Err(invalid(
            "manifest paths must exactly match the Path capabilities",
        ));
    }
    let network = spec
        .get("network")
        .ok_or_else(|| invalid("manifest missing network"))?;
    if network != &json!(derived_network(capabilities)) {
        return Err(invalid(
            "manifest network must exactly match the Net capabilities",
        ));
    }
    Ok(())
}

fn parse_manifest_list<T>(
    spec: &Map<String, Value>,
    key: &str,
    parse_item: fn(&Value) -> Result<T>,
) -> Result<Vec<T>> {
    let value = spec
        .get(key)
        .ok_or_else(|| invalid(format!("manifest missing {key}")))?;
    let items = value
        .as_array()
        .ok_or_else(|| invalid(format!("manifest {key} must be an array")))?;
    items.iter().map(parse_item).collect()
}

fn get_str<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("missing string field '{key}'")))
}

pub const MAX_ICON_BYTES: usize = 16 * 1024;

fn valid_icon_data_uri(text: &str) -> bool {
    let Some((head, payload)) = text.split_once(',') else {
        return false;
    };
    let head = head.to_ascii_lowercase();
    let prefix_ok = [
        "data:image/svg+xml;base64",
        "data:image/png;base64",
        "data:image/jpeg;base64",
        "data:image/webp;base64",
    ]
    .iter()
    .any(|prefix| head == *prefix);
    if !prefix_ok || payload.is_empty() {
        return false;
    }
    payload
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
}

fn valid_icon_base64(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
}

/// Validate the optional desktop icon. It is either a base64 `data:image/...`
/// URI or `{ "type": "svg"|"png"|"jpeg"|"webp"|"data", "value": ... }`.
/// Raw SVG is rendered through an `<img>` data URI, so scripts/event handlers
/// and foreignObject are rejected at admission time.
pub fn validate_manifest_icon(value: &Value) -> Result<()> {
    let (kind, data) = match value {
        Value::String(text) => ("data", text.as_str()),
        Value::Object(map) => {
            ensure_known(map, &["type", "value"])?;
            let kind = map
                .get("type")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("icon.type must be a string"))?;
            let data = map
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("icon.value must be a string"))?;
            (kind, data)
        }
        _ => {
            return Err(invalid(
                "icon must be a data URI string or {type,value} object",
            ))
        }
    };
    if data.len() > MAX_ICON_BYTES {
        return Err(invalid(format!(
            "icon is too large (max {MAX_ICON_BYTES} bytes)"
        )));
    }
    match kind {
        "data" => {
            if !valid_icon_data_uri(data.trim()) {
                return Err(invalid(
                    "icon data URI must be data:image/(svg+xml|png|jpeg|webp);base64,...",
                ));
            }
        }
        "svg" => {
            let svg = data.trim();
            if !svg.starts_with("<svg") {
                return Err(invalid("svg icon must start with <svg"));
            }
            let lower = svg.to_ascii_lowercase();
            for forbidden in [
                "<script",
                "<foreignobject",
                "javascript:",
                "onload=",
                "onerror=",
                "onclick=",
            ] {
                if lower.contains(forbidden) {
                    return Err(invalid(format!(
                        "svg icon contains forbidden markup: {forbidden}"
                    )));
                }
            }
        }
        "png" | "jpeg" | "jpg" | "webp" => {
            if !valid_icon_base64(data) {
                return Err(invalid("icon.value must be base64 data"));
            }
        }
        _ => return Err(invalid(format!("unknown icon type '{kind}'"))),
    }
    Ok(())
}

fn ensure_known(object: &Map<String, Value>, allowed: &[&str]) -> Result<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(format!("unknown manifest field '{key}'")));
        }
    }
    Ok(())
}

fn validate_name(kind: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() || value.contains(char::is_whitespace) {
        return Err(invalid(format!(
            "{kind} must be non-empty and whitespace-free"
        )));
    }
    Ok(())
}

fn local_public_key() -> Result<PublicKey> {
    // Fail closed: a missing local key must never fall back to the package or
    // development key. The environment override is a *path* used by tests.
    let path =
        std::env::var(LOCAL_PUBLIC_KEY_ENV).unwrap_or_else(|_| LOCAL_PUBLIC_KEY_PATH.to_string());
    let text = std::fs::read_to_string(&path)
        .map_err(|err| invalid(format!("local manifest key {path}: {err}")))?;
    let bytes = unhex(text.trim())?;
    if bytes.len() != 32 {
        return Err(invalid(format!(
            "local manifest key must be 32 bytes, got {}",
            bytes.len()
        )));
    }
    PublicKey::from_slice(&bytes)
        .map_err(|err| invalid(format!("invalid local manifest key: {err:?}")))
}

fn public_key() -> Result<PublicKey> {
    // Production images ship the public key; local tests fall back to the
    // compile-time development key.
    if let Ok(text) = std::fs::read_to_string("/etc/harness/trust/agent.pub") {
        if let Ok(bytes) = unhex(text.trim()) {
            if let Ok(key) = PublicKey::from_slice(&bytes) {
                return Ok(key);
            }
        }
    }
    PublicKey::from_slice(&DEV_PUBLIC_KEY)
        .map_err(|err| invalid(format!("invalid manifest public key: {err:?}")))
}

fn unhex(text: &str) -> Result<Vec<u8>> {
    if text.len() % 2 != 0 {
        return Err(invalid("odd signature hex length"));
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks(2) {
        let high = hex_nibble(pair[0])?;
        let low = hex_nibble(pair[1])?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Result<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(invalid("bad signature hex")),
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_manifest_roundtrips_and_digest_binds() {
        let worker = worker_coder_manifest().unwrap();
        let parsed = AgentManifest::from_json(&worker.to_json()).unwrap();
        assert_eq!(parsed, worker);
        let mut tampered = worker.to_json();
        tampered["spec"]["goal"] = json!("evil");
        assert!(AgentManifest::from_json(&tampered).is_err());
        let mut unsigned = worker.to_json();
        unsigned.as_object_mut().unwrap().remove("signature");
        assert!(AgentManifest::from_json(&unsigned).is_err());
        let mut bad_signature = worker.to_json();
        bad_signature["signature"] = json!("00");
        assert!(AgentManifest::from_json(&bad_signature).is_err());
    }

    #[test]
    fn ui_contract_is_optional_and_digest_bound() {
        use harnessos_agent_ui::{A2uiSpec, UiSpec, CATALOG_ID};
        let mut worker = worker_coder_manifest().unwrap();
        assert!(worker.spec_json().get("ui").is_none());
        let before = worker.compute_digest().unwrap();
        worker.spec.ui = Some(UiSpec::A2ui(A2uiSpec {
            catalog: CATALOG_ID.to_string(),
            messages: vec![
                json!({"version":"1.0","createSurface":{"surfaceId":"main","catalogId":CATALOG_ID}}),
                json!({"version":"1.0","updateComponents":{"surfaceId":"main","components":[
                    {"id":"root","component":"Text","text":"hello"}
                ]}}),
            ],
            sidebar_messages: Vec::new(),
            widget_messages: Vec::new(),
            actions: Default::default(),
            sources: Default::default(),
            auto: None,
            blueprint: None,
        }));
        assert!(worker.spec_json().get("ui").is_some());
        let after = worker.compute_digest().unwrap();
        assert_ne!(before, after);
        let parsed = AgentManifest::from_json_unverified(&worker.to_json()).unwrap();
        assert_eq!(parsed.spec.ui, worker.spec.ui);
    }

    #[test]
    fn demo_user_fixture_is_signed_and_installable() {
        let value: Value =
            serde_json::from_str(include_str!("../../../tests/agent/fixtures/demo-user.json"))
                .unwrap();
        let manifest = AgentManifest::from_json(&value).unwrap();
        assert_eq!(manifest.metadata.name, "demo-user");
        assert_eq!(manifest.spec.exposure, Exposure::User);
        assert_eq!(manifest.spec.model.profile.as_deref(), Some("local"));
        assert_eq!(manifest.spec.thinking, Some(false));
    }

    #[test]
    fn manifest_icon_roundtrips_and_is_validated() {
        let mut worker = worker_coder_manifest_unsigned().unwrap();
        let icon =
            json!({"type": "svg", "value": "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"});
        worker.metadata.icon = Some(icon.clone());
        assert_eq!(worker.to_json()["metadata"]["icon"], icon);
        let parsed = AgentManifest::from_json_unverified(&worker.to_json()).unwrap();
        assert_eq!(parsed.icon(), Some(&icon));
        assert!(validate_manifest_icon(&icon).is_ok());
        assert!(validate_manifest_icon(&json!({
            "type": "svg", "value": "<svg onload=\"x\"></svg>"
        }))
        .is_err());
        assert!(validate_manifest_icon(&json!("https://example.com/x.png")).is_err());
        assert!(validate_manifest_icon(&json!({
            "type": "data", "value": "data:image/png;base64,aGVsbG8="
        }))
        .is_ok());
        assert!(validate_manifest_icon(&json!({
            "type": "svg", "value": "<svg><foreignObject></foreignObject></svg>"
        }))
        .is_err());
    }

    #[test]
    fn builtin_manifests_have_exposure_and_lifecycle_policy() {
        let worker = worker_coder_manifest().unwrap();
        assert_eq!(worker.spec.exposure, Exposure::None);
        assert_eq!(worker.spec.lifecycle, Lifecycle::Ephemeral);
        assert_eq!(worker.spec.orchestration.max_children, 0);
        let assistant = assistant_manifest(&worker).unwrap();
        assert_eq!(assistant.spec.exposure, Exposure::User);
        assert_eq!(assistant.spec.lifecycle, Lifecycle::Persistent);
        assert!(assistant.spec.orchestration.max_children > 0);
    }

    #[test]
    fn app_manager_manifest_is_t2_system_with_manage_apps() {
        let worker = worker_coder_manifest().unwrap();
        let manager = app_manager_manifest(&worker).unwrap();
        assert_eq!(manager.metadata.name, "app-manager");
        assert_eq!(manager.spec.kind, AgentKind::System);
        assert_eq!(manager.spec.exposure, Exposure::User);
        assert_eq!(manager.spec.trust, TrustTier::T2);
        assert_eq!(manager.metadata.origin, Origin::Package);
        assert!(manager.metadata.origin == Origin::Package);
        assert!(manager
            .spec
            .capabilities
            .as_slice()
            .iter()
            .any(|cap| matches!(cap, crate::cap::Capability::ManageApps)));
        for name in [
            "http.fetch",
            "pkg.install",
            "app.install",
            "agent.define",
            "bash",
        ] {
            assert!(
                manager.spec.capabilities.as_slice().iter().any(|cap| {
                    matches!(cap, crate::cap::Capability::Tool { name: tool } if tool == name)
                }),
                "app-manager must have {name}"
            );
        }
        assert!(manager.validate().is_ok());
    }

    #[test]
    fn assistant_can_spawn_only_worker_digest() {
        let worker = worker_coder_manifest().unwrap();
        let assistant = assistant_manifest(&worker).unwrap();
        let spawn = assistant
            .spec
            .capabilities
            .as_slice()
            .iter()
            .find_map(|cap| match cap {
                crate::cap::Capability::Spawn { manifest_digest } => Some(manifest_digest),
                _ => None,
            })
            .expect("assistant needs spawn cap");
        assert_eq!(spawn, &worker.metadata.digest);
        for name in [
            "http.fetch",
            "pkg.install",
            "app.install",
            "agent.define",
            "bash",
        ] {
            assert!(
                assistant.spec.capabilities.as_slice().iter().any(|cap| {
                    matches!(cap, crate::cap::Capability::Tool { name: tool } if tool == name)
                }),
                "assistant must have {name}"
            );
        }
    }

    #[test]
    fn local_origin_binds_into_digest_and_signs_with_seed() {
        let package = worker_coder_manifest().unwrap();
        let mut local = worker_coder_manifest().unwrap();
        local.metadata.origin = Origin::Local;
        local.spec.trust = crate::state::TrustTier::T3;
        local.metadata.digest = local.compute_digest().unwrap();
        assert_ne!(local.metadata.digest, package.metadata.digest);
        assert_eq!(
            local.body_json()["metadata"]["origin"],
            json!("local"),
            "local origin must be digest-bound"
        );
        assert!(local.body_json()["metadata"].get("digest").is_none());
        assert!(package.body_json()["metadata"].get("origin").is_none());

        let seed = [7u8; 32];
        local.sign_with_seed(&seed).unwrap();
        let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(seed));
        let public_hex = hex_lower(key.pk.as_ref());
        local.verify_signature_with_key(&public_hex).unwrap();

        // A local manifest that claims a higher trust tier is rejected before
        // the signature is even considered.
        local.spec.trust = crate::state::TrustTier::T2;
        local.metadata.digest = local.compute_digest().unwrap();
        assert!(local.verify_signature().is_err());
    }

    #[test]
    fn local_manifest_roundtrips_through_json() {
        let mut local = worker_coder_manifest().unwrap();
        local.metadata.origin = Origin::Local;
        local.spec.trust = crate::state::TrustTier::T3;
        local.sign_with_seed(&[9u8; 32]).unwrap();
        let value = local.to_json();
        assert_eq!(value["metadata"]["origin"], json!("local"));
        let parsed = AgentManifest::from_json_unverified(&value).unwrap();
        assert_eq!(parsed.metadata.origin, Origin::Local);
        assert_eq!(parsed.metadata.digest, local.metadata.digest);
    }

    #[test]
    fn to_acb_uses_manifest_digest_and_caps() {
        let worker = worker_coder_manifest().unwrap();
        let acb = worker
            .to_acb(
                AgentId::parse("a-worker-1").unwrap(),
                ContextId::parse("ctx-worker-1").unwrap(),
                TraceId::parse("t-worker-1").unwrap(),
            )
            .unwrap();
        assert_eq!(acb.manifest_digest, worker.metadata.digest);
        assert_eq!(acb.caps, worker.spec.capabilities);
        assert_eq!(acb.resources, worker.spec.resources);
    }
    #[test]
    fn template_is_v2_and_parses_unsigned() {
        let value: Value =
            serde_json::from_str(include_str!("../../../image/templates/agent.v2.json")).unwrap();
        assert_eq!(value["apiVersion"], json!("harness/v2"));
        let manifest = AgentManifest::from_json_unverified(&value).unwrap();
        assert_eq!(manifest.metadata.name, "example-agent");
        assert!(manifest.spec.runtimes.is_empty());
        assert!(manifest.spec.services.is_empty());
        assert!(manifest.spec.schedule.is_empty());
        assert!(manifest.spec.dependencies.is_empty());
        assert_eq!(
            value["spec"]["tools"],
            json!(["fs.read", "fs.write", "fs.edit", "glob", "grep", "bash", "calc"])
        );
        assert_eq!(value["spec"]["network"], json!([]));
    }

    #[test]
    fn manifest_v2_declarations_roundtrip() {
        let mut worker = worker_coder_manifest_unsigned().unwrap();
        worker.spec.runtimes = vec![RuntimeRequirement {
            name: "rust".to_string(),
            version: Some("1.92.0".to_string()),
        }];
        worker.spec.services = vec![ServiceSpec {
            name: "web".to_string(),
            command: vec![
                "/work/app/server".to_string(),
                "--port".to_string(),
                "8000".to_string(),
            ],
            cwd: Some("/work/app".to_string()),
            ports: vec![8000],
            expose: vec![8000],
            data: Some("/work/data".to_string()),
            env: BTreeMap::from([("APP_ENV".to_string(), "production".to_string())]),
            health: Some(ServiceHealth {
                url: "http://127.0.0.1:8000/health".to_string(),
                interval_s: 10,
            }),
            restart: RestartPolicy::Once,
        }];
        worker.spec.schedule = vec![ScheduleSpec {
            every_s: 60,
            prompt: "Check the health endpoint and update the UI".to_string(),
            enabled: true,
        }];
        worker.spec.dependencies = vec![PackageDependency {
            kind: PackageKind::Runtime,
            name: "rust".to_string(),
            version: Some("1.92.0".to_string()),
        }];
        worker.metadata.digest = worker.compute_digest().unwrap();
        let value = worker.to_json();
        assert_eq!(value["apiVersion"], json!("harness/v2"));
        assert_eq!(
            value["spec"]["tools"],
            json!([
                "fs.read",
                "fs.write",
                "fs.edit",
                "glob",
                "grep",
                "bash",
                "calc",
                "ui.update"
            ])
        );
        assert_eq!(value["spec"]["paths"][0]["path"], json!("/work"));
        assert_eq!(value["spec"]["network"], json!([]));
        assert_eq!(value["spec"]["runtimes"][0]["name"], json!("rust"));
        assert_eq!(value["spec"]["services"][0]["name"], json!("web"));
        assert_eq!(value["spec"]["schedule"][0]["every_s"], json!(60));
        assert_eq!(value["spec"]["dependencies"][0]["kind"], json!("runtime"));
        let parsed = AgentManifest::from_json_unverified(&value).unwrap();
        assert_eq!(parsed.spec, worker.spec);
    }

    #[test]
    fn manifest_v2_rejects_tampered_derived_fields() {
        let worker = worker_coder_manifest().unwrap();
        let mut tools_tampered = worker.to_json();
        tools_tampered["spec"]["tools"] = json!(["fs.read"]);
        assert!(AgentManifest::from_json(&tools_tampered).is_err());
        let mut paths_tampered = worker.to_json();
        paths_tampered["spec"]["paths"][0]["write"] = json!(false);
        assert!(AgentManifest::from_json(&paths_tampered).is_err());
        let mut version_tampered = worker.to_json();
        version_tampered["apiVersion"] = json!("harness/v1");
        assert!(AgentManifest::from_json(&version_tampered).is_err());
    }

    #[test]
    fn manifest_v2_validates_services_schedules_and_dependencies() {
        let mut service = ServiceSpec {
            name: "web".to_string(),
            command: vec!["/work/app".to_string()],
            cwd: Some("/work".to_string()),
            ports: vec![8000],
            expose: vec![8000],
            data: None,
            env: BTreeMap::new(),
            health: None,
            restart: RestartPolicy::Never,
        };
        service.validate().unwrap();
        service.cwd = Some("/etc".to_string());
        assert!(service.validate().is_err());
        service.cwd = Some("/work".to_string());
        service.expose = vec![9000];
        assert!(service.validate().is_err());
        let mut schedule = ScheduleSpec {
            every_s: 59,
            prompt: "short".to_string(),
            enabled: true,
        };
        assert!(schedule.validate().is_err());
        schedule.every_s = 30;
        schedule.prompt = "a valid prompt text".to_string();
        schedule.validate().unwrap();
        let dependency = PackageDependency {
            kind: PackageKind::Tool,
            name: "bad/name".to_string(),
            version: None,
        };
        assert!(dependency.validate().is_err());
    }

    #[test]
    fn manifest_window_defaults_and_roundtrips() {
        assert_eq!(WindowSpec::default().effective(false), (true, true));
        assert_eq!(WindowSpec::default().effective(true), (false, false));
        let spec = WindowSpec {
            chat: Some(false),
            sidebar: Some(true),
        };
        assert_eq!(spec.effective(true), (false, true));

        let mut worker = worker_coder_manifest_unsigned().unwrap();
        assert!(worker.to_json()["spec"].get("window").is_none());
        worker.spec.window = Some(spec.clone());
        worker.metadata.digest = worker.compute_digest().unwrap();
        let json = worker.to_json();
        assert_eq!(json["spec"]["window"]["chat"], json!(false));
        assert_eq!(json["spec"]["window"]["sidebar"], json!(true));
        let parsed = WindowSpec::from_json(&json["spec"]["window"]).unwrap();
        assert_eq!(parsed, spec);
        assert!(WindowSpec::from_json(&json!({"chat": "no"})).is_err());
    }
}
