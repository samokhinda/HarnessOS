//! Draft → canonical manifest compiler for locally defined agents.
//!
//! A *draft* is the model-facing (and GUI-facing) request: a name, a goal, a
//! list of tools and paths, optional model/limits. It is deliberately **not**
//! a manifest: the compiler is the only place that turns it into capabilities,
//! and it attenuates every field against the principal that asked for it.
//!
//! Rules (security invariants):
//! - a child agent's tools/paths/model/resources are a subset of the caller's;
//! - `/etc`, `/boot`, `/dev`, `/proc`, `/sys`, `/run` and `/var/lib/harness`
//!   are never grantable through a draft, not even by root;
//! - an agent-initiated draft always yields `exposure: none` and
//!   `orchestration: 0/0`;
//! - the result is `origin: local`, `trust: T3`; signing is done by the caller.

use harnessos_agent_core::{
    AgentId, AgentKind, AgentManifest, Capability, CapabilitySet, Exposure, Lifecycle,
    ManifestMetadata, ManifestSpec, ModelMode, ModelPolicy, NetProto, Orchestration, Origin,
    PackageDependency, PathRights, ResourceLimits, RestartPolicy, RuntimeRequirement, ScheduleSpec,
    SecuritySpec, ServiceSpec, Trigger, TrustTier, WindowSpec,
};
use serde_json::Value;
use std::collections::BTreeMap;

/// Installed gateway profiles and whether each needs data egress.
/// `harnessd` builds it from `/etc/llmgw.json` and passes it in so the
/// compiler can derive `security.egress` and reject unknown profiles.
pub type ModelCatalog = BTreeMap<String, bool>;

/// Paths a draft may never grant, regardless of who compiles it.
const DENIED_PATH_PREFIXES: &[&str] = &[
    "/etc",
    "/boot",
    "/dev",
    "/proc",
    "/sys",
    "/run",
    "/var/lib/harness",
];

/// Tools that are only meaningful for the OS itself; a draft can never add
/// them to a new agent.
const DENIED_TOOLS: &[&str] = &[
    "pkg.install",
    "pkg.sign",
    "dev.build",
    "dev.install",
    "pkg.list",
    "agent.define",
    "agent.catalog",
    "app.list",
    "app.search",
    "app.show",
    "app.check-updates",
    "app.verify",
    "app.pack",
    "app.install",
    "app.remove",
    "app.update",
    "app.rollback",
    "app.promote",
];

const MAX_GOAL_CHARS: usize = 1024;
const MIN_GOAL_CHARS: usize = 8;
const MAX_TOOLS: usize = 24;
const MAX_PATHS: usize = 8;

/// Who is asking for the agent.
pub enum Principal<'a> {
    /// Root operator: CLI or the GUI broker. Still subject to the hard
    /// denylist and the default budget, but may choose exposure/lifecycle.
    Root,
    /// A running agent: everything is attenuated against its own caps.
    Agent {
        id: &'a AgentId,
        caps: &'a CapabilitySet,
    },
}

#[derive(Debug)]
pub struct CompiledDraft {
    pub manifest: AgentManifest,
    /// True when an agent principal asked for `"spawn": true`. The manager
    /// translates this into a spawn grant for the exact resulting digest.
    pub spawn_grant: bool,
}

fn parse_access(value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text))
            if matches!(text.as_str(), "read-only" | "workspace" | "full") =>
        {
            Ok(Some(text.clone()))
        }
        Some(Value::String(text)) => Err(format!(
            "access must be read-only, workspace or full (got '{text}')"
        )),
        Some(_) => Err("access must be a string".to_string()),
    }
}

/// Compile one draft into a manifest for `origin: local`, `trust: T3`.
pub fn compile(
    draft: &Value,
    principal: &Principal<'_>,
    parent: Option<&AgentManifest>,
    catalog: &ModelCatalog,
) -> Result<CompiledDraft, String> {
    let object = draft
        .as_object()
        .ok_or_else(|| "draft must be a JSON object".to_string())?;
    reject_unknown(
        object,
        &[
            "name",
            "goal",
            "tools",
            "pinned",
            "paths",
            "network",
            "runtimes",
            "services",
            "schedule",
            "dependencies",
            "model",
            "limits",
            "lifecycle",
            "thinking",
            "spawn",
            "exposure",
            "ui",
            "icon",
            "window",
            "access",
        ],
        "draft",
    )?;

    let name = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "draft requires a string 'name'".to_string())?
        .trim()
        .to_ascii_lowercase();
    validate_name(&name)?;

    let goal = object
        .get("goal")
        .and_then(Value::as_str)
        .ok_or_else(|| "draft requires a string 'goal'".to_string())?
        .trim()
        .to_string();
    let goal_chars = goal.chars().count();
    if !(MIN_GOAL_CHARS..=MAX_GOAL_CHARS).contains(&goal_chars) {
        return Err(format!(
            "goal must be {MIN_GOAL_CHARS}..{MAX_GOAL_CHARS} characters (got {goal_chars})"
        ));
    }
    if goal.contains('\0') {
        return Err("goal must not contain NUL".to_string());
    }

    let (parent_caps, parent_model, parent_limits) = match (principal, parent) {
        // The token caps are authoritative for attenuation; the manifest adds
        // model/resource defaults and the orchestration policy.
        (Principal::Agent { caps, .. }, Some(parent)) => (
            Some(*caps),
            Some(parent.spec.model.clone()),
            Some(parent.spec.resources),
        ),
        (Principal::Agent { id, .. }, None) => {
            return Err(format!(
                "agent {id} cannot define an agent: its manifest is unavailable"
            ))
        }
        (Principal::Root, Some(parent)) => (
            Some(&parent.spec.capabilities),
            Some(parent.spec.model.clone()),
            Some(parent.spec.resources),
        ),
        (Principal::Root, None) => (None, None, None),
    };

    let manage_apps = matches!(principal, Principal::Agent { .. })
        && parent_caps.is_some_and(|caps| {
            caps.as_slice()
                .iter()
                .any(|cap| matches!(cap, harnessos_agent_core::cap::Capability::ManageApps))
        });
    let tools = compile_tools(object.get("tools"), principal, parent_caps, manage_apps)?;
    let paths = compile_paths(object.get("paths"), principal, parent_caps)?;
    let network = compile_network(object.get("network"), principal, parent_caps, manage_apps)?;
    let runtimes = compile_runtimes(object.get("runtimes"), principal, parent, manage_apps)?;
    let services = compile_services(object.get("services"), principal, parent, manage_apps)?;
    let schedule = compile_schedule(object.get("schedule"), principal, manage_apps)?;
    let dependencies =
        compile_dependencies(object.get("dependencies"), principal, parent, manage_apps)?;
    let model = compile_model(
        object.get("model"),
        parent_model,
        principal,
        catalog,
        manage_apps,
    )?;
    let resources = compile_limits(object.get("limits"), parent_limits)?;
    let lifecycle = match (principal, manage_apps) {
        (Principal::Agent { .. }, false) => Lifecycle::Ephemeral,
        (Principal::Agent { .. }, true) | (Principal::Root, _) => {
            match object.get("lifecycle").and_then(Value::as_str) {
                Some("persistent") => Lifecycle::Persistent,
                _ => Lifecycle::Ephemeral,
            }
        }
    };
    let exposure = match principal {
        // A model-created agent never appears in the UI on its own; a human
        // promotes it explicitly (`agent promote`).
        Principal::Agent { .. } => Exposure::None,
        Principal::Root => match object.get("exposure").and_then(Value::as_str) {
            Some("user") => Exposure::User,
            Some("ipc") => Exposure::Ipc,
            _ => Exposure::None,
        },
    };
    if matches!(principal, Principal::Agent { .. })
        && object.get("exposure").is_some_and(|value| value != "none")
    {
        return Err(
            "an agent cannot request exposure; the operator promotes agents explicitly".to_string(),
        );
    }
    let thinking = object.get("thinking").and_then(Value::as_bool);
    let requested_spawn = object
        .get("spawn")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let spawn_grant = matches!(principal, Principal::Agent { .. }) && requested_spawn;

    let mut capabilities = paths;
    capabilities.extend(tools);
    capabilities.extend(network);
    if let Some(model_cap) = model_capability(&model) {
        capabilities.push(model_cap);
    }

    let profile = model.profile.as_deref().unwrap_or("local");
    let profile_egress = catalog.get(profile).copied().unwrap_or(false);
    let (egress, secret_scope) = match principal {
        Principal::Root => {
            if profile_egress {
                ("allowlist", "llm")
            } else {
                ("none", "none")
            }
        }
        Principal::Agent { .. } => {
            if profile_egress
                && parent
                    .map(|parent| parent.spec.security.egress == "none")
                    .unwrap_or(true)
            {
                return Err(format!(
                    "model profile '{profile}' needs network egress, but the parent agent forbids it"
                ));
            }
            if profile_egress {
                ("allowlist", "llm")
            } else {
                ("none", "none")
            }
        }
    };

    let restart = match lifecycle {
        Lifecycle::Persistent => RestartPolicy::Exponential {
            max_restarts: 5,
            base_ms: 500,
        },
        Lifecycle::Ephemeral => RestartPolicy::Never,
    };

    let ui = object
        .get("ui")
        .map(harnessos_agent_ui::UiSpec::from_json)
        .transpose()
        .map_err(|err| err.to_string())?;
    if ui.is_some() && matches!(principal, Principal::Agent { .. }) && !manage_apps {
        return Err("only the app-manager may define apps with a UI".to_string());
    }
    let icon = object.get("icon").cloned();
    let window = object
        .get("window")
        .map(WindowSpec::from_json)
        .transpose()
        .map_err(|err| err.to_string())?;
    let access = parse_access(object.get("access"))?;
    if let Some(icon) = icon.as_ref() {
        harnessos_agent_core::validate_manifest_icon(icon).map_err(|err| err.to_string())?;
    }

    let mut manifest = AgentManifest {
        metadata: ManifestMetadata {
            name,
            version: "1.0.0".to_string(),
            vendor: "local".to_string(),
            digest: harnessos_agent_core::Digest::zero(),
            origin: Origin::Local,
            icon,
        },
        spec: ManifestSpec {
            kind: AgentKind::App,
            exposure,
            lifecycle,
            orchestration: Orchestration {
                max_children: 0,
                max_depth: 0,
            },
            trust: TrustTier::T3,
            image: harnessos_agent_core::Digest::zero(),
            entrypoint: "/usr/lib/harness/agentd".to_string(),
            goal,
            model,
            thinking,
            capabilities: CapabilitySet::new(capabilities),
            resources,
            runtimes,
            services,
            schedule,
            dependencies,
            triggers: vec![Trigger::Ipc, Trigger::Demand],
            restart,
            security: SecuritySpec {
                egress: egress.to_string(),
                secret_scope: secret_scope.to_string(),
            },
            ui,
            icon: None,
            window,
            access,
        },
        signature: None,
    };
    if let Some(ui) = &manifest.spec.ui {
        let tools: Vec<String> = manifest
            .spec
            .capabilities
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                harnessos_agent_core::cap::Capability::Tool { name } => Some(name.clone()),
                _ => None,
            })
            .collect();
        ui.validate(&tools).map_err(|err| err.to_string())?;
    }
    manifest.metadata.digest = manifest
        .compute_digest()
        .map_err(|err| format!("digest: {err}"))?;
    Ok(CompiledDraft {
        manifest,
        spawn_grant,
    })
}

fn validate_name(name: &str) -> Result<(), String> {
    let valid = name.len() >= 2
        && name.len() <= 31
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.ends_with('-');
    if !valid {
        return Err(
            "name must be a slug: ^[a-z][a-z0-9-]{1,30}$, no leading/trailing '-'".to_string(),
        );
    }
    if name == "assistant" {
        return Err("name 'assistant' is reserved for the built-in agent".to_string());
    }
    Ok(())
}

/// Apply operator-only settings to an existing local T3 manifest. The agent
/// identity, trust tier, UI and non-tool/path/model capabilities (spawn,
/// ManageApps, IPC, secrets) are preserved. Tools/paths are still passed
/// through the same operator denylist as a root draft.
pub fn apply_local_settings(
    manifest: &AgentManifest,
    settings: &Value,
    catalog: &ModelCatalog,
) -> Result<AgentManifest, String> {
    let object = settings
        .as_object()
        .ok_or_else(|| "settings must be a JSON object".to_string())?;
    reject_unknown(
        object,
        &[
            "goal",
            "exposure",
            "lifecycle",
            "thinking",
            "model",
            "tools",
            "pinned",
            "paths",
            "network",
            "runtimes",
            "services",
            "schedule",
            "dependencies",
            "limits",
            "access",
            "window",
        ],
        "settings",
    )?;
    let mut out = manifest.clone();
    if let Some(goal) = object.get("goal") {
        let goal = goal
            .as_str()
            .ok_or_else(|| "goal must be a string".to_string())?
            .trim()
            .to_string();
        let count = goal.chars().count();
        if !(MIN_GOAL_CHARS..=MAX_GOAL_CHARS).contains(&count) {
            return Err(format!(
                "goal must be {MIN_GOAL_CHARS}..={MAX_GOAL_CHARS} characters (got {count})"
            ));
        }
        if goal.contains('\0') {
            return Err("goal must not contain NUL".to_string());
        }
        out.spec.goal = goal;
    }
    if let Some(exposure) = object.get("exposure") {
        out.spec.exposure = Exposure::parse(
            exposure
                .as_str()
                .ok_or_else(|| "exposure must be a string".to_string())?,
        )
        .map_err(|err| err.to_string())?;
    }
    if let Some(lifecycle) = object.get("lifecycle") {
        out.spec.lifecycle = match lifecycle.as_str() {
            Some("persistent") => Lifecycle::Persistent,
            Some("ephemeral") => Lifecycle::Ephemeral,
            Some(other) => return Err(format!("unknown lifecycle '{other}'")),
            None => return Err("lifecycle must be a string".to_string()),
        };
    }
    if let Some(thinking) = object.get("thinking") {
        out.spec.thinking = match thinking {
            Value::Null => None,
            Value::Bool(value) => Some(*value),
            _ => return Err("thinking must be true, false or null".to_string()),
        };
    }
    let mut capabilities = out.spec.capabilities.as_slice().to_vec();
    if object.contains_key("model") {
        let model = compile_model(
            object.get("model"),
            Some(out.spec.model.clone()),
            &Principal::Root,
            catalog,
            false,
        )?;
        out.spec.model = model;
        capabilities.retain(|cap| !matches!(cap, Capability::Model { .. }));
        if let Some(model_cap) = model_capability(&out.spec.model) {
            capabilities.push(model_cap);
        }
        // Local settings are operator-authored. Switching to a cloud profile
        // must update the manifest egress declaration so the agent is not
        // permanently filtered to local profiles. Switching the default back
        // to a local profile must NOT downgrade an existing egress grant:
        // signed agents keep their allowlist, and the operator must still be
        // able to choose an installed cloud profile for a session (the model
        // selector would otherwise hide new models while the settings dialog
        // still lists them).
        if let Some(profile) = out.spec.model.profile.as_deref() {
            let profile_egress = catalog.get(profile).copied().unwrap_or(false);
            if profile_egress {
                out.spec.security.egress = "allowlist".to_string();
                out.spec.security.secret_scope = "llm".to_string();
            }
        }
    }
    if object.contains_key("tools") {
        let tools = compile_tools(object.get("tools"), &Principal::Root, None, false)?;
        capabilities.retain(|cap| !matches!(cap, Capability::Tool { .. }));
        capabilities.extend(tools);
    }
    if object.contains_key("paths") {
        let paths = compile_paths(object.get("paths"), &Principal::Root, None)?;
        capabilities.retain(|cap| !matches!(cap, Capability::Path { .. }));
        capabilities.extend(paths);
    }
    if object.contains_key("network") {
        let network = compile_network(object.get("network"), &Principal::Root, None, true)?;
        capabilities.retain(|cap| !matches!(cap, Capability::Net { .. }));
        capabilities.extend(network);
    }
    if object.contains_key("runtimes") {
        out.spec.runtimes = compile_runtimes(object.get("runtimes"), &Principal::Root, None, true)?;
    }
    if object.contains_key("services") {
        out.spec.services = compile_services(object.get("services"), &Principal::Root, None, true)?;
    }
    if object.contains_key("schedule") {
        out.spec.schedule = compile_schedule(object.get("schedule"), &Principal::Root, true)?;
    }
    if object.contains_key("dependencies") {
        out.spec.dependencies =
            compile_dependencies(object.get("dependencies"), &Principal::Root, None, true)?;
    }
    if object.contains_key("limits") {
        out.spec.resources = compile_limits(object.get("limits"), Some(out.spec.resources))?;
    }
    if object.contains_key("access") {
        out.spec.access = parse_access(object.get("access"))?;
    }
    if object.contains_key("window") {
        let value = object.get("window").cloned().unwrap_or(Value::Null);
        out.spec.window = if value.is_null() {
            None
        } else {
            Some(WindowSpec::from_json(&value).map_err(|err| format!("window: {err}"))?)
        };
    }
    out.spec.capabilities = CapabilitySet::new(capabilities);
    out.spec
        .capabilities
        .validate()
        .map_err(|err| err.to_string())?;
    out.spec
        .model
        .validate()
        .map_err(|err| format!("model: {err}"))?;
    out.clear_signature();
    Ok(out)
}

fn compile_tools(
    value: Option<&Value>,
    principal: &Principal<'_>,
    parent_caps: Option<&CapabilitySet>,
    manage_apps: bool,
) -> Result<Vec<Capability>, String> {
    let requested: Vec<String> = match value {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(ToString::to_string)
                    .ok_or_else(|| "tools entries must be strings".to_string())
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("tools must be an array of strings".to_string()),
        // Default: inherit what the parent can do (minus orchestration tools),
        // so a worker behaves like its creator but can never exceed it.
        None => default_tools(principal, parent_caps, manage_apps),
    };
    let root = matches!(principal, Principal::Root);
    let max_tools = if root { 256 } else { MAX_TOOLS };
    if requested.len() > max_tools {
        return Err(format!("at most {max_tools} tools may be granted"));
    }
    let mut seen = Vec::new();
    let mut caps = Vec::new();
    for name in requested {
        let raw = name.trim().to_string();
        if raw.is_empty() {
            continue;
        }
        let name = harnessos_toolhub::canonicalize_grant(&raw);
        if seen.contains(&name) {
            continue;
        }
        // Local T3 agents are edited by the operator from agent settings;
        // the manifest tool list is authoritative there. Model-created drafts
        // still cannot self-grant orchestration/OS/admin tools.
        if !root && (name.starts_with("agent.") || name.starts_with("system.")) {
            return Err(format!(
                "tool '{name}' cannot be granted through a draft (orchestration/OS tools)"
            ));
        }
        if !root && DENIED_TOOLS.contains(&name.as_str()) {
            return Err(format!("tool '{name}' is reserved for the operator"));
        }
        if name.starts_with("mcp.") {
            if !harnessos_toolhub::valid_tool_grant(&name) {
                return Err(format!("invalid MCP grant '{name}'"));
            }
            // MCP is never self-granted: the child may only repeat a subset of
            // the parent's explicit grants, even for the app-manager.
            if let Some(parent_caps) = parent_caps {
                let covered = parent_caps.as_slice().iter().any(|cap| {
                    matches!(
                        cap,
                        Capability::Tool { name: parent }
                            if harnessos_toolhub::tool_grant_covers(parent, &name)
                    )
                });
                if !covered {
                    return Err(format!(
                        "tool '{name}' is not granted to you; allowed: {}",
                        allowed_tools(parent_caps)
                    ));
                }
            }
            seen.push(name.clone());
            caps.push(Capability::Tool { name });
            continue;
        }
        if harnessos_toolhub::definition(&name).is_none() {
            return Err(format!(
                "unknown tool '{name}'; available: {}",
                harnessos_toolhub::names().join(", ")
            ));
        }
        if !manage_apps {
            if let Some(parent_caps) = parent_caps {
                let covered = parent_caps.as_slice().iter().any(|cap| {
                    matches!(
                        cap,
                        Capability::Tool { name: parent }
                            if harnessos_toolhub::tool_grant_covers(parent, &name)
                    )
                });
                if !covered {
                    return Err(format!(
                        "tool '{name}' is not granted to you; allowed: {}",
                        allowed_tools(parent_caps)
                    ));
                }
            }
        }
        seen.push(name.clone());
        caps.push(Capability::Tool { name });
    }
    Ok(caps)
}

fn default_tools(
    principal: &Principal<'_>,
    parent_caps: Option<&CapabilitySet>,
    manage_apps: bool,
) -> Vec<String> {
    if manage_apps {
        return ["fs.read", "fs.write", "glob", "grep"]
            .iter()
            .map(ToString::to_string)
            .collect();
    }
    match (principal, parent_caps) {
        (Principal::Agent { .. }, Some(caps)) => allowed_tools(caps)
            .split(", ")
            .filter(|name| !name.is_empty() && !name.starts_with("agent."))
            .map(ToString::to_string)
            .collect(),
        _ => ["fs.read", "fs.write", "glob", "grep"]
            .iter()
            .map(ToString::to_string)
            .collect(),
    }
}

fn allowed_tools(caps: &CapabilitySet) -> String {
    let mut names: Vec<&str> = caps
        .as_slice()
        .iter()
        .filter_map(|cap| match cap {
            Capability::Tool { name } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    names.sort_unstable();
    names.join(", ")
}

fn compile_paths(
    value: Option<&Value>,
    _principal: &Principal<'_>,
    parent_caps: Option<&CapabilitySet>,
) -> Result<Vec<Capability>, String> {
    let requested: Vec<(String, PathRights)> = match value {
        Some(Value::Array(items)) => {
            if items.len() > MAX_PATHS {
                return Err(format!("at most {MAX_PATHS} paths may be granted"));
            }
            items
                .iter()
                .map(parse_path_grant)
                .collect::<Result<_, _>>()?
        }
        Some(_) => return Err("paths must be an array".to_string()),
        None => vec![("/work".to_string(), PathRights::READ_WRITE)],
    };
    let mut caps = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (path, rights) in requested {
        let path = normalize_path(&path)?;
        if seen.contains(&path) {
            continue;
        }
        if let Some(denied) = DENIED_PATH_PREFIXES
            .iter()
            .find(|prefix| path == **prefix || path.starts_with(&format!("{prefix}/")))
        {
            return Err(format!("path '{path}' is never grantable ({denied})"));
        }
        if let Some(parent_caps) = parent_caps {
            let covered = parent_caps.as_slice().iter().any(|cap| match cap {
                Capability::Path {
                    path: parent_path,
                    rights: parent_rights,
                } => {
                    (path == *parent_path || path.starts_with(&format!("{parent_path}/")))
                        && rights.is_subset_of(*parent_rights)
                }
                _ => false,
            });
            if !covered {
                return Err(format!(
                    "path '{path}' is not covered by your path capabilities"
                ));
            }
        }
        seen.push(path.clone());
        caps.push(Capability::Path { path, rights });
    }
    if caps.is_empty() {
        return Err("at least one path capability is required".to_string());
    }
    Ok(caps)
}

fn parse_path_grant(value: &Value) -> Result<(String, PathRights), String> {
    match value {
        Value::String(path) => Ok((path.clone(), PathRights::READ_WRITE)),
        Value::Object(object) => {
            reject_unknown(object, &["path", "read", "write", "execute"], "paths[]")?;
            let path = object
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "paths[] object requires a string 'path'".to_string())?;
            let read = object.get("read").and_then(Value::as_bool).unwrap_or(true);
            let write = object
                .get("write")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let execute = object
                .get("execute")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let rights = PathRights {
                read,
                write,
                execute,
            };
            if rights.is_empty() {
                return Err("paths[] must grant at least one right".to_string());
            }
            Ok((path.to_string(), rights))
        }
        _ => Err("paths entries must be strings or objects".to_string()),
    }
}

fn normalize_path(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if !trimmed.starts_with('/') {
        return Err(format!("path '{path}' must be absolute"));
    }
    if trimmed.split('/').any(|part| part == "..") {
        return Err(format!("path '{path}' must not contain '..'"));
    }
    let normalized = trimmed.trim_end_matches('/');
    if normalized.is_empty() {
        return Ok("/".to_string());
    }
    Ok(normalized.replace("//", "/"))
}

fn compile_model(
    value: Option<&Value>,
    parent_model: Option<ModelPolicy>,
    principal: &Principal<'_>,
    catalog: &ModelCatalog,
    parent_is_app_manager: bool,
) -> Result<ModelPolicy, String> {
    let base = parent_model.unwrap_or(ModelPolicy {
        mode: ModelMode::Auto,
        profile: Some("local".to_string()),
        max_tokens: 8192,
    });
    let Some(value) = value else {
        return Ok(base);
    };
    let object = value
        .as_object()
        .ok_or_else(|| "model must be an object".to_string())?;
    reject_unknown(object, &["mode", "profile", "max_tokens"], "model")?;
    let mut model = base.clone();
    if let Some(mode) = object.get("mode").and_then(Value::as_str) {
        model.mode = ModelMode::parse(mode).map_err(|err| err.to_string())?;
    }
    if let Some(profile) = object.get("profile").and_then(Value::as_str) {
        if !matches!(model.mode, ModelMode::None) && profile.trim().is_empty() {
            return Err("model.profile must not be empty".to_string());
        }
        match principal {
            Principal::Agent { .. } if !parent_is_app_manager => {
                if let Some(parent_profile) = base.profile.as_deref() {
                    if profile != parent_profile {
                        return Err(format!(
                            "model profile '{profile}' is not available to you (use '{parent_profile}')"
                        ));
                    }
                }
            }
            Principal::Agent { .. } | Principal::Root => {
                // `local` must keep working even when the gateway config is
                // unavailable (first boot, tests); everything else must be a
                // real installed profile.
                if profile != "local" && !catalog.contains_key(profile) {
                    let available: Vec<&str> = catalog.keys().map(String::as_str).collect();
                    return Err(format!(
                        "unknown model profile '{profile}'; available: {}",
                        if available.is_empty() {
                            "local".to_string()
                        } else {
                            available.join(", ")
                        }
                    ));
                }
            }
        }
        model.profile = Some(profile.to_string());
    }
    if let Some(max_tokens) = object.get("max_tokens").and_then(Value::as_u64) {
        if max_tokens == 0 {
            return Err("model.max_tokens must be > 0".to_string());
        }
        let parent_max = base.max_tokens as u64;
        model.max_tokens = max_tokens.min(parent_max) as u32;
    }
    model.validate().map_err(|err| err.to_string())?;
    Ok(model)
}

fn model_capability(model: &ModelPolicy) -> Option<Capability> {
    if model.mode == ModelMode::None {
        return None;
    }
    model.profile.as_ref().map(|profile| Capability::Model {
        profile: profile.clone(),
        max_tokens: model.max_tokens,
    })
}

fn compile_limits(
    value: Option<&Value>,
    parent_limits: Option<ResourceLimits>,
) -> Result<ResourceLimits, String> {
    let base = parent_limits.unwrap_or_default();
    let Some(value) = value else {
        return Ok(base);
    };
    let object = value
        .as_object()
        .ok_or_else(|| "limits must be an object".to_string())?;
    reject_unknown(
        object,
        &[
            "cpu_ms",
            "mem_mb",
            "pids",
            "tokens_in",
            "tokens_out",
            "wall_ms",
            "tool_calls",
        ],
        "limits",
    )?;
    let mut limits = base;
    if let Some(value) = object.get("cpu_ms").and_then(Value::as_u64) {
        limits.cpu_ms = value.min(base.cpu_ms);
    }
    if let Some(value) = object.get("mem_mb").and_then(Value::as_u64) {
        limits.mem_mb = value.min(base.mem_mb);
    }
    if let Some(value) = object.get("pids").and_then(Value::as_u64) {
        limits.pids = value.min(base.pids as u64) as u32;
    }
    if let Some(value) = object.get("tokens_in").and_then(Value::as_u64) {
        limits.tokens_in = value.min(base.tokens_in);
    }
    if let Some(value) = object.get("tokens_out").and_then(Value::as_u64) {
        limits.tokens_out = value.min(base.tokens_out);
    }
    if let Some(value) = object.get("wall_ms").and_then(Value::as_u64) {
        limits.wall_ms = value.min(base.wall_ms);
    }
    if let Some(value) = object.get("tool_calls").and_then(Value::as_u64) {
        limits.tool_calls = value.min(base.tool_calls);
    }
    limits.validate().map_err(|err| err.to_string())?;
    Ok(limits)
}

// ---- AIOS Core manifest v2 declarations ----------------------------------
//
// Tools/paths/network are capability-bearing fields: they compile to
// Capability::Tool/Path/Net and are attenuated against the parent token.
// Runtimes/services/dependencies are declarative resources; an ordinary agent
// may only repeat entries already present in its parent manifest. Schedules
// are app-level and may be authored only by the operator or the app-manager
// (ManageApps); every agent.define still requires operator approval.

fn parse_optional_array<T>(
    value: Option<&Value>,
    field: &str,
    parse: fn(&Value) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items.iter().map(parse).collect(),
        Some(_) => Err(format!("{field} must be an array")),
    }
}

pub(crate) fn parse_network_grant(value: &Value) -> Result<Capability, String> {
    let (host, port, proto) = match value {
        Value::String(text) if text == "*" || text == "*:*" => ("*".to_string(), 0, NetProto::Tcp),
        Value::String(text) => {
            let (host, port) = text
                .rsplit_once(':')
                .ok_or_else(|| "network entry must be host:port or *".to_string())?;
            let port: u16 = port
                .parse()
                .map_err(|_| format!("invalid network port in '{text}'"))?;
            (host.to_string(), port, NetProto::Tcp)
        }
        Value::Object(object) => {
            reject_unknown(object, &["host", "port", "proto"], "network[]")?;
            let host = object
                .get("host")
                .and_then(Value::as_str)
                .ok_or_else(|| "network[] requires a string host".to_string())?
                .to_string();
            let raw_port = object
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|port| u16::try_from(port).ok())
                .ok_or_else(|| "network[] requires a port in 0..=65535".to_string())?;
            if raw_port == 0 && host != "*" {
                return Err("network[] port may be 0 only with host '*'".to_string());
            }
            let port = raw_port;
            let proto = match object.get("proto") {
                None => NetProto::Tcp,
                Some(Value::String(text)) => {
                    NetProto::parse(text).map_err(|err| err.to_string())?
                }
                Some(_) => return Err("network[].proto must be tcp or udp".to_string()),
            };
            (host, port, proto)
        }
        _ => return Err("network entries must be host:port strings or objects".to_string()),
    };
    let capability = Capability::Net { host, port, proto };
    capability.validate().map_err(|err| err.to_string())?;
    Ok(capability)
}

fn compile_network(
    value: Option<&Value>,
    principal: &Principal<'_>,
    parent_caps: Option<&CapabilitySet>,
    manage_apps: bool,
) -> Result<Vec<Capability>, String> {
    let requested = parse_optional_array(value, "network", parse_network_grant)?;
    let allow = matches!(principal, Principal::Root) || manage_apps;
    let mut caps: Vec<Capability> = Vec::new();
    for capability in requested {
        if caps.contains(&capability) {
            continue;
        }
        if !allow {
            let covered = parent_caps
                .map(|caps| caps.as_slice().contains(&capability))
                .unwrap_or(false);
            if !covered {
                return Err(format!(
                    "network capability {capability:?} is not covered by your parent"
                ));
            }
        }
        caps.push(capability);
    }
    Ok(caps)
}

fn parse_runtime_item(value: &Value) -> Result<RuntimeRequirement, String> {
    let runtime = match value {
        Value::String(name) => RuntimeRequirement {
            name: name.clone(),
            version: None,
        },
        Value::Object(_) => RuntimeRequirement::from_json(value).map_err(|err| err.to_string())?,
        _ => return Err("runtimes entries must be strings or objects".to_string()),
    };
    runtime.validate().map_err(|err| err.to_string())?;
    Ok(runtime)
}

fn runtime_covered(child: &RuntimeRequirement, parent: &RuntimeRequirement) -> bool {
    if child.name != parent.name {
        return false;
    }
    match parent.version.as_deref() {
        None | Some("*") => true,
        Some(version) => child
            .version
            .as_deref()
            .map(|child_version| child_version == version)
            .unwrap_or(true),
    }
}

fn compile_runtimes(
    value: Option<&Value>,
    principal: &Principal<'_>,
    parent: Option<&AgentManifest>,
    manage_apps: bool,
) -> Result<Vec<RuntimeRequirement>, String> {
    let requested = parse_optional_array(value, "runtimes", parse_runtime_item)?;
    if matches!(principal, Principal::Root) || manage_apps {
        return Ok(requested);
    }
    let Some(parent) = parent else {
        return Err("runtime requirements require a parent manifest".to_string());
    };
    for runtime in &requested {
        if !parent
            .spec
            .runtimes
            .iter()
            .any(|candidate| runtime_covered(runtime, candidate))
        {
            return Err(format!(
                "runtime '{}' is not covered by your parent",
                runtime.name
            ));
        }
    }
    Ok(requested)
}

fn parse_service_item(value: &Value) -> Result<ServiceSpec, String> {
    ServiceSpec::from_json(value).map_err(|err| err.to_string())
}

fn compile_services(
    value: Option<&Value>,
    principal: &Principal<'_>,
    parent: Option<&AgentManifest>,
    manage_apps: bool,
) -> Result<Vec<ServiceSpec>, String> {
    let requested = parse_optional_array(value, "services", parse_service_item)?;
    if matches!(principal, Principal::Root) || manage_apps {
        return Ok(requested);
    }
    let Some(parent) = parent else {
        return Err("service declarations require a parent manifest".to_string());
    };
    for service in &requested {
        if !parent.spec.services.contains(service) {
            return Err(format!(
                "service '{}' is not covered by your parent",
                service.name
            ));
        }
    }
    Ok(requested)
}

fn parse_dependency_item(value: &Value) -> Result<PackageDependency, String> {
    PackageDependency::from_json(value).map_err(|err| err.to_string())
}

fn dependency_covered(child: &PackageDependency, parent: &PackageDependency) -> bool {
    if child.kind != parent.kind || child.name != parent.name {
        return false;
    }
    match parent.version.as_deref() {
        None | Some("*") => true,
        Some(version) => child
            .version
            .as_deref()
            .map(|child_version| child_version == version)
            .unwrap_or(true),
    }
}

fn compile_dependencies(
    value: Option<&Value>,
    principal: &Principal<'_>,
    parent: Option<&AgentManifest>,
    manage_apps: bool,
) -> Result<Vec<PackageDependency>, String> {
    let requested = parse_optional_array(value, "dependencies", parse_dependency_item)?;
    if matches!(principal, Principal::Root) || manage_apps {
        return Ok(requested);
    }
    let Some(parent) = parent else {
        return Err("package dependencies require a parent manifest".to_string());
    };
    for dependency in &requested {
        if !parent
            .spec
            .dependencies
            .iter()
            .any(|candidate| dependency_covered(dependency, candidate))
        {
            return Err(format!(
                "{} dependency '{}' is not covered by your parent",
                dependency.kind.as_str(),
                dependency.name
            ));
        }
    }
    Ok(requested)
}

fn parse_schedule_item(value: &Value) -> Result<ScheduleSpec, String> {
    ScheduleSpec::from_json(value).map_err(|err| err.to_string())
}

fn compile_schedule(
    value: Option<&Value>,
    principal: &Principal<'_>,
    manage_apps: bool,
) -> Result<Vec<ScheduleSpec>, String> {
    let requested = parse_optional_array(value, "schedule", parse_schedule_item)?;
    if !requested.is_empty() && !matches!(principal, Principal::Root) && !manage_apps {
        return Err("only the operator or the app-manager may define schedules".to_string());
    }
    Ok(requested)
}

fn reject_unknown(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    context: &str,
) -> Result<(), String> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("unknown {context} field '{key}'"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnessos_agent_core::{assistant_manifest, worker_coder_manifest};
    use serde_json::json;

    fn parent() -> AgentManifest {
        let worker = worker_coder_manifest().unwrap();
        assistant_manifest(&worker).unwrap()
    }

    fn catalog() -> ModelCatalog {
        let mut catalog = ModelCatalog::new();
        catalog.insert("local".to_string(), false);
        catalog.insert("deepseek".to_string(), true);
        catalog.insert("qwen3".to_string(), false);
        catalog
    }

    #[test]
    fn local_settings_switches_to_cloud_model_and_updates_egress() {
        let source = worker_coder_manifest().unwrap();
        let updated = apply_local_settings(
            &source,
            &json!({
                "model": {"profile": "deepseek", "max_tokens": 4096}
            }),
            &catalog(),
        )
        .expect("apply settings");
        assert_eq!(updated.spec.model.profile.as_deref(), Some("deepseek"));
        assert_eq!(updated.spec.security.egress, "allowlist");
        assert_eq!(updated.spec.security.secret_scope, "llm");
        let local = apply_local_settings(
            &source,
            &json!({
                "model": {"profile": "local", "max_tokens": 4096}
            }),
            &catalog(),
        )
        .expect("apply local settings");
        // A local-only source stays local-only; a manifest that already
        // allows egress keeps it when the default profile is switched back
        // to local (so cloud profiles remain selectable per session).
        assert_eq!(local.spec.security.egress, "none");
        assert_eq!(local.spec.security.secret_scope, "none");
        let back_to_local = apply_local_settings(
            &updated,
            &json!({
                "model": {"profile": "local", "max_tokens": 4096}
            }),
            &catalog(),
        )
        .expect("apply local settings on cloud-enabled manifest");
        assert_eq!(back_to_local.spec.model.profile.as_deref(), Some("local"));
        assert_eq!(back_to_local.spec.security.egress, "allowlist");
        assert_eq!(back_to_local.spec.security.secret_scope, "llm");
    }

    #[test]
    fn local_settings_update_tools_paths_limits_and_preserves_ui() {
        let source = worker_coder_manifest().unwrap();
        let updated = apply_local_settings(
            &source,
            &json!({
                "goal": "Updated local worker goal",
                "exposure": "none",
                "lifecycle": "persistent",
                "thinking": true,
                "model": {"profile": "local", "max_tokens": 4096},
                "tools": ["fs.read", "http.fetch"],
                "pinned": ["fs.read"],
                "paths": [{"path": "/work", "read": true, "write": true, "execute": false}],
                "limits": {"cpu_ms": 1000, "mem_mb": 128},
                "access": "full",
                "window": {"chat": true, "sidebar": false}
            }),
            &catalog(),
        )
        .expect("apply settings");
        assert_eq!(updated.spec.goal, "Updated local worker goal");
        assert_eq!(updated.spec.lifecycle, Lifecycle::Persistent);
        assert_eq!(updated.spec.thinking, Some(true));
        assert_eq!(updated.spec.access.as_deref(), Some("full"));
        assert_eq!(
            updated.spec.window.as_ref().and_then(|window| window.chat),
            Some(true)
        );
        assert_eq!(updated.spec.model.max_tokens, 4096);
        let tools: Vec<&str> = updated
            .spec
            .capabilities
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Tool { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(tools, vec!["fs.read", "http.fetch"]);
        assert!(updated
            .spec
            .capabilities
            .as_slice()
            .iter()
            .any(|cap| { matches!(cap, Capability::Path { path, .. } if path == "/work") }));
        assert_eq!(updated.spec.resources.cpu_ms, 1000);
        assert_eq!(updated.spec.resources.mem_mb, 128);
        // Operator-edited local T3 settings may grant otherwise operator-only
        // tools; the manifest tool list is authoritative.
        let updated = apply_local_settings(
            &source,
            &json!({"tools": ["pkg.install", "agent.define", "mcp.*"]}),
            &catalog(),
        )
        .expect("operator tools in local settings");
        let tools: Vec<&str> = updated
            .spec
            .capabilities
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Tool { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert!(tools.contains(&"pkg.install"), "{tools:?}");
        assert!(tools.contains(&"agent.define"), "{tools:?}");
        assert!(tools.contains(&"mcp.*"), "{tools:?}");
    }

    #[test]
    fn agent_draft_cannot_self_grant_mcp_without_parent_grant() {
        let err = compile_as_agent(json!({
            "name": "mcp-thief",
            "goal": "Ask for MCP tools the parent does not have",
            "tools": ["mcp.mcp-demo.echo"],
            "paths": ["/work"]
        }))
        .unwrap_err();
        assert!(err.contains("not granted to you"), "{err}");
        let err = compile_as_manager(json!({
            "name": "mcp-manager-thief",
            "goal": "App manager must not self-grant MCP wildcard",
            "tools": ["mcp.*"],
            "paths": ["/work"]
        }))
        .unwrap_err();
        assert!(err.contains("not granted to you"), "{err}");
    }

    #[test]
    fn mcp_grants_attenuate_from_parent_patterns() {
        let worker = worker_coder_manifest().unwrap();
        let mut parent = parent();
        parent.spec.capabilities = {
            let mut caps = parent.spec.capabilities.as_slice().to_vec();
            caps.push(harnessos_agent_core::cap::Capability::Tool {
                name: "mcp.mcp-demo.*".to_string(),
            });
            harnessos_agent_core::CapabilitySet::new(caps)
        };
        let principal = Principal::Agent {
            id: &AgentId::parse("a-assistant").unwrap(),
            caps: &parent.spec.capabilities,
        };
        let compiled = compile(
            &json!({
                "name": "mcp-child",
                "goal": "Use one MCP tool granted to the parent",
                "tools": ["mcp.mcp-demo"],
                "paths": ["/work"]
            }),
            &principal,
            Some(&parent),
            &catalog(),
        )
        .unwrap();
        let tools: Vec<&str> = compiled
            .manifest
            .spec
            .capabilities
            .as_slice()
            .iter()
            .filter_map(|cap| match cap {
                Capability::Tool { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert!(tools.contains(&"mcp.mcp-demo.*"), "{tools:?}");
        let err = compile(
            &json!({
                "name": "mcp-broad",
                "goal": "Try to widen the parent's MCP grant",
                "tools": ["mcp.*"],
                "paths": ["/work"]
            }),
            &principal,
            Some(&parent),
            &catalog(),
        )
        .unwrap_err();
        assert!(err.contains("not granted to you"), "{err}");
        let _ = worker;
    }

    fn compile_as_manager(draft: Value) -> Result<CompiledDraft, String> {
        let worker = worker_coder_manifest().unwrap();
        let parent = harnessos_agent_core::app_manager_manifest(&worker).unwrap();
        compile(
            &draft,
            &Principal::Agent {
                id: &AgentId::parse("a-app-manager").unwrap(),
                caps: &parent.spec.capabilities,
            },
            Some(&parent),
            &catalog(),
        )
    }

    fn compile_as_agent(draft: Value) -> Result<CompiledDraft, String> {
        let parent = parent();
        compile(
            &draft,
            &Principal::Agent {
                id: &AgentId::parse("a-assistant").unwrap(),
                caps: &parent.spec.capabilities,
            },
            Some(&parent),
            &catalog(),
        )
    }

    fn compile_as_worker(draft: Value) -> Result<CompiledDraft, String> {
        let parent = worker_coder_manifest().unwrap();
        compile(
            &draft,
            &Principal::Agent {
                id: &AgentId::parse("a-worker-coder").unwrap(),
                caps: &parent.spec.capabilities,
            },
            Some(&parent),
            &catalog(),
        )
    }

    #[test]
    fn agent_draft_is_attenuated_and_installed_as_t3_none() {
        let compiled = compile_as_agent(json!({
            "name": "xlsx-worker",
            "goal": "Convert XLSX files in /work/in to CSV per sheet in /work/out",
            "tools": ["fs.read", "fs.write", "glob", "bash"],
            "paths": ["/work/in"],
            "spawn": true
        }))
        .unwrap();
        let spec = &compiled.manifest.spec;
        assert_eq!(spec.exposure, Exposure::None);
        assert_eq!(spec.lifecycle, Lifecycle::Ephemeral);
        assert_eq!(spec.trust, TrustTier::T3);
        assert_eq!(compiled.manifest.metadata.origin, Origin::Local);
        assert_eq!(compiled.manifest.metadata.name, "xlsx-worker");
        assert!(compiled.spawn_grant);
        assert!(spec.capabilities.is_subset_of(&parent().spec.capabilities));
        assert_eq!(spec.orchestration.max_children, 0);
    }

    #[test]
    fn draft_cannot_exceed_parent_tools_or_paths() {
        let err = compile_as_worker(json!({
            "name": "net-worker",
            "goal": "Fetch pages from the network and save them",
            "tools": ["http.fetch"],
            "paths": ["/work"]
        }))
        .unwrap_err();
        assert!(err.contains("not granted to you"), "{err}");

        let err = compile_as_worker(json!({
            "name": "etc-worker",
            "goal": "Read system configuration from /etc",
            "tools": ["fs.read"],
            "paths": ["/etc"]
        }))
        .unwrap_err();
        assert!(err.contains("never grantable"), "{err}");

        let err = compile_as_worker(json!({
            "name": "work-worker",
            "goal": "Read files outside the work directory",
            "tools": ["fs.read"],
            "paths": ["/root"]
        }))
        .unwrap_err();
        assert!(err.contains("not covered"), "{err}");
    }

    #[test]
    fn draft_rejects_escalation_and_reserved_fields() {
        let err = compile_as_agent(json!({
            "name": "spawner",
            "goal": "Spawn arbitrary agents from a draft",
            "tools": ["agent.spawn"],
            "paths": ["/work"]
        }))
        .unwrap_err();
        assert!(err.contains("cannot be granted"), "{err}");

        let err = compile_as_agent(json!({
            "name": "user-agent",
            "goal": "Become the default user facing agent",
            "tools": ["fs.read"],
            "paths": ["/work"],
            "exposure": "user"
        }))
        .unwrap_err();
        assert!(err.contains("cannot request exposure"), "{err}");

        let err = compile_as_agent(json!({
            "name": "assistant",
            "goal": "Replace the built-in assistant with my own",
            "tools": ["fs.read"],
            "paths": ["/work"]
        }))
        .unwrap_err();
        assert!(err.contains("reserved"), "{err}");
    }

    #[test]
    fn root_draft_may_pick_exposure_but_not_denied_paths() {
        let compiled = compile(
            &json!({
                "name": "cli-agent",
                "goal": "An operator-defined agent from the console",
                "tools": ["fs.read"],
                "paths": ["/work"],
                "exposure": "user",
                "lifecycle": "persistent"
            }),
            &Principal::Root,
            None,
            &catalog(),
        )
        .unwrap();
        assert_eq!(compiled.manifest.spec.exposure, Exposure::User);
        assert_eq!(compiled.manifest.spec.lifecycle, Lifecycle::Persistent);
        assert!(!compiled.spawn_grant);

        let err = compile(
            &json!({
                "name": "etc-agent",
                "goal": "Read system configuration from /etc",
                "paths": ["/etc"]
            }),
            &Principal::Root,
            None,
            &catalog(),
        )
        .unwrap_err();
        assert!(err.contains("never grantable"), "{err}");
    }

    #[test]
    fn root_cloud_profile_derives_egress_and_unknown_profile_is_rejected() {
        let compiled = compile(
            &json!({
                "name": "cloud-worker",
                "goal": "Summarise text with the configured cloud profile",
                "paths": ["/work"],
                "model": {"profile": "deepseek"}
            }),
            &Principal::Root,
            None,
            &catalog(),
        )
        .unwrap();
        let spec = &compiled.manifest.spec;
        assert_eq!(spec.model.profile.as_deref(), Some("deepseek"));
        assert_eq!(spec.security.egress, "allowlist");
        assert_eq!(spec.security.secret_scope, "llm");

        let local = compile(
            &json!({
                "name": "local-worker",
                "goal": "Work only with the local model profile",
                "paths": ["/work"],
                "model": {"profile": "local"}
            }),
            &Principal::Root,
            None,
            &catalog(),
        )
        .unwrap();
        assert_eq!(local.manifest.spec.security.egress, "none");
        assert_eq!(local.manifest.spec.security.secret_scope, "none");

        let err = compile(
            &json!({
                "name": "ghost-worker",
                "goal": "Reference a profile that is not installed",
                "paths": ["/work"],
                "model": {"profile": "ghost"}
            }),
            &Principal::Root,
            None,
            &catalog(),
        )
        .unwrap_err();
        assert!(err.contains("unknown model profile"), "{err}");
    }

    #[test]
    fn agent_cannot_elevate_its_model_profile_or_egress() {
        let err = compile_as_worker(json!({
            "name": "cloud-child",
            "goal": "Use a cloud model that the parent did not grant",
            "paths": ["/work"],
            "model": {"profile": "deepseek"}
        }))
        .unwrap_err();
        assert!(err.contains("not available to you"), "{err}");
    }

    #[test]
    fn draft_ui_is_validated_against_capabilities() {
        let ui = json!({
            "protocol": "a2ui/1.0",
            "catalog": "harnessos/basic/v1",
            "messages": [
                {"version":"1.0","createSurface":{"surfaceId":"main","catalogId":"harnessos/basic/v1"}},
                {"version":"1.0","updateComponents":{"surfaceId":"main","components":[
                    {"id":"root","component":"Button","child":"label",
                     "action":{"event":{"name":"read","context":{"path":"/work/in"}}}},
                    {"id":"label","component":"Text","text":"Read"}
                ]}}
            ],
            "actions": {"read": {"tool": "fs.read", "requires_approval": false}}
        });
        let compiled = compile_as_manager(json!({
            "name": "reader",
            "goal": "Read files in /work and show them to the operator",
            "tools": ["fs.read"],
            "paths": ["/work"],
            "ui": ui
        }))
        .unwrap();
        assert!(compiled.manifest.spec.ui.is_some());

        let denied = compile_as_agent(json!({
            "name": "assistant-app",
            "goal": "Assistant must not create app interfaces",
            "tools": ["fs.read"],
            "paths": ["/work"],
            "ui": ui
        }))
        .unwrap_err();
        assert!(denied.contains("app-manager"), "{denied}");

        let broad = compile_as_manager(json!({
            "name": "net-app",
            "goal": "An app that can fetch allowlisted URLs",
            "tools": ["http.fetch"],
            "paths": ["/work"],
            "lifecycle": "persistent",
            "window": {"chat": true, "sidebar": true},
            "access": "full"
        }))
        .unwrap();
        assert_eq!(broad.manifest.spec.access.as_deref(), Some("full"));
        assert_eq!(
            broad
                .manifest
                .spec
                .window
                .as_ref()
                .and_then(|window| window.chat),
            Some(true)
        );
        assert!(broad.manifest.spec.capabilities.as_slice().iter().any(|cap| {
            matches!(cap, harnessos_agent_core::cap::Capability::Tool { name } if name == "http.fetch")
        }));
        assert!(!broad
            .manifest
            .spec
            .capabilities
            .as_slice()
            .iter()
            .any(|cap| { matches!(cap, harnessos_agent_core::cap::Capability::ManageApps) }));
        assert_eq!(broad.manifest.spec.lifecycle, Lifecycle::Persistent);

        for tool in ["pkg.install", "app.verify", "app.pack", "agent.define"] {
            let err = compile_as_manager(json!({
                "name": "forbidden-tool-app",
                "goal": "An app that asks for a management tool",
                "tools": [tool],
                "paths": ["/work"]
            }))
            .unwrap_err();
            assert!(
                err.contains("reserved") || err.contains("cannot be granted"),
                "{tool}: {err}"
            );
        }

        let bad = json!({
            "protocol": "a2ui/1.0",
            "catalog": "harnessos/basic/v1",
            "messages": [
                {"version":"1.0","createSurface":{"surfaceId":"main","catalogId":"harnessos/basic/v1"}},
                {"version":"1.0","updateComponents":{"surfaceId":"main","components":[
                    {"id":"root","component":"Button","child":"label",
                     "action":{"event":{"name":"run","context":{}}}},
                    {"id":"label","component":"Text","text":"Run"}
                ]}}
            ],
            "actions": {"run": {"tool": "bash"}}
        });
        let err = compile_as_manager(json!({
            "name": "reader2",
            "goal": "Read files in /work and show them to the operator",
            "tools": ["fs.read"],
            "paths": ["/work"],
            "ui": bad
        }))
        .unwrap_err();
        assert!(err.contains("outside the manifest"), "{err}");
    }

    #[test]
    fn rv2_declarations_compile_and_roundtrip() {
        let service = json!({
            "name": "web",
            "command": ["/work/app/server", "--port", "8000"],
            "cwd": "/work/app",
            "ports": [8000],
            "expose": [8000],
            "data": "/work/data",
            "env": {"APP_ENV": "production"},
            "health": {"url": "http://127.0.0.1:8000/health", "interval_s": 10},
            "restart": {"kind": "once"}
        });
        let compiled = compile(
            &json!({
                "name": "rv2-app",
                "goal": "Run a web service with a database and a schedule",
                "paths": ["/work"],
                "network": [{"host": "crates.io", "port": 443, "proto": "tcp"}],
                "runtimes": [{"name": "rust", "version": "1.92.0"}, "python"],
                "services": [service],
                "schedule": [{"every_s": 60, "prompt": "Check the service health and update the UI"}],
                "dependencies": [
                    {"kind": "tool", "name": "sqlite"},
                    {"kind": "runtime", "name": "rust", "version": "1.92.0"}
                ],
                "lifecycle": "persistent"
            }),
            &Principal::Root,
            None,
            &catalog(),
        )
        .unwrap();
        let spec = &compiled.manifest.spec;
        assert_eq!(spec.runtimes.len(), 2);
        assert_eq!(spec.services.len(), 1);
        assert_eq!(spec.schedule.len(), 1);
        assert_eq!(spec.dependencies.len(), 2);
        assert!(spec.capabilities.as_slice().iter().any(|cap| {
            matches!(cap, Capability::Net { host, port: 443, proto: NetProto::Tcp } if host == "crates.io")
        }));
        let value = compiled.manifest.to_json();
        assert_eq!(value["spec"]["tools"][0], json!("fs.read"));
        assert_eq!(value["spec"]["network"][0]["host"], json!("crates.io"));
        assert_eq!(value["spec"]["services"][0]["name"], json!("web"));
        assert_eq!(value["spec"]["runtimes"][0]["name"], json!("rust"));
        assert_eq!(value["spec"]["dependencies"][0]["kind"], json!("tool"));
        let parsed = harnessos_agent_core::AgentManifest::from_json_unverified(&value).unwrap();
        assert_eq!(parsed.spec.services, spec.services);
        assert_eq!(parsed.spec.schedule, spec.schedule);
    }

    #[test]
    fn rv2_declarations_are_attenuated_for_agents() {
        let service = json!({
            "name": "web",
            "command": ["/work/app/server"],
            "ports": [8000],
            "expose": [8000]
        });
        let parent = compile(
            &json!({
                "name": "parent-app",
                "goal": "Own a runtime, service, dependency and network grant",
                "paths": ["/work"],
                "network": [{"host": "crates.io", "port": 443}],
                "runtimes": [{"name": "rust", "version": "1.92.0"}],
                "services": [service],
                "schedule": [{"every_s": 60, "prompt": "Refresh the application state on schedule"}],
                "dependencies": [{"kind": "tool", "name": "sqlite"}]
            }),
            &Principal::Root,
            None,
            &catalog(),
        )
        .unwrap()
        .manifest;
        let caps = &parent.spec.capabilities;
        let principal = Principal::Agent {
            id: &AgentId::parse("a-parent-app").unwrap(),
            caps,
        };
        let child = compile(
            &json!({
                "name": "child-app",
                "goal": "Reuse only the parent's declared resources",
                "paths": ["/work"],
                "network": ["crates.io:443"],
                "runtimes": ["rust"],
                "services": [service],
                "dependencies": [{"kind": "tool", "name": "sqlite"}]
            }),
            &principal,
            Some(&parent),
            &catalog(),
        )
        .unwrap();
        assert_eq!(child.manifest.spec.services.len(), 1);
        assert_eq!(child.manifest.spec.runtimes.len(), 1);
        assert_eq!(child.manifest.spec.dependencies.len(), 1);
        assert!(child.manifest.spec.schedule.is_empty());

        for (field, draft) in [
            (
                "network",
                json!({
                    "name": "bad-network",
                    "goal": "Try to widen network access beyond the parent",
                    "paths": ["/work"],
                    "network": [{"host": "example.com", "port": 443}]
                }),
            ),
            (
                "runtime",
                json!({
                    "name": "bad-runtime",
                    "goal": "Try to add a runtime the parent does not declare",
                    "paths": ["/work"],
                    "runtimes": ["node"]
                }),
            ),
            (
                "service",
                json!({
                    "name": "bad-service",
                    "goal": "Try to add a service the parent does not declare",
                    "paths": ["/work"],
                    "services": [{"name": "db", "command": ["/work/db"], "ports": [5432], "expose": [5432]}]
                }),
            ),
            (
                "dependency",
                json!({
                    "name": "bad-dependency",
                    "goal": "Try to add a package dependency the parent does not declare",
                    "paths": ["/work"],
                    "dependencies": [{"kind": "tool", "name": "curl"}]
                }),
            ),
            (
                "schedule",
                json!({
                    "name": "bad-schedule",
                    "goal": "Try to add a schedule as an ordinary agent",
                    "paths": ["/work"],
                    "schedule": [{"every_s": 60, "prompt": "Run without the operator"}]
                }),
            ),
        ] {
            let err = compile(&draft, &principal, Some(&parent), &catalog()).unwrap_err();
            assert!(
                err.contains(field) || err.contains("parent") || err.contains("operator"),
                "{field}: {err}"
            );
        }
    }

    #[test]
    fn limits_are_clamped_to_parent() {
        let compiled = compile_as_worker(json!({
            "name": "small-worker",
            "goal": "Do a small bounded job inside the work directory",
            "limits": {"mem_mb": 4096, "tool_calls": 1, "tokens_in": 1}
        }))
        .unwrap();
        let limits = compiled.manifest.spec.resources;
        assert_eq!(limits.mem_mb, 512);
        assert_eq!(limits.tool_calls, 1);
        assert_eq!(limits.tokens_in, 1);
    }
}
