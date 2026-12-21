//! A2UI 1.0 and MCP Apps host contracts.
//!
//! This crate deliberately implements the protocol subset HarnessOS renders
//! instead of depending on an upstream SDK. It is shared by the manifest
//! parser, `harnessd` (install/validate/action) and `harnessui` (catalog).
//!
//! Invariants:
//! - UI is data, never executable code (MCP Apps is sandboxed separately).
//! - Unknown components/functions/versions fail closed.
//! - Size and graph limits are enforced before anything is signed.
//! - Actions may only reference tools that the manifest already owns.

use serde_json::{json, Map, Value};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::OnceLock;

pub const A2UI_VERSION: &str = "1.0";
pub const A2UI_PROTOCOL: &str = "a2ui/1.0";
pub const MCP_APP_PROTOCOL: &str = "mcp-app/1";
pub const CATALOG_ID: &str = "harnessos/basic/v1";

pub const MAX_UI_BYTES: usize = 64 * 1024;
pub const MAX_MESSAGES: usize = 64;
pub const MAX_COMPONENTS: usize = 200;
pub const MAX_DEPTH: usize = 16;
pub const MAX_STRING: usize = 8 * 1024;
pub const MAX_DATA_BYTES: usize = 64 * 1024;
pub const MAX_ACTIONS: usize = 32;
pub const MAX_MCP_HTML: usize = 512 * 1024;
pub const MAX_MCP_TOTAL: usize = 1024 * 1024;

const UNIVERSAL_KEYS: &[&str] = &[
    "id",
    "component",
    "child",
    "children",
    "action",
    "@catalogId",
    "@accessibility",
    "@metadata",
    "@checks",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiError(pub String);

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UiError {}

fn err(message: impl Into<String>) -> UiError {
    UiError(message.into())
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiSpec {
    A2ui(A2uiSpec),
    McpApp(McpAppSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct A2uiSpec {
    pub catalog: String,
    pub messages: Vec<Value>,
    /// Optional second A2UI surface rendered in the window's custom sidebar.
    pub sidebar_messages: Vec<Value>,
    /// Optional A2UI surface rendered in the OS right dock widget rail.
    pub widget_messages: Vec<Value>,
    pub actions: BTreeMap<String, UiAction>,
    /// Declarative HTTPS data sources. An action may reference a source
    /// instead of a tool; the host fetches it and maps JSON into the data model.
    pub sources: BTreeMap<String, UiSource>,
    pub auto: Option<AutoAction>,
    /// Optional visual-builder source of truth. Runtime still uses `messages`;
    /// this lets the builder reopen and edit the same surface later.
    pub blueprint: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSource {
    pub method: String,
    pub url: String,
    /// Explicit host allowlist. A source URL must resolve to one of these.
    pub allow: Vec<String>,
    /// target data-model field -> dot path in the response JSON.
    pub map: BTreeMap<String, String>,
    pub limit: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AutoAction {
    pub action: String,
    pub every_s: u64,
    pub context: Value,
    pub success: BTreeMap<String, Value>,
    pub failure: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiAction {
    /// Exactly one of `tool` or `source` is set.
    pub tool: String,
    pub source: Option<String>,
    pub requires_approval: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpAppSpec {
    pub entry: String,
    /// Relative path -> UTF-8 content. Content is bound by the manifest
    /// digest; the installer writes it under `/var/lib/harness/ui/<digest>/`.
    pub assets: BTreeMap<String, String>,
    pub csp: Value,
    pub permissions: Vec<String>,
}

fn validate_blueprint_blocks(
    blocks: &[Value],
    seen_ids: &mut std::collections::BTreeSet<String>,
) -> Result<(), UiError> {
    for block in blocks {
        let block = block
            .as_object()
            .ok_or_else(|| err("ui blueprint block must be an object"))?;
        let kind = block
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| err("ui blueprint block requires type"))?;
        let known = matches!(
            kind,
            "heading"
                | "text"
                | "metric"
                | "table"
                | "list"
                | "form"
                | "button"
                | "progress"
                | "image"
                | "divider"
        );
        if !known {
            return Err(err(format!("unknown ui blueprint block '{kind}'")));
        }
        let block_id = block
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| err("ui blueprint block requires id"))?
            .trim();
        if block_id.is_empty() {
            return Err(err("ui blueprint block requires id"));
        }
        if !seen_ids.insert(block_id.to_string()) {
            return Err(err(format!("duplicate ui blueprint block id '{block_id}'")));
        }
    }
    Ok(())
}

/// Validate the optional visual-builder blueprint. Runtime semantics are still
/// defined by the generated A2UI messages; this keeps round-trip data bounded
/// and rejects malformed builder payloads at install/update time.
fn validate_blueprint(value: &Value) -> Result<(), UiError> {
    const MAX_BLOCKS: usize = 128;
    let object = value
        .as_object()
        .ok_or_else(|| err("ui blueprint must be an object"))?;
    ensure_known(
        object,
        &[
            "version",
            "window",
            "description",
            "blocks",
            "sidebar",
            "widget",
            "actions",
        ],
        "ui.blueprint",
    )?;
    match object.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => return Err(err("ui blueprint.version must be 1")),
    }
    if let Some(description) = object.get("description") {
        let description = description
            .as_str()
            .ok_or_else(|| err("ui blueprint.description must be a string"))?;
        if description.chars().count() > 4000 {
            return Err(err("ui blueprint.description is too long"));
        }
    }
    if let Some(window) = object.get("window") {
        let window = window
            .as_object()
            .ok_or_else(|| err("ui blueprint.window must be an object"))?;
        ensure_known(window, &["chat", "sidebar"], "ui.blueprint.window")?;
        for key in ["chat", "sidebar"] {
            if let Some(flag) = window.get(key) {
                if !flag.is_boolean() {
                    return Err(err(format!("ui blueprint.window.{key} must be boolean")));
                }
            }
        }
    }
    let blocks = object
        .get("blocks")
        .and_then(Value::as_array)
        .ok_or_else(|| err("ui blueprint.blocks must be an array"))?;
    if blocks.len() > MAX_BLOCKS {
        return Err(err("too many ui blueprint blocks"));
    }
    let mut seen_ids = std::collections::BTreeSet::new();
    validate_blueprint_blocks(blocks, &mut seen_ids)?;
    if let Some(sidebar) = object.get("sidebar") {
        let sidebar = sidebar
            .as_array()
            .ok_or_else(|| err("ui blueprint.sidebar must be an array"))?;
        if sidebar.len() > MAX_BLOCKS {
            return Err(err("too many ui blueprint sidebar blocks"));
        }
        validate_blueprint_blocks(sidebar, &mut seen_ids)?;
    }
    if let Some(widget) = object.get("widget") {
        let widget = widget
            .as_array()
            .ok_or_else(|| err("ui blueprint.widget must be an array"))?;
        if widget.len() > MAX_BLOCKS {
            return Err(err("too many ui blueprint widget blocks"));
        }
        validate_blueprint_blocks(widget, &mut seen_ids)?;
    }
    if let Some(actions) = object.get("actions") {
        if !actions.is_object() {
            return Err(err("ui blueprint.actions must be an object"));
        }
    }
    Ok(())
}

impl UiSpec {
    pub fn from_json(value: &Value) -> Result<Self, UiError> {
        let object = value
            .as_object()
            .ok_or_else(|| err("ui must be an object"))?;
        let protocol = object
            .get("protocol")
            .and_then(Value::as_str)
            .ok_or_else(|| err("ui requires protocol"))?;
        match protocol {
            A2UI_PROTOCOL => A2uiSpec::from_json(object).map(UiSpec::A2ui),
            MCP_APP_PROTOCOL => McpAppSpec::from_json(object).map(UiSpec::McpApp),
            other => Err(err(format!("unsupported ui protocol '{other}'"))),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            UiSpec::A2ui(spec) => spec.to_json(),
            UiSpec::McpApp(spec) => spec.to_json(),
        }
    }

    /// Validate against the manifest's tool capabilities. `tools` is the
    /// exact set of `Cap::Tool` names the manifest owns.
    pub fn validate(&self, tools: &[String]) -> Result<(), UiError> {
        match self {
            UiSpec::A2ui(spec) => spec.validate(tools),
            UiSpec::McpApp(spec) => spec.validate(),
        }
    }
}

impl A2uiSpec {
    fn from_json(object: &Map<String, Value>) -> Result<Self, UiError> {
        ensure_known(
            object,
            &[
                "protocol",
                "catalog",
                "messages",
                "sidebar_messages",
                "widget_messages",
                "actions",
                "sources",
                "auto",
                "blueprint",
            ],
            "ui",
        )?;
        let catalog = object
            .get("catalog")
            .and_then(Value::as_str)
            .ok_or_else(|| err("a2ui ui requires catalog"))?
            .to_string();
        let messages = object
            .get("messages")
            .and_then(Value::as_array)
            .ok_or_else(|| err("a2ui ui requires messages"))?
            .clone();
        let sidebar_messages = match object.get("sidebar_messages") {
            Some(Value::Array(items)) => items.clone(),
            Some(_) => return Err(err("ui.sidebar_messages must be an array")),
            None => Vec::new(),
        };
        let widget_messages = match object.get("widget_messages") {
            Some(Value::Array(items)) => items.clone(),
            Some(_) => return Err(err("ui.widget_messages must be an array")),
            None => Vec::new(),
        };
        let actions = match object.get("actions") {
            Some(Value::Object(map)) => {
                let mut actions = BTreeMap::new();
                for (name, value) in map {
                    actions.insert(name.clone(), UiAction::from_json(value)?);
                }
                actions
            }
            Some(_) => return Err(err("ui actions must be an object")),
            None => BTreeMap::new(),
        };
        let sources = match object.get("sources") {
            Some(Value::Object(map)) => {
                let mut sources = BTreeMap::new();
                for (name, value) in map {
                    sources.insert(name.clone(), UiSource::from_json(value)?);
                }
                sources
            }
            Some(_) => return Err(err("ui sources must be an object")),
            None => BTreeMap::new(),
        };
        let auto = match object.get("auto") {
            Some(value) => Some(AutoAction::from_json(value)?),
            None => None,
        };
        let blueprint = match object.get("blueprint") {
            Some(value) => {
                validate_blueprint(value)?;
                Some(value.clone())
            }
            None => None,
        };
        Ok(Self {
            catalog,
            messages,
            sidebar_messages,
            widget_messages,
            actions,
            sources,
            auto,
            blueprint,
        })
    }

    fn to_json(&self) -> Value {
        let actions: Map<String, Value> = self
            .actions
            .iter()
            .map(|(name, action)| (name.clone(), action.to_json()))
            .collect();
        let mut value = json!({
            "protocol": A2UI_PROTOCOL,
            "catalog": self.catalog,
            "messages": self.messages,
            "actions": actions
        });
        if !self.sidebar_messages.is_empty() {
            value["sidebar_messages"] = json!(self.sidebar_messages);
        }
        if !self.widget_messages.is_empty() {
            value["widget_messages"] = json!(self.widget_messages);
        }
        if !self.sources.is_empty() {
            value["sources"] = Value::Object(
                self.sources
                    .iter()
                    .map(|(name, source)| (name.clone(), source.to_json()))
                    .collect(),
            );
        }
        if let Some(auto) = &self.auto {
            value["auto"] = auto.to_json();
        }
        if let Some(blueprint) = &self.blueprint {
            value["blueprint"] = blueprint.clone();
        }
        value
    }

    fn validate(&self, tools: &[String]) -> Result<(), UiError> {
        if self.catalog != CATALOG_ID {
            return Err(err(format!(
                "unsupported catalog '{}' (expected {CATALOG_ID})",
                self.catalog
            )));
        }
        if self.messages.len() > MAX_MESSAGES {
            return Err(err(format!(
                "too many a2ui messages ({}, max {MAX_MESSAGES})",
                self.messages.len()
            )));
        }
        if self.sidebar_messages.len() > MAX_MESSAGES {
            return Err(err("too many a2ui sidebar messages"));
        }
        if self.widget_messages.len() > MAX_MESSAGES {
            return Err(err("too many a2ui widget messages"));
        }
        if !self.sidebar_messages.is_empty() {
            validate_messages(&self.sidebar_messages)?;
        }
        if !self.widget_messages.is_empty() {
            validate_messages(&self.widget_messages)?;
        }
        let encoded = serde_json::to_vec(&self.messages).map_err(|e| err(e.to_string()))?;
        if encoded.len() > MAX_UI_BYTES {
            return Err(err(format!(
                "a2ui payload is too large ({} bytes, max {MAX_UI_BYTES})",
                encoded.len()
            )));
        }
        if self.actions.len() > MAX_ACTIONS {
            return Err(err("too many ui actions"));
        }
        if let Some(auto) = &self.auto {
            auto.validate(&self.actions)?;
        }
        if self.sources.len() > MAX_ACTIONS {
            return Err(err("too many ui sources"));
        }
        if !self.sources.is_empty() && !tools.iter().any(|tool| tool == "http.fetch") {
            return Err(err(
                "ui.sources require the http.fetch capability in the manifest",
            ));
        }
        for (name, source) in &self.sources {
            validate_action_name(name)?;
            source.validate()?;
        }
        for (name, action) in &self.actions {
            validate_action_name(name)?;
            match (action.tool.is_empty(), action.source.as_deref()) {
                (false, None) => {
                    if action.tool.len() > 64 || action.tool.trim().is_empty() {
                        return Err(err(format!("invalid tool in action '{name}'")));
                    }
                    if !tools.iter().any(|tool| tool == &action.tool) {
                        return Err(err(format!(
                            "ui action '{name}' references tool '{}' outside the manifest capabilities",
                            action.tool
                        )));
                    }
                }
                (true, Some(source_name)) => {
                    if !self.sources.contains_key(source_name) {
                        return Err(err(format!(
                            "ui action '{name}' references unknown source '{source_name}'"
                        )));
                    }
                }
                _ => {
                    return Err(err(format!(
                        "ui action '{name}' must reference exactly one of tool or source"
                    )))
                }
            }
        }
        validate_messages(&self.messages)
    }
}

impl UiAction {
    fn from_json(value: &Value) -> Result<Self, UiError> {
        let object = value
            .as_object()
            .ok_or_else(|| err("ui action must be an object"))?;
        ensure_known(
            object,
            &["tool", "source", "requires_approval"],
            "ui action",
        )?;
        let tool = object
            .get("tool")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let source = object
            .get("source")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        if tool.is_empty() == source.is_none() {
            return Err(err(
                "ui action must reference exactly one of tool or source",
            ));
        }
        if let Some(source) = &source {
            validate_action_name(source)?;
        }
        let requires_approval = object
            .get("requires_approval")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Self {
            tool,
            source,
            requires_approval,
        })
    }

    fn to_json(&self) -> Value {
        let mut value = json!({"requires_approval": self.requires_approval});
        if !self.tool.is_empty() {
            value["tool"] = json!(self.tool);
        }
        if let Some(source) = &self.source {
            value["source"] = json!(source);
        }
        value
    }
}

impl UiSource {
    fn from_json(value: &Value) -> Result<Self, UiError> {
        let object = value
            .as_object()
            .ok_or_else(|| err("ui source must be an object"))?;
        ensure_known(
            object,
            &["method", "url", "allow", "map", "limit"],
            "ui source",
        )?;
        let method = object
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let url = object
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| err("ui source requires url"))?
            .to_string();
        if url.len() > 2048 {
            return Err(err("ui source url is too long"));
        }
        let allow = match object.get("allow") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(|value| value.to_ascii_lowercase())
                        .ok_or_else(|| err("ui source allow must be an array of hosts"))
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err(err("ui source allow must be an array of hosts")),
            None => Vec::new(),
        };
        let map = match object.get("map") {
            Some(Value::Object(map)) => {
                let mut out = BTreeMap::new();
                for (target, path) in map {
                    let path = path
                        .as_str()
                        .ok_or_else(|| err("ui source map values must be strings"))?;
                    if target.is_empty()
                        || target.len() > 64
                        || path.is_empty()
                        || path.len() > 200
                        || path.contains("..")
                    {
                        return Err(err("invalid ui source map entry"));
                    }
                    out.insert(target.clone(), path.to_string());
                }
                out
            }
            Some(_) => return Err(err("ui source map must be an object")),
            None => BTreeMap::new(),
        };
        let limit = object
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(64 * 1024)
            .clamp(1024, 64 * 1024);
        Ok(Self {
            method,
            url,
            allow,
            map,
            limit,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "method": self.method,
            "url": self.url,
            "allow": self.allow,
            "map": self.map,
            "limit": self.limit
        })
    }

    fn validate(&self) -> Result<(), UiError> {
        if self.method != "GET" {
            return Err(err("ui source method must be GET in v1"));
        }
        let lower = self.url.to_ascii_lowercase();
        if !lower.starts_with("https://") && !self.url.contains('{') {
            return Err(err(
                "ui source url must be https:// or a template resolved to it",
            ));
        }
        if self.allow.is_empty() {
            return Err(err("ui source requires a non-empty allow host list"));
        }
        for host in &self.allow {
            if host.is_empty() || host.contains('/') || host.contains(' ') {
                return Err(err(format!("invalid ui source allow host '{host}'")));
            }
        }
        Ok(())
    }
}

impl AutoAction {
    fn from_json(value: &Value) -> Result<Self, UiError> {
        let object = value
            .as_object()
            .ok_or_else(|| err("ui auto must be an object"))?;
        ensure_known(
            object,
            &["action", "every_s", "context", "success", "failure"],
            "ui auto",
        )?;
        let action = object
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| err("ui auto requires action"))?
            .to_string();
        let every_s = object
            .get("every_s")
            .and_then(Value::as_u64)
            .ok_or_else(|| err("ui auto requires every_s"))?;
        let context = object.get("context").cloned().unwrap_or_else(|| json!({}));
        let success = data_map(object.get("success"))?;
        let failure = data_map(object.get("failure"))?;
        Ok(Self {
            action,
            every_s,
            context,
            success,
            failure,
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "action": self.action,
            "every_s": self.every_s,
            "context": self.context,
            "success": self.success,
            "failure": self.failure
        })
    }

    fn validate(&self, actions: &BTreeMap<String, UiAction>) -> Result<(), UiError> {
        validate_action_name(&self.action)?;
        if !actions.contains_key(&self.action) {
            return Err(err(format!(
                "ui auto action '{}' is not declared",
                self.action
            )));
        }
        if !(30..=3600).contains(&self.every_s) {
            return Err(err("ui auto every_s must be between 30 and 3600"));
        }
        if !self.context.is_object() {
            return Err(err("ui auto context must be an object"));
        }
        if self.context.to_string().len() > MAX_DATA_BYTES {
            return Err(err("ui auto context is too large"));
        }
        Ok(())
    }
}

fn data_map(value: Option<&Value>) -> Result<BTreeMap<String, Value>, UiError> {
    match value {
        None => Ok(BTreeMap::new()),
        Some(Value::Object(map)) => {
            let mut out = BTreeMap::new();
            for (path, value) in map {
                if !path.starts_with('/') || path.len() > 200 {
                    return Err(err(format!("invalid ui auto data path '{path}'")));
                }
                validate_strings(value)?;
                out.insert(path.clone(), value.clone());
            }
            Ok(out)
        }
        Some(_) => Err(err("ui auto success/failure must be objects")),
    }
}

impl McpAppSpec {
    fn from_json(object: &Map<String, Value>) -> Result<Self, UiError> {
        ensure_known(
            object,
            &["protocol", "entry", "assets", "csp", "permissions"],
            "mcp app ui",
        )?;
        let entry = object
            .get("entry")
            .and_then(Value::as_str)
            .ok_or_else(|| err("mcp app ui requires entry"))?
            .to_string();
        let assets = match object.get("assets") {
            Some(Value::Object(map)) => {
                let mut assets = BTreeMap::new();
                for (path, content) in map {
                    let content = content
                        .as_str()
                        .ok_or_else(|| err(format!("asset '{path}' must be a string")))?;
                    assets.insert(path.clone(), content.to_string());
                }
                assets
            }
            _ => return Err(err("mcp app ui requires assets")),
        };
        let csp = object.get("csp").cloned().unwrap_or_else(|| json!({}));
        let permissions = object
            .get("permissions")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            entry,
            assets,
            csp,
            permissions,
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "protocol": MCP_APP_PROTOCOL,
            "entry": self.entry,
            "assets": self.assets,
            "csp": self.csp,
            "permissions": self.permissions
        })
    }

    fn validate(&self) -> Result<(), UiError> {
        if self.assets.len() != 1 {
            return Err(err(
                "mcp app v1 requires exactly one self-contained HTML asset",
            ));
        }
        if !self.assets.contains_key(&self.entry) {
            return Err(err("mcp app entry is not in assets"));
        }
        if !self.csp.is_object() {
            return Err(err("mcp app csp must be an object"));
        }
        if !self.permissions.is_empty() {
            return Err(err("mcp app permissions are not supported in v1"));
        }
        let mut total = 0usize;
        for (path, content) in &self.assets {
            validate_asset_path(path)?;
            if content.len() > MAX_MCP_HTML {
                return Err(err(format!("asset '{path}' is too large")));
            }
            total = total.saturating_add(content.len());
        }
        if total > MAX_MCP_TOTAL {
            return Err(err("mcp app assets are too large"));
        }
        let entry = self.assets.get(&self.entry).expect("checked above");
        if !entry.to_ascii_lowercase().contains("<html") {
            return Err(err("mcp app entry must be an HTML document"));
        }
        Ok(())
    }

    pub fn asset_digest(_path: &str, content: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(content.as_bytes());
        format!("sha256:{}", hex(&hasher.finalize()))
    }
}

fn ensure_known(object: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), UiError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(err(format!("unknown {what} field '{key}'")));
        }
    }
    Ok(())
}

fn validate_action_name(name: &str) -> Result<(), UiError> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
    {
        return Err(err(format!("invalid ui action name '{name}'")));
    }
    Ok(())
}

fn validate_asset_path(path: &str) -> Result<(), UiError> {
    if path.is_empty() || path.len() > 200 {
        return Err(err("invalid mcp app asset path"));
    }
    if path.starts_with('/') || path.contains('\\') || path.contains("..") {
        return Err(err(format!("unsafe mcp app asset path '{path}'")));
    }
    if path.split('/').any(|part| part.is_empty() || part == ".") {
        return Err(err(format!("unsafe mcp app asset path '{path}'")));
    }
    let lower = path.to_ascii_lowercase();
    let ok_ext = [".html"].iter().any(|ext| lower.ends_with(ext));
    if !ok_ext {
        return Err(err(format!("unsupported mcp app asset type '{path}'")));
    }
    Ok(())
}

/// Validate runtime `ui.update` messages. Updates may target a surface that
/// already exists in the live UI (for example the right-dock `widget`
/// surface), so `updateDataModel`/`updateComponents`/`deleteSurface` do not
/// require a preceding `createSurface` in the same batch.
pub fn validate_update_messages(messages: &[Value]) -> Result<(), UiError> {
    let mut surfaces: BTreeMap<String, Surface> = BTreeMap::new();
    for (index, message) in messages.iter().enumerate() {
        let object = message
            .as_object()
            .ok_or_else(|| err("message must be an object"))?;
        if object.get("version").and_then(Value::as_str) != Some(A2UI_VERSION) {
            return Err(err("unsupported a2ui version (expected 1.0)"));
        }
        let kinds: Vec<&str> = object
            .keys()
            .filter(|key| key.as_str() != "version")
            .map(String::as_str)
            .collect();
        if kinds.len() != 1 {
            return Err(err("message must contain exactly one action"));
        }
        match kinds[0] {
            "updateDataModel" => {
                let value = object["updateDataModel"]
                    .as_object()
                    .ok_or_else(|| err("updateDataModel must be an object"))?;
                ensure_known(value, &["surfaceId", "data"], "updateDataModel")?;
                let id = value
                    .get("surfaceId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| err("updateDataModel requires surfaceId"))?;
                if id.is_empty() || id.len() > 128 {
                    return Err(err("invalid surfaceId"));
                }
                validate_data(
                    value
                        .get("data")
                        .ok_or_else(|| err("updateDataModel requires data"))?,
                )?;
            }
            "updateComponents" => {
                let value = object["updateComponents"]
                    .as_object()
                    .ok_or_else(|| err("updateComponents must be an object"))?;
                ensure_known(value, &["surfaceId", "components"], "updateComponents")?;
                let id = value
                    .get("surfaceId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| err("updateComponents requires surfaceId"))?;
                if id.is_empty() || id.len() > 128 {
                    return Err(err("invalid surfaceId"));
                }
                let surface = surfaces.entry(id.to_string()).or_default();
                add_components(
                    surface,
                    value
                        .get("components")
                        .ok_or_else(|| err("updateComponents requires components"))?,
                )?;
            }
            "deleteSurface" => {
                let value = object["deleteSurface"]
                    .as_object()
                    .ok_or_else(|| err("deleteSurface must be an object"))?;
                ensure_known(value, &["surfaceId"], "deleteSurface")?;
                let id = value
                    .get("surfaceId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| err("deleteSurface requires surfaceId"))?;
                surfaces.remove(id);
            }
            _ => apply_message(&mut surfaces, message)
                .map_err(|e| err(format!("message {index}: {e}")))?,
        }
    }
    for (id, surface) in &surfaces {
        validate_surface(id, surface)?;
    }
    Ok(())
}

/// Validate standalone A2UI messages (used by the runtime `ui.update` path).
pub fn validate_messages(messages: &[Value]) -> Result<(), UiError> {
    let mut surfaces: BTreeMap<String, Surface> = BTreeMap::new();
    for (index, message) in messages.iter().enumerate() {
        apply_message(&mut surfaces, message).map_err(|e| err(format!("message {index}: {e}")))?;
    }
    for (id, surface) in &surfaces {
        validate_surface(id, surface)?;
    }
    Ok(())
}

#[derive(Default)]
struct Surface {
    components: BTreeMap<String, Value>,
}

fn apply_message(surfaces: &mut BTreeMap<String, Surface>, message: &Value) -> Result<(), UiError> {
    let object = message
        .as_object()
        .ok_or_else(|| err("message must be an object"))?;
    if object.get("version").and_then(Value::as_str) != Some(A2UI_VERSION) {
        return Err(err("unsupported a2ui version (expected 1.0)"));
    }
    let mut kinds = Vec::new();
    for key in object.keys() {
        if key != "version" {
            kinds.push(key.as_str());
        }
    }
    if kinds.len() != 1 {
        return Err(err("message must contain exactly one action"));
    }
    match kinds[0] {
        "createSurface" => {
            let value = object["createSurface"]
                .as_object()
                .ok_or_else(|| err("createSurface must be an object"))?;
            ensure_known(
                value,
                &["surfaceId", "catalogId", "components", "dataModel"],
                "createSurface",
            )?;
            let id = value
                .get("surfaceId")
                .and_then(Value::as_str)
                .ok_or_else(|| err("createSurface requires surfaceId"))?;
            if id.is_empty() || id.len() > 128 {
                return Err(err("invalid surfaceId"));
            }
            if let Some(catalog) = value.get("catalogId").and_then(Value::as_str) {
                if catalog != CATALOG_ID {
                    return Err(err(format!("unsupported catalog '{catalog}'")));
                }
            }
            let surface = surfaces.entry(id.to_string()).or_default();
            if let Some(components) = value.get("components") {
                add_components(surface, components)?;
            }
            if let Some(data) = value.get("dataModel") {
                validate_data(data)?;
            }
        }
        "updateComponents" => {
            let value = object["updateComponents"]
                .as_object()
                .ok_or_else(|| err("updateComponents must be an object"))?;
            ensure_known(value, &["surfaceId", "components"], "updateComponents")?;
            let id = value
                .get("surfaceId")
                .and_then(Value::as_str)
                .ok_or_else(|| err("updateComponents requires surfaceId"))?;
            let surface = surfaces
                .get_mut(id)
                .ok_or_else(|| err(format!("unknown surface '{id}'")))?;
            add_components(
                surface,
                value
                    .get("components")
                    .ok_or_else(|| err("updateComponents requires components"))?,
            )?;
        }
        "updateDataModel" => {
            let value = object["updateDataModel"]
                .as_object()
                .ok_or_else(|| err("updateDataModel must be an object"))?;
            ensure_known(value, &["surfaceId", "data"], "updateDataModel")?;
            let id = value
                .get("surfaceId")
                .and_then(Value::as_str)
                .ok_or_else(|| err("updateDataModel requires surfaceId"))?;
            if !surfaces.contains_key(id) {
                return Err(err(format!("unknown surface '{id}'")));
            }
            validate_data(
                value
                    .get("data")
                    .ok_or_else(|| err("updateDataModel requires data"))?,
            )?;
        }
        "deleteSurface" => {
            let value = object["deleteSurface"]
                .as_object()
                .ok_or_else(|| err("deleteSurface must be an object"))?;
            ensure_known(value, &["surfaceId"], "deleteSurface")?;
            let id = value
                .get("surfaceId")
                .and_then(Value::as_str)
                .ok_or_else(|| err("deleteSurface requires surfaceId"))?;
            surfaces.remove(id);
        }
        other => return Err(err(format!("unsupported a2ui message '{other}'"))),
    }
    Ok(())
}

fn add_components(surface: &mut Surface, value: &Value) -> Result<(), UiError> {
    let components = value
        .as_array()
        .ok_or_else(|| err("components must be an array"))?;
    if surface.components.len().saturating_add(components.len()) > MAX_COMPONENTS {
        return Err(err("too many components"));
    }
    for component in components {
        let object = component
            .as_object()
            .ok_or_else(|| err("component must be an object"))?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| err("component requires id"))?;
        if id.is_empty() || id.len() > 128 {
            return Err(err("invalid component id"));
        }
        let kind = object
            .get("component")
            .and_then(Value::as_str)
            .ok_or_else(|| err("component requires component type"))?;
        let spec =
            catalog_component(kind).ok_or_else(|| err(format!("unknown component '{kind}'")))?;
        for (key, value) in object {
            if UNIVERSAL_KEYS.contains(&key.as_str()) {
                continue;
            }
            let allowed = spec
                .get("props")
                .and_then(Value::as_array)
                .map(|props| props.iter().any(|p| p.as_str() == Some(key)))
                .unwrap_or(false);
            if !allowed {
                return Err(err(format!(
                    "component '{kind}' does not allow property '{key}'"
                )));
            }
            validate_strings(value)?;
            validate_bindings(value)?;
        }
        for required in spec
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(name) = required.as_str() {
                if !object.contains_key(name) {
                    return Err(err(format!(
                        "component '{kind}' requires property '{name}'"
                    )));
                }
            }
        }
        if let Some(child) = object.get("child") {
            let child = child
                .as_str()
                .ok_or_else(|| err("component child must be a string"))?;
            if child.is_empty() {
                return Err(err("component child must not be empty"));
            }
        }
        if let Some(children) = object.get("children") {
            let children = children
                .as_array()
                .ok_or_else(|| err("component children must be an array"))?;
            if children.len() > 64 {
                return Err(err("too many children"));
            }
            for child in children {
                if !child.as_str().map(|s| !s.is_empty()).unwrap_or(false) {
                    return Err(err("component child must be a non-empty string"));
                }
            }
        }
        if object.contains_key("action") {
            validate_action_ref(object["action"].clone())?;
            if !spec.get("action").and_then(Value::as_bool).unwrap_or(false) {
                return Err(err(format!("component '{kind}' does not support actions")));
            }
        }
        surface.components.insert(id.to_string(), component.clone());
    }
    Ok(())
}

fn validate_action_ref(action: Value) -> Result<(), UiError> {
    let object = action
        .as_object()
        .ok_or_else(|| err("component action must be an object"))?;
    if object.contains_key("event") {
        let event = object["event"]
            .as_object()
            .ok_or_else(|| err("action event must be an object"))?;
        ensure_known(event, &["name", "context"], "action event")?;
        let name = event
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| err("action event requires name"))?;
        validate_action_name(name)?;
    } else if object.contains_key("functionCall") {
        let call = object["functionCall"]
            .as_object()
            .ok_or_else(|| err("functionCall must be an object"))?;
        let name = call
            .get("@call")
            .and_then(Value::as_str)
            .ok_or_else(|| err("functionCall requires @call"))?;
        if !catalog_function(name) {
            return Err(err(format!("unknown ui function '{name}'")));
        }
    } else {
        return Err(err("action must contain event or functionCall"));
    }
    Ok(())
}

fn validate_surface(id: &str, surface: &Surface) -> Result<(), UiError> {
    let mut parents: BTreeMap<&str, usize> = BTreeMap::new();
    for (component_id, component) in &surface.components {
        if let Some(child) = component.get("child").and_then(Value::as_str) {
            if !surface.components.contains_key(child) {
                return Err(err(format!(
                    "surface '{id}': component '{component_id}' references missing child '{child}'"
                )));
            }
            *parents.entry(child).or_default() += 1;
        }
        if let Some(children) = component.get("children").and_then(Value::as_array) {
            for child in children.iter().filter_map(Value::as_str) {
                if !surface.components.contains_key(child) {
                    return Err(err(format!(
                        "surface '{id}': component '{component_id}' references missing child '{child}'"
                    )));
                }
                *parents.entry(child).or_default() += 1;
            }
        }
    }
    if let Some((child, count)) = parents.iter().find(|(_, count)| **count > 1) {
        return Err(err(format!(
            "surface '{id}': component '{child}' has {count} parents (tree expected)"
        )));
    }
    // Depth from every root, plus cycle detection over all nodes.
    let roots: Vec<&str> = surface
        .components
        .keys()
        .map(String::as_str)
        .filter(|id| !parents.contains_key(id))
        .collect();
    let mut seen = BTreeSet::new();
    for root in roots {
        walk(root, surface, &mut seen, &mut BTreeSet::new(), 1)?;
    }
    // Components without a root are either a cycle or unreachable; walking
    // each one detects cycles that have no parentless entry point.
    let remaining: Vec<String> = surface
        .components
        .keys()
        .filter(|id| !seen.contains(*id))
        .cloned()
        .collect();
    for id in remaining {
        walk(&id, surface, &mut seen, &mut BTreeSet::new(), 1)?;
    }
    Ok(())
}

fn walk(
    id: &str,
    surface: &Surface,
    seen: &mut BTreeSet<String>,
    stack: &mut BTreeSet<String>,
    depth: usize,
) -> Result<(), UiError> {
    if seen.contains(id) {
        return Ok(());
    }
    if depth > MAX_DEPTH {
        return Err(err(format!("component tree is deeper than {MAX_DEPTH}")));
    }
    if !stack.insert(id.to_string()) {
        return Err(err(format!("component cycle at '{id}'")));
    }
    if let Some(component) = surface.components.get(id) {
        if let Some(child) = component.get("child").and_then(Value::as_str) {
            walk(child, surface, seen, stack, depth + 1)?;
        }
        if let Some(children) = component.get("children").and_then(Value::as_array) {
            for child in children.iter().filter_map(Value::as_str) {
                walk(child, surface, seen, stack, depth + 1)?;
            }
        }
    }
    stack.remove(id);
    seen.insert(id.to_string());
    Ok(())
}

fn validate_bindings(value: &Value) -> Result<(), UiError> {
    match value {
        Value::Object(map) => {
            if let Some(call) = map.get("@call") {
                let name = call
                    .as_str()
                    .ok_or_else(|| err("@call must be a function name"))?;
                if !catalog_function(name) {
                    return Err(err(format!("unknown ui function '{name}'")));
                }
            }
            if let Some(path) = map.get("@path") {
                if !path.as_str().map(|p| p.starts_with('/')).unwrap_or(false) {
                    return Err(err("@path must start with '/'"));
                }
            }
            for item in map.values() {
                validate_bindings(item)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                validate_bindings(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_data(value: &Value) -> Result<(), UiError> {
    let encoded = serde_json::to_vec(value).map_err(|e| err(e.to_string()))?;
    if encoded.len() > MAX_DATA_BYTES {
        return Err(err("data model is too large"));
    }
    validate_strings(value)
}

fn validate_strings(value: &Value) -> Result<(), UiError> {
    match value {
        Value::String(text) => {
            if text.len() > MAX_STRING {
                return Err(err("string value is too large"));
            }
        }
        Value::Array(items) => {
            for item in items {
                validate_strings(item)?;
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                validate_strings(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../catalog.json"))
            .expect("embedded a2ui catalog is valid")
    })
}

pub fn catalog_json() -> &'static str {
    include_str!("../catalog.json")
}

fn catalog_component(kind: &str) -> Option<&'static Value> {
    catalog().get("components")?.get(kind)
}

fn catalog_function(name: &str) -> bool {
    catalog()
        .get("functions")
        .and_then(Value::as_object)
        .map(|functions| functions.contains_key(name))
        .unwrap_or(false)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<String> {
        vec!["fs.read".to_string(), "fs.write".to_string()]
    }

    fn valid() -> Value {
        json!({
            "protocol": A2UI_PROTOCOL,
            "catalog": CATALOG_ID,
            "messages": [
                {"version":"1.0","createSurface":{"surfaceId":"main","catalogId":CATALOG_ID}},
                {"version":"1.0","updateComponents":{"surfaceId":"main","components":[
                    {"id":"root","component":"Card","child":"col"},
                    {"id":"col","component":"Column","children":["title","run"]},
                    {"id":"title","component":"Text","text":"Hello"},
                    {"id":"run","component":"Button","child":"run_label",
                     "action":{"event":{"name":"go","context":{}}}},
                    {"id":"run_label","component":"Text","text":"Run"}
                ]}},
                {"version":"1.0","updateDataModel":{"surfaceId":"main","data":{"status":"ok"}}}
            ],
            "actions": {"go": {"tool":"fs.read", "requires_approval": false}}
        })
    }

    #[test]
    fn accepts_a_builder_blueprint_and_round_trips_it() {
        let mut value = valid();
        value["blueprint"] = json!({
            "version": 1,
            "window": {"chat": false, "sidebar": false},
            "description": "Additional model context",
            "blocks": [
                {"id": "block1", "type": "heading", "text": "Notes"},
                {"id": "block2", "type": "button", "label": "Refresh", "action": "go"}
            ],
            "actions": {"go": {"tool": "fs.read", "requires_approval": false}}
        });
        let ui = UiSpec::from_json(&value).unwrap();
        ui.validate(&tools()).unwrap();
        let out = ui.to_json();
        assert_eq!(out["blueprint"]["version"], json!(1));
        assert_eq!(
            out["blueprint"]["description"],
            json!("Additional model context")
        );
        assert_eq!(out["blueprint"]["blocks"][0]["type"], json!("heading"));

        let mut with_sidebar = valid();
        with_sidebar["blueprint"] = json!({
            "version": 1,
            "window": {"chat": false, "sidebar": true},
            "blocks": [{"id": "main", "type": "heading", "text": "Main"}],
            "sidebar": [{"id": "side", "type": "text", "text": "Side"}],
            "actions": {}
        });
        with_sidebar["sidebar_messages"] = json!([
            {"version": "1.0", "createSurface": {"surfaceId": "sidebar", "catalogId": CATALOG_ID}},
            {"version": "1.0", "updateComponents": {"surfaceId": "sidebar", "components": [
                {"id": "root", "component": "Text", "text": "Side"}
            ]}}
        ]);
        let sidebar_ui = UiSpec::from_json(&with_sidebar).unwrap();
        sidebar_ui.validate(&tools()).unwrap();
        let out = sidebar_ui.to_json();
        assert_eq!(out["blueprint"]["sidebar"][0]["id"], json!("side"));
        assert_eq!(out["sidebar_messages"].as_array().unwrap().len(), 2);

        value["blueprint"] = json!({"version": 2, "blocks": []});
        assert!(UiSpec::from_json(&value).unwrap_err().0.contains("version"));
        value["blueprint"] = json!({"version": 1, "blocks": [{"id": "x", "type": "unknown"}]});
        assert!(UiSpec::from_json(&value).unwrap_err().0.contains("unknown"));
    }

    #[test]
    fn accepts_a_valid_surface() {
        let ui = UiSpec::from_json(&valid()).unwrap();
        ui.validate(&tools()).unwrap();
    }

    #[test]
    fn rejects_unknown_component() {
        let mut value = valid();
        value["messages"][1]["updateComponents"]["components"][2]["component"] = json!("Marquee");
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }

    #[test]
    fn rejects_tool_outside_caps() {
        let mut value = valid();
        value["actions"]["go"]["tool"] = json!("bash");
        let err = UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .unwrap_err();
        assert!(err.to_string().contains("outside the manifest"));
    }

    #[test]
    fn rejects_cycles() {
        let mut value = valid();
        value["messages"][1]["updateComponents"]["components"] = json!([
            {"id":"a","component":"Card","child":"b"},
            {"id":"b","component":"Card","child":"a"}
        ]);
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }

    #[test]
    fn rejects_unknown_function() {
        let mut value = valid();
        value["messages"][1]["updateComponents"]["components"][2] = json!({
            "id":"title","component":"Text","text":{"@call":"eval","args":{}}
        });
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }

    #[test]
    fn mcp_paths_are_confined() {
        let ui = json!({
            "protocol": MCP_APP_PROTOCOL,
            "entry": "index.html",
            "assets": {"index.html": "<html></html>", "../x.html": "<html></html>"}
        });
        assert!(UiSpec::from_json(&ui).unwrap().validate(&[]).is_err());
    }

    #[test]
    fn mcp_ok() {
        let ui = json!({
            "protocol": MCP_APP_PROTOCOL,
            "entry": "index.html",
            "assets": {"index.html": "<html>hi</html>"}
        });
        UiSpec::from_json(&ui).unwrap().validate(&[]).unwrap();
    }

    #[test]
    fn auto_action_must_exist_and_be_bounded() {
        let mut value = valid();
        value["auto"] = json!({
            "action": "go",
            "every_s": 60,
            "context": {},
            "success": {"/status": "ok"},
            "failure": {"/status": "error"}
        });
        UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .unwrap();

        value["auto"]["action"] = json!("missing");
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
        value["auto"]["action"] = json!("go");
        value["auto"]["every_s"] = json!(10);
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }

    #[test]
    fn rejects_too_many_components() {
        let mut components = Vec::new();
        for index in 0..(MAX_COMPONENTS + 1) {
            components.push(json!({"id": format!("c{index}"), "component": "Text", "text": "x"}));
        }
        let mut value = valid();
        value["messages"][1]["updateComponents"]["components"] = json!(components);
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }

    #[test]
    fn accepts_declarative_sources_with_source_action() {
        let value = json!({
            "protocol": "a2ui/1.0",
            "catalog": CATALOG_ID,
            "messages": [
                {"version":"1.0","createSurface":{"surfaceId":"main","catalogId":CATALOG_ID}},
                {"version":"1.0","updateComponents":{"surfaceId":"main","components":[
                    {"id":"root","component":"Text","text":"hello"}
                ]}}
            ],
            "sources": {
                "weather": {
                    "method":"GET",
                    "url":"https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}",
                    "allow":["api.open-meteo.com"],
                    "map":{"temperature":"current.temperature_2m"},
                    "limit":4096
                }
            },
            "actions": {"refresh":{"source":"weather","requires_approval":false}}
        });
        let ui = UiSpec::from_json(&value).expect("parse ui");
        ui.validate(&["http.fetch".to_string()])
            .expect("validate ui");
        assert!(ui.validate(&[]).is_err());
    }

    #[test]
    fn rejects_deep_tree_and_long_strings() {
        let mut components = Vec::new();
        for index in 0..(MAX_DEPTH + 2) {
            let mut component =
                json!({"id": format!("c{index}"), "component": "Text", "text": "x"});
            if index + 1 < MAX_DEPTH + 2 {
                component["component"] = json!("Card");
                component["child"] = json!(format!("c{}", index + 1));
            }
            components.push(component);
        }
        let mut value = valid();
        value["messages"][1]["updateComponents"]["components"] = json!(components);
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());

        let mut value = valid();
        value["messages"][2]["updateDataModel"]["data"]["blob"] = json!("x".repeat(MAX_STRING + 1));
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }

    #[test]
    fn rejects_large_data_model() {
        let mut value = valid();
        value["messages"][2]["updateDataModel"]["data"]["blob"] =
            json!("x".repeat(MAX_DATA_BYTES + 1));
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }

    #[test]
    fn invalid_version_rejected() {
        let mut value = valid();
        value["messages"][0]["version"] = json!("2.0");
        assert!(UiSpec::from_json(&value)
            .unwrap()
            .validate(&tools())
            .is_err());
    }
    #[test]
    fn accepts_widget_messages_and_runtime_surface_updates() {
        let messages = vec![
            json!({"version":"1.0","createSurface":{"surfaceId":"widget","catalogId":CATALOG_ID}}),
            json!({"version":"1.0","updateComponents":{"surfaceId":"widget","components":[
                {"id":"root","component":"Text","text":"Widget"}
            ]}}),
        ];
        let mut value = valid();
        value["widget_messages"] = json!(messages);
        let ui = UiSpec::from_json(&value).unwrap();
        ui.validate(&tools()).unwrap();
        let out = ui.to_json();
        assert_eq!(out["widget_messages"].as_array().unwrap().len(), 2);
        let update = vec![json!({"version":"1.0","updateDataModel":{
            "surfaceId":"widget","data":{"status":"ok"}
        }})];
        validate_update_messages(&update).unwrap();
    }

    #[test]
    fn accepts_blueprint_widget_blocks() {
        let mut value = valid();
        value["blueprint"] = json!({
            "version": 1,
            "window": {"chat": false, "sidebar": false},
            "blocks": [{"id": "main", "type": "text", "text": "Main"}],
            "widget": [{"id": "side", "type": "progress", "label": "Plan", "value": 1}]
        });
        let ui = UiSpec::from_json(&value).unwrap();
        ui.validate(&tools()).unwrap();
    }
}
