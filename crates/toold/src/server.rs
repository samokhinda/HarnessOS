//! JSON-RPC server over the toold unix socket.
//!
//! Methods: `tools/list`, `tools/describe`, `tools/call`, `status`, `ping`.
//! Each call spawns a fresh sandboxed tool process (`toold __sandbox_exec`),
//! sends one request and returns the tool's answer.

use crate::capability::{FileCapability, JobCapability, ShellCapability};
use crate::registry::{InstalledTool, Registry};
use crate::sandbox;
use harnessos_agent_core::cap::Capability;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const DEFAULT_TOOL_CALL_TIMEOUT: Duration = Duration::from_secs(15);

/// Host:port allowlist for tools with `[permissions] net = true`.
///
/// Loaded from `harness.toml` by the daemon; empty means deny-by-default.
#[derive(Debug, Clone, Default)]
pub struct NetPolicy {
    allow: Vec<String>,
}

impl NetPolicy {
    pub fn new(allow: Vec<String>) -> Self {
        Self { allow }
    }

    pub fn deny_all() -> Self {
        Self { allow: Vec::new() }
    }

    pub fn allows(&self, destination: &str) -> bool {
        harnessos_net_policy::allowlist_allows(&self.allow, destination)
    }

    pub fn entries(&self) -> String {
        self.allow.join(",")
    }

    pub fn ports(&self) -> Vec<u64> {
        self.allow
            .iter()
            .filter_map(|entry| entry.rsplit_once(':'))
            .filter_map(|(_, port)| port.parse::<u64>().ok())
            .collect()
    }
}

/// Effective per-agent network allowlist: the agent's `Capability::Net`
/// entries intersected with the global `policies.allow_net` ceiling.
fn net_for_token(payload: &harnessos_cap_token::CapabilityToken, global: &NetPolicy) -> NetPolicy {
    // An explicit `*` grant (host "*" + port 0) means "everything the global
    // ceiling allows"; its intersection with the ceiling is the ceiling itself.
    if payload
        .caps
        .as_slice()
        .iter()
        .any(|cap| matches!(cap, Capability::Net { host, port, .. } if host == "*" && *port == 0))
    {
        return global.clone();
    }
    let mut allow = Vec::new();
    for cap in payload.caps.as_slice() {
        if let Capability::Net { host, port, .. } = cap {
            let entry = format!("{host}:{port}");
            if global.allows(&entry) && !allow.contains(&entry) {
                allow.push(entry);
            }
        }
    }
    NetPolicy::new(allow)
}

/// Extract `host:port` from an http(s) URL for the allowlist check.
pub fn url_destination(url: &str) -> Result<String, String> {
    harnessos_net_policy::url_destination(url)
}

fn validate_network(policy: &NetPolicy, arguments: &Value) -> Result<(), String> {
    let url = arguments
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "network tool requires a 'url' argument".to_string())?;
    let destination = url_destination(url)?;
    if !policy.allows(&destination) {
        return Err(format!(
            "network destination '{destination}' is not allowlisted"
        ));
    }
    Ok(())
}

#[allow(dead_code)]
pub fn handle_line(line: &str, registry: &Registry, net: &NetPolicy) -> String {
    handle_line_with_identity(line, registry, net, Some(0), None)
}

/// Identity-aware entry point. Local root (harnessctl/admin) bypasses the
/// token check; agent uids must present a valid broker token whose caps
/// include the requested tool.
pub fn handle_line_with_identity(
    line: &str,
    registry: &Registry,
    net: &NetPolicy,
    peer_uid: Option<u32>,
    cap_key: Option<&[u8]>,
) -> String {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => return error(Value::Null, -32700, format!("parse error: {err}")),
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let session = params
        .get("session")
        .and_then(Value::as_str)
        .unwrap_or("admin");
    let call_id = params
        .get("call_id")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("call-{id}"));
    let mut effective_net = net.clone();
    let mut agent = String::new();
    let mut token_skills: Option<Vec<String>> = None;
    let capabilities = crate::capability::ToolCapabilities::<
        crate::capability::NativeFiles,
        crate::capability::NativeShell,
        crate::capability::NativeJobs,
    >::default();

    if method == "tools/call" {
        if let Some(name) = params.get("name").and_then(Value::as_str) {
            if matches!(name, "fs.write" | "fs.edit") {
                if let Err(err) = crate::observation::check_expected(name, &params["arguments"]) {
                    return error(id, -32000, format!("tool '{name}': {err}"));
                }
                if peer_uid.is_some_and(|uid| uid != 0) {
                    if let Err(err) = crate::observation::check(session, name, &params["arguments"])
                    {
                        return error(id, -32000, format!("tool '{name}': {err}"));
                    }
                }
            }
        }
    }
    if method == "tools/call" && peer_uid != Some(0) {
        let Some(token) = params.get("agent_token").and_then(Value::as_str) else {
            return error(
                id,
                -32003,
                "agent tool call requires a capability token".to_string(),
            );
        };
        let Some(key) = cap_key else {
            return error(
                id,
                -32003,
                "capability broker key is unavailable".to_string(),
            );
        };
        let payload = match harnessos_cap_token::verify(key, token, harnessos_cap_token::now_ms()) {
            Ok(payload) => payload,
            Err(err) => return error(id, -32003, format!("invalid capability token: {err}")),
        };
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return error(id, -32602, "tools/call requires params.name".to_string());
        };
        if !payload.has_tool(name) {
            return error(
                id,
                -32003,
                format!("agent {} lacks tool cap '{name}'", payload.agent),
            );
        }
        agent = payload.agent.clone();
        token_skills = payload.skills.clone();
        effective_net = net_for_token(&payload, net);
    }

    match method {
        "tools/list" => match registry.list() {
            Ok(tools) => {
                let mut items: Vec<Value> = tools.iter().map(tool_json).collect();
                items.push(bash_json());
                items.extend(storage_descriptors());
                items.extend(audit_descriptors());
                items.extend(update_descriptors());
                items.extend(shell_descriptors());
                items.extend(capabilities.jobs.descriptors());
                items.extend(capabilities.files.descriptors());
                let include_mcp = params
                    .get("include_mcp")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                if include_mcp {
                    let requested: Option<Vec<String>> = params
                        .get("mcp_servers")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .map(ToString::to_string)
                                .collect()
                        });
                    items.extend(crate::mcp::McpManager::global().descriptors_for(
                        registry,
                        net,
                        requested.as_deref(),
                    ));
                }
                ok(id, json!({ "tools": items }))
            }
            Err(err) => error(id, -32000, err),
        },
        "tools/describe" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return error(
                    id,
                    -32602,
                    "tools/describe requires params.name".to_string(),
                );
            };
            if name == "bash" {
                return ok(id, bash_json());
            }
            if matches!(name, "update.status" | "update.list" | "update.verify") {
                return match update_descriptors()
                    .into_iter()
                    .find(|descriptor| descriptor["name"] == name)
                {
                    Some(descriptor) => ok(id, descriptor),
                    None => error(id, -32602, format!("unknown tool: {name}")),
                };
            }
            if matches!(
                name,
                "audit.verify" | "audit.tail" | "audit.rotate" | "audit.export"
            ) {
                return match audit_descriptors()
                    .into_iter()
                    .find(|descriptor| descriptor["name"] == name)
                {
                    Some(descriptor) => ok(id, descriptor),
                    None => error(id, -32602, format!("unknown tool: {name}")),
                };
            }
            if matches!(
                name,
                "storage.status"
                    | "storage.list"
                    | "storage.checkpoint"
                    | "storage.cleanup"
                    | "storage.restore"
            ) {
                return match storage_descriptors()
                    .into_iter()
                    .find(|descriptor| descriptor["name"] == name)
                {
                    Some(descriptor) => ok(id, descriptor),
                    None => error(id, -32602, format!("unknown tool: {name}")),
                };
            }
            if matches!(
                name,
                "shell_close" | "shell_list" | "shell_signal" | "shell_resize"
            ) {
                return match shell_descriptors()
                    .into_iter()
                    .find(|descriptor| descriptor["name"] == name)
                {
                    Some(descriptor) => ok(id, descriptor),
                    None => error(id, -32602, format!("unknown tool: {name}")),
                };
            }
            if matches!(
                name,
                "glob"
                    | "grep"
                    | "fs.list"
                    | "fs.mkdir"
                    | "fs.delete"
                    | "fs.move"
                    | "apply_patch"
                    | "memory.read"
                    | "memory.write"
                    | "pkg.list"
                    | "fs.read"
                    | "fs.write"
                    | "fs.edit"
                    | "skill.list"
                    | "skill"
                    | "team.read"
                    | "team.write"
                    | "schedule.create"
                    | "schedule.list"
                    | "schedule.delete"
                    | "security.status"
                    | "goal.set"
                    | "goal.status"
                    | "goal.clear"
            ) {
                return match capabilities
                    .files
                    .descriptors()
                    .into_iter()
                    .find(|descriptor| descriptor["name"] == name)
                {
                    Some(descriptor) => ok(id, descriptor),
                    None => error(id, -32602, format!("unknown tool: {name}")),
                };
            }
            if matches!(name, "job_output" | "job_list" | "job_kill") {
                return match capabilities
                    .jobs
                    .descriptors()
                    .into_iter()
                    .find(|descriptor| descriptor["name"] == name)
                {
                    Some(descriptor) => ok(id, descriptor),
                    None => error(id, -32602, format!("unknown tool: {name}")),
                };
            }
            if name.starts_with("mcp.") {
                return match crate::mcp::McpManager::global()
                    .descriptors(registry, net)
                    .into_iter()
                    .find(|descriptor| descriptor["name"] == name)
                {
                    Some(descriptor) => ok(id, descriptor),
                    None => error(id, -32602, format!("unknown MCP tool: {name}")),
                };
            }
            match registry.find(name) {
                Ok(Some(tool)) => ok(id, tool_json(&tool)),
                Ok(None) => error(id, -32602, format!("unknown tool: {name}")),
                Err(err) => error(id, -32000, err),
            }
        }
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return error(id, -32602, "tools/call requires params.name".to_string());
            };
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if matches!(
                name,
                "storage.status"
                    | "storage.list"
                    | "storage.checkpoint"
                    | "storage.cleanup"
                    | "storage.restore"
            ) {
                return match storage_call(name, &arguments) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
                };
            }
            if matches!(name, "update.status" | "update.list" | "update.verify") {
                return match update_call(name, &arguments) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
                };
            }
            if matches!(
                name,
                "audit.verify" | "audit.tail" | "audit.rotate" | "audit.export"
            ) {
                return match audit_call(name, &arguments) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
                };
            }
            if matches!(name, "goal.set" | "goal.status" | "goal.clear") {
                return match goal_call(name, session, &arguments) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
                };
            }
            if name.starts_with("mcp.") {
                return match crate::mcp::McpManager::global().call(
                    registry,
                    name,
                    &arguments,
                    &effective_net,
                ) {
                    Ok(result) => ok(id, result),
                    Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
                };
            }
            if name == "fs.read" {
                if let Some(path) = arguments.get("path").and_then(Value::as_str) {
                    if path.starts_with(crate::spill::SPILL_ROOT) {
                        if !crate::spill::reader_allowed(path, session, peer_uid) {
                            return error(
                                id,
                                -32001,
                                format!(
                                    "[PATH_DENIED] spill path belongs to another session: {path}"
                                ),
                            );
                        }
                        match read_spill(path, &arguments) {
                            Ok(text) => {
                                return ok(
                                    id,
                                    json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                                )
                            }
                            Err(err) => return error(id, -32000, format!("fs.read: {err}")),
                        }
                    }
                }
            }
            if name == "shell_signal" {
                let Some(signal) = arguments.get("signal").and_then(Value::as_str) else {
                    return error(
                        id,
                        -32602,
                        "shell_signal requires params.arguments.signal".to_string(),
                    );
                };
                return match crate::shells::signal(session, signal) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool 'shell_signal': {err}")),
                };
            }
            if name == "shell_resize" {
                let cols = arguments.get("cols").and_then(Value::as_u64).unwrap_or(80) as u16;
                let rows = arguments.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
                return match crate::shells::resize(session, cols, rows) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool 'shell_resize': {err}")),
                };
            }
            if name == "shell_close" {
                return match crate::shells::close(session) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool 'shell_close': {err}")),
                };
            }
            if name == "shell_list" {
                return ok(
                    id,
                    json!({ "content": [{ "type": "text", "text": crate::shells::list() }], "isError": false }),
                );
            }
            if matches!(name, "job_output" | "job_list" | "job_kill") {
                return match capabilities.jobs.call(session, name, &arguments) {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
                };
            }
            if matches!(
                name,
                "glob"
                    | "grep"
                    | "fs.list"
                    | "fs.mkdir"
                    | "fs.delete"
                    | "fs.move"
                    | "apply_patch"
                    | "memory.read"
                    | "memory.write"
                    | "pkg.list"
                    | "fs.read"
                    | "fs.write"
                    | "fs.edit"
                    | "skill.list"
                    | "skill"
                    | "team.read"
                    | "team.write"
                    | "schedule.create"
                    | "schedule.list"
                    | "schedule.delete"
                    | "security.status"
                    | "goal.set"
                    | "goal.status"
                    | "goal.clear"
            ) {
                // A successful fs.read records the file version, and a
                // successful write/edit leaves the file observed at its new
                // version; without this the read-before-write check below would
                // reject every overwrite from a non-root caller.
                return match capabilities.files.call_with_agent_skills(
                    name,
                    &arguments,
                    &agent,
                    token_skills.as_deref(),
                ) {
                    Ok(text) => {
                        crate::observation::note_success(session, name, &arguments);
                        ok(
                            id,
                            json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                        )
                    }
                    Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
                };
            }
            if name == "bash" {
                return match capabilities
                    .shell
                    .call(&arguments, session, &call_id, peer_uid)
                {
                    Ok(text) => ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(err) => error(id, -32000, format!("tool 'bash': {err}")),
                };
            }
            let tool = match registry.find(name) {
                Ok(Some(tool)) => tool,
                Ok(None) => return error(id, -32602, format!("unknown tool: {name}")),
                Err(err) => return error(id, -32000, err),
            };
            if let Err(err) = crate::observation::check_expected(name, &arguments) {
                return error(id, -32000, format!("tool '{name}': {err}"));
            }
            if peer_uid.is_some_and(|uid| uid != 0) {
                if let Err(err) = crate::observation::check(session, name, &arguments) {
                    return error(id, -32000, format!("tool '{name}': {err}"));
                }
            }
            match call_tool(&tool, &arguments, &effective_net, session) {
                Ok(text) => {
                    if name == "fs.read" {
                        if let Some(path) = arguments.get("path").and_then(Value::as_str) {
                            crate::observation::record(session, path);
                            if let Some(version) = crate::observation::version(path) {
                                let text = format!("{text}\n[version: sha256:{version}]");
                                return ok(
                                    id,
                                    json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                                );
                            }
                        }
                    }
                    let text = if text.len() > 4000 {
                        crate::spill::decorate(session, &call_id, text, peer_uid)
                    } else {
                        text
                    };
                    ok(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    )
                }
                Err(err) => error(id, -32000, format!("tool '{name}': {err}")),
            }
        }
        "status" => match registry.list() {
            Ok(tools) => ok(
                id,
                json!({
                    "pid": std::process::id(),
                    "tools": tools.len(),
                    "system_dir": registry.system_dir,
                    "user_dir": registry.user_dir,
                }),
            ),
            Err(err) => error(id, -32000, err),
        },
        "ping" => ok(id, json!({ "pong": true })),
        "" => error(id, -32600, "missing method".to_string()),
        other => error(id, -32601, format!("method not found: {other}")),
    }
}

fn tool_json(tool: &InstalledTool) -> Value {
    let manifest = &tool.manifest;
    json!({
        "name": manifest.name,
        "version": manifest.version,
        "description": manifest.description,
        "system": tool.system,
        "permissions": {
            "read": manifest.read.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "write": manifest.write.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "net": manifest.net,
        },
        "limits": {
            "mem_mb": manifest.mem_mb,
            "cpu_ms": manifest.cpu_ms,
            "pids": manifest.pids,
            "fsize_mb": manifest.fsize_mb,
        },
    })
}

fn tool_call_timeout(manifest: &crate::manifest::ToolManifest) -> Duration {
    if manifest.timeout_ms > 0 {
        Duration::from_millis(manifest.timeout_ms)
    } else {
        DEFAULT_TOOL_CALL_TIMEOUT
    }
}

pub fn call_tool(
    tool: &InstalledTool,
    arguments: &Value,
    net: &NetPolicy,
    _session: &str,
) -> Result<String, String> {
    let manifest = &tool.manifest;
    if manifest.net {
        validate_network(net, arguments)?;
    }
    let uid = sandbox::uid_for_tool(manifest);
    let cgroup_name: String = manifest
        .name
        .chars()
        .map(|character| if character == '.' { '_' } else { character })
        .collect();
    let cgroup = PathBuf::from("/sys/fs/cgroup/harness/tools").join(cgroup_name);
    sandbox::prepare_cgroup(&cgroup, manifest);

    let exe = std::env::current_exe().map_err(|err| format!("cannot resolve toold path: {err}"))?;
    let mut child = Command::new(exe)
        .arg("__sandbox_exec")
        .env("TOOLD_CHILD_TOOL", tool.exec())
        .env("TOOLD_CHILD_DIR", &tool.dir)
        .env("TOOLD_CHILD_READ", join_paths(&manifest.read))
        .env("TOOLD_CHILD_WRITE", join_paths(&manifest.write))
        .env("TOOLD_CHILD_NET", if manifest.net { "1" } else { "0" })
        .env(
            "HARNESSOS_HTTP_PROXY",
            if manifest.net {
                crate::proxy::SOCKET_PATH
            } else {
                ""
            },
        )
        .env(
            "TOOLD_CHILD_NET_PORTS",
            net.ports()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(","),
        )
        .env("TOOLD_CHILD_UID", uid.to_string())
        .env("TOOLD_CHILD_FSIZE_MB", manifest.fsize_mb.to_string())
        .env("TOOLD_CHILD_MEM_MB", manifest.mem_mb.to_string())
        .env("TOOLD_CHILD_CPU_MS", manifest.cpu_ms.to_string())
        .env("TOOLD_CHILD_ALLOW_NET", net.entries())
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|err| format!("cannot spawn sandboxed tool: {err}"))?;

    sandbox::place_in_cgroup(child.id(), &cgroup);

    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": manifest.name, "arguments": arguments },
    })
    .to_string();

    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(format!("{request}\n").as_bytes())
            .map_err(|err| format!("cannot write to tool: {err}"))?;
        let _ = stdin.flush();
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "sandboxed tool has no stdout".to_string())?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let result = reader.read_line(&mut line);
        let _ = sender.send((result, line));
    });

    let received = receiver.recv_timeout(tool_call_timeout(manifest));
    let _ = child.kill();
    let _ = child.wait();

    let (read_result, line) = received.map_err(|_| "tool call timed out".to_string())?;
    read_result.map_err(|err| format!("cannot read tool output: {err}"))?;
    if line.trim().is_empty() {
        return Err("sandboxed tool produced no output (sandbox failure?)".to_string());
    }
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("invalid tool json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("tool error: {error}"));
    }
    Ok(extract_text(&response["result"]))
}

fn update_descriptors() -> Vec<Value> {
    vec![
        json!({
            "name": "update.status",
            "description": "Report active root, kernel and staged update artifacts",
            "permissions": { "read": ["/var/lib/harness/updates"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "update.list",
            "description": "List staged update artifacts",
            "permissions": { "read": ["/var/lib/harness/updates"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "update.verify",
            "description": "Compute the SHA-256 of an update artifact under /work",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
    ]
}

fn update_call(name: &str, arguments: &Value) -> Result<String, String> {
    match name {
        "update.status" => crate::update::status(),
        "update.list" => crate::update::list(),
        "update.verify" => crate::update::verify(arguments),
        other => Err(format!("unknown update tool '{other}'")),
    }
}

fn audit_descriptors() -> Vec<Value> {
    vec![
        json!({
            "name": "audit.verify",
            "description": "Verify the audit hash chain",
            "permissions": { "read": ["/var/lib/harness/audit.jsonl"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "audit.tail",
            "description": "Read the last audit events",
            "permissions": { "read": ["/var/lib/harness/audit.jsonl"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "audit.rotate",
            "description": "Rotate the audit log and start a new chain",
            "permissions": { "read": ["/var/lib/harness/audit.jsonl"], "write": ["/var/lib/harness"], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "audit.export",
            "description": "Export the audit log as JSON",
            "permissions": { "read": ["/var/lib/harness/audit.jsonl"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
    ]
}

fn audit_call(name: &str, arguments: &Value) -> Result<String, String> {
    match name {
        "audit.verify" => crate::audit_tools::verify(),
        "audit.tail" => crate::audit_tools::tail(arguments),
        "audit.rotate" => crate::audit_tools::rotate(),
        "audit.export" => crate::audit_tools::export(),
        other => Err(format!("unknown audit tool '{other}'")),
    }
}

fn storage_descriptors() -> Vec<Value> {
    vec![
        json!({
            "name": "storage.status",
            "description": "Report checkpoint and /work storage status",
            "permissions": { "read": ["/work", "/var/lib/harness/checkpoints"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "storage.list",
            "description": "List checkpoints",
            "permissions": { "read": ["/var/lib/harness/checkpoints"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "storage.checkpoint",
            "description": "Create a checkpoint of /work",
            "permissions": { "read": ["/work"], "write": ["/var/lib/harness/checkpoints"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "storage.cleanup",
            "description": "Remove old checkpoints, keeping the newest N",
            "permissions": { "read": ["/var/lib/harness/checkpoints"], "write": ["/var/lib/harness/checkpoints"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "keep": { "type": "integer" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "storage.restore",
            "description": "Restore a checkpoint into /work (approval)",
            "permissions": { "read": ["/var/lib/harness/checkpoints"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"],
                "additionalProperties": false
            }
        }),
    ]
}

fn storage_call(name: &str, arguments: &Value) -> Result<String, String> {
    match name {
        "storage.status" => crate::storage::status(),
        "storage.list" => crate::storage::list(),
        "storage.checkpoint" => {
            crate::storage::checkpoint(arguments.get("name").and_then(Value::as_str))
        }
        "storage.cleanup" => crate::storage::cleanup(arguments),
        "storage.restore" => crate::storage::restore(
            arguments
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "storage.restore requires 'name'".to_string())?,
        ),
        other => Err(format!("unknown storage tool '{other}'")),
    }
}

const GOAL_DIR: &str = "/work/.harness/goals";

fn goal_path(session: &str) -> Option<std::path::PathBuf> {
    if session.is_empty()
        || !session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return None;
    }
    Some(std::path::Path::new(GOAL_DIR).join(format!("{session}.json")))
}

fn goal_call(name: &str, session: &str, arguments: &Value) -> Result<String, String> {
    let path = goal_path(session).ok_or_else(|| "invalid session id".to_string())?;
    match name {
        "goal.set" => {
            let objective = arguments
                .get("objective")
                .and_then(Value::as_str)
                .ok_or_else(|| "goal.set requires 'objective'".to_string())?;
            let max_rounds = arguments
                .get("max_rounds")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, 1000);
            std::fs::create_dir_all(GOAL_DIR).map_err(|err| format!("create goal dir: {err}"))?;
            let value = json!({
                "session": session,
                "objective": objective,
                "max_rounds": max_rounds,
                "active": true,
            });
            std::fs::write(&path, value.to_string()).map_err(|err| format!("write goal: {err}"))?;
            Ok(value.to_string())
        }
        "goal.status" => match std::fs::read_to_string(&path) {
            Ok(text) => Ok(text),
            Err(_) => Ok(json!({"session": session, "active": false}).to_string()),
        },
        "goal.clear" => {
            let _ = std::fs::remove_file(&path);
            Ok(json!({"session": session, "active": false}).to_string())
        }
        other => Err(format!("unknown goal tool '{other}'")),
    }
}

fn read_spill(path: &str, arguments: &Value) -> Result<String, String> {
    let canonical =
        std::fs::canonicalize(path).map_err(|err| format!("cannot resolve {path}: {err}"))?;
    let root = std::fs::canonicalize(crate::spill::SPILL_ROOT)
        .map_err(|err| format!("cannot resolve spill root: {err}"))?;
    if !canonical.starts_with(&root) {
        return Err(format!("path escapes spill root: {path}"));
    }
    let text =
        std::fs::read_to_string(&canonical).map_err(|err| format!("cannot read {path}: {err}"))?;
    let offset = arguments
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let limit = arguments
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(2000)
        .clamp(1, 2000) as usize;
    let lines: Vec<&str> = text.lines().collect();
    let start = offset.saturating_sub(1).min(lines.len());
    let end = (start + limit).min(lines.len());
    let mut rendered = lines[start..end].join("\n");
    if start > 0 || end < lines.len() {
        rendered.push_str(&format!(
            "\n[showing lines {}-{} of {}]",
            offset,
            offset + (end - start).saturating_sub(1),
            lines.len()
        ));
    }
    Ok(rendered)
}

fn shell_descriptors() -> Vec<Value> {
    vec![
        json!({
            "name": "shell_close",
            "description": "Close the calling session's persistent shell",
            "permissions": { "read": [], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "shell_list",
            "description": "List live persistent shells in this toold",
            "permissions": { "read": [], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "shell_signal",
            "description": "Send INT/TERM/KILL to the calling session's persistent PTY shell",
            "permissions": { "read": [], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "signal": { "type": "string" } },
                "required": ["signal"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "shell_resize",
            "description": "Resize the calling session's persistent PTY shell",
            "permissions": { "read": [], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cols": { "type": "integer" },
                    "rows": { "type": "integer" }
                },
                "additionalProperties": false
            }
        }),
    ]
}

fn bash_json() -> Value {
    json!({
        "name": "bash",
        "version": "0.1.0",
        "description": "Run a bash command confined to /work; persistent uses a PTY shell",
        "system": true,
        "permissions": {
            "read": ["/bin", "/usr/bin", "/usr/share", "/lib", "/usr/lib", "/usr/lib/git-core", "/work", "/tmp", "/dev"],
            "write": ["/work", "/tmp"],
            "net": false
        },
        "limits": { "mem_mb": 256, "cpu_ms": 10000, "pids": 16, "fsize_mb": 16 },
        "inputSchema": {
            "type": "object",
            "properties": {
                "command": { "type": "string" },
                "run_in_background": { "type": "boolean" },
                "persistent": { "type": "boolean" }
            },
            "required": ["command"],
            "additionalProperties": false
        }
    })
}

const SHELL_TIMEOUT: Duration = Duration::from_secs(30);
const SHELL_MAX_CHARS: usize = 16_000;

pub(crate) fn shell_call(
    arguments: &Value,
    session: &str,
    call_id: &str,
    owner_uid: Option<u32>,
) -> Result<String, String> {
    let command = arguments
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "bash requires a string 'command'".to_string())?;
    if command.trim().is_empty() {
        return Err("bash command must not be empty".to_string());
    }
    if command.len() > SHELL_MAX_CHARS {
        return Err(format!(
            "bash command is longer than {SHELL_MAX_CHARS} bytes"
        ));
    }
    let background = arguments
        .get("run_in_background")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let persistent = arguments
        .get("persistent")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if background && persistent {
        return Err("run_in_background and persistent are mutually exclusive".to_string());
    }
    if persistent {
        let text = crate::shells::send(session, command)?;
        return Ok(crate::spill::decorate(session, call_id, text, owner_uid));
    }
    if background {
        let id = crate::jobs::start(session, command)?;
        return Ok(format!("background job {id} started"));
    }
    let exe = std::env::current_exe().map_err(|err| format!("cannot resolve toold path: {err}"))?;
    let uid = sandbox::uid_for("workspace:/work");
    let mut child = Command::new(exe)
        .arg("__sandbox_exec")
        .env("TOOLD_CHILD_SHELL", "1")
        .env("TOOLD_CHILD_COMMAND", command)
        .env("TOOLD_CHILD_DIR", "/bin")
        .env(
            "TOOLD_CHILD_EXEC",
            "/bin:/usr/bin:/usr/lib:/usr/lib/git-core:/lib:/lib64",
        )
        .env(
            "TOOLD_CHILD_READ",
            "/bin:/usr/bin:/usr/share:/usr/lib:/usr/lib/git-core:/lib:/lib64:/work:/tmp:/dev",
        )
        .env("TOOLD_CHILD_WRITE", "/work:/tmp")
        .env("TOOLD_CHILD_NET", "0")
        .env("TOOLD_CHILD_UID", uid.to_string())
        .env("TOOLD_CHILD_FSIZE_MB", "16")
        .env("TOOLD_CHILD_MEM_MB", "256")
        .env("TOOLD_CHILD_CPU_MS", "10000")
        .current_dir("/work")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("cannot spawn shell: {err}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "shell has no stdout".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "shell has no stderr".to_string())?;
    let stdout_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = BufReader::new(stdout).read_to_string(&mut text);
        text
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut text);
        text
    });

    let deadline = std::time::Instant::now() + SHELL_TIMEOUT;
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|err| format!("wait shell: {err}"))?
        {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("bash timed out after {}s", SHELL_TIMEOUT.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut text = stdout_thread.join().unwrap_or_default();
    let err_text = stderr_thread.join().unwrap_or_default();
    if !err_text.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("[stderr]\n");
        text.push_str(&err_text);
    }
    let code = status.code().unwrap_or(-1);
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("[exit code: {code}]"));
    if let Some(reference) = crate::spill::save(session, call_id, &text, owner_uid) {
        text.push_str(&format!(
            "\n[full output: {} ({} bytes)]",
            reference.path.display(),
            reference.bytes
        ));
    }
    Ok(text)
}

fn extract_text(result: &Value) -> String {
    if let Some(items) = result.get("content").and_then(Value::as_array) {
        let parts: Vec<String> = items
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .collect();
        if !parts.is_empty() {
            return parts.join("\n");
        }
    }
    if let Some(text) = result.get("text").and_then(Value::as_str) {
        return text.to_string();
    }
    result.to_string()
}

fn join_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(":")
}

fn ok(id: Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn error(id: Value, code: i64, message: String) -> String {
    let domain = if message.contains("sandbox")
        || message.contains("cannot exec")
        || message.contains("landlock")
        || message.contains("seccomp")
        || message.contains("Permission denied")
    {
        "SANDBOX_DENIED"
    } else if message.contains("MCP") || message.contains("mcp.") {
        "MCP_UNAVAILABLE"
    } else if message.contains("FS_NOT_OBSERVED") {
        "FS_NOT_OBSERVED"
    } else if message.contains("FS_STALE_VERSION") {
        "FS_STALE_VERSION"
    } else if message.contains("network") || message.contains("allowlisted") {
        "NET_HOST_DENIED"
    } else if message.contains("outside /work")
        || message.contains("path escapes")
        || message.contains("path")
    {
        "PATH_DENIED"
    } else if message.contains("invalid") || message.contains("missing") || code == -32602 {
        "ARGS_INVALID"
    } else if message.contains("timed out") {
        "TOOL_TIMEOUT"
    } else if code == -32003 {
        "CAP_DENIED"
    } else {
        "TOOL_UNAVAILABLE"
    };
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
            "data": {
                "code": domain,
                "retryable": matches!(domain, "TOOL_TIMEOUT" | "MCP_UNAVAILABLE")
            },
        },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_registry() -> (Registry, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "harnessos-toold-server-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let system = root.join("system");
        let user = root.join("user");
        std::fs::create_dir_all(system.join("calc")).unwrap();
        std::fs::write(
            system.join("calc/tool.toml"),
            "name = \"calc\"\nversion = \"0.1.0\"\ndescription = \"calc\"\nexec = \"/usr/lib/harness/tools/calc/calc\"\ntransport = \"stdio\"\n\n[permissions]\nread = []\nwrite = []\nnet = false\n\n[limits]\nmem_mb = 32\ncpu_ms = 1000\npids = 2\nfsize_mb = 1\n",
        )
        .unwrap();
        (Registry::new(system, user), root)
    }

    #[test]
    fn wildcard_agent_capability_intersects_global_policy() {
        let token = harnessos_cap_token::CapabilityToken::new(
            "a-test",
            1,
            harnessos_cap_token::now_ms() + 60_000,
            harnessos_agent_core::CapabilitySet::new(vec![Capability::Net {
                host: "*".to_string(),
                port: 0,
                proto: harnessos_agent_core::cap::NetProto::Tcp,
            }]),
        )
        .unwrap();
        let narrow = NetPolicy::new(vec!["example.com:443".to_string()]);
        let effective = net_for_token(&token, &narrow);
        assert!(effective.allows("example.com:443"));
        assert!(!effective.allows("other.example:443"));
        let all = NetPolicy::new(vec!["*".to_string()]);
        let effective = net_for_token(&token, &all);
        assert!(effective.allows("static.rust-lang.org:443"));
        assert!(effective.allows("example.com:80"));
    }

    #[test]
    fn wildcard_net_policy_allows_any_destination() {
        let policy = NetPolicy::new(vec!["*".to_string()]);
        assert!(policy.allows("ya.ru:443"));
        assert!(policy.allows("example.com:80"));
        assert!(!NetPolicy::deny_all().allows("ya.ru:443"));
    }

    #[test]
    fn lists_tools() {
        let (registry, root) = temp_registry();
        let response = handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
            &registry,
            &NetPolicy::default(),
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        let tools = value["result"]["tools"].as_array().unwrap();
        for expected in ["calc", "bash", "job_output", "job_list", "job_kill"] {
            assert!(
                tools.iter().any(|tool| tool["name"] == expected),
                "missing {expected}"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn agent_uid_requires_matching_capability_token() {
        let (registry, root) = temp_registry();
        let key = [9u8; 32];
        let token = harnessos_cap_token::CapabilityToken::new(
            "a-worker-test",
            1,
            harnessos_cap_token::now_ms() + 60_000,
            harnessos_agent_core::CapabilitySet::new(vec![
                harnessos_agent_core::Capability::Tool {
                    name: "calc".to_string(),
                },
            ]),
        )
        .unwrap();
        let encoded = harnessos_cap_token::mint(&key, &token).unwrap();
        let request = format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"calc","arguments":{{"expression":"2+2"}},"agent_token":"{encoded}"}}}}"#
        );
        let response = handle_line_with_identity(
            &request,
            &registry,
            &NetPolicy::default(),
            Some(60_042),
            Some(&key),
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        // The test host has no sandbox cgroup, so the tool may fail later; the
        // important assertion is that capability admission passed.
        assert_ne!(value["error"]["code"], -32003, "{value}");

        let denied = handle_line_with_identity(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"calc","arguments":{"expression":"2+2"}}}"#,
            &registry,
            &NetPolicy::default(),
            Some(60_042),
            Some(&key),
        );
        let denied: Value = serde_json::from_str(&denied).unwrap();
        assert_eq!(denied["error"]["code"], -32003);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Regression: a non-root caller that reads a file and then overwrites it
    /// must pass the read-before-write check. Before the fix the server never
    /// recorded `fs.read` results, so every overwrite failed with
    /// FS_NOT_OBSERVED even right after a successful read.
    #[test]
    fn agent_read_then_write_passes_observation_check() {
        let work = std::path::Path::new("/work");
        let path = work.join(format!(".toold-obs-{}.txt", std::process::id()));
        if std::fs::create_dir_all(work).is_err() || std::fs::write(&path, "one").is_err() {
            return; // no writable /work (host build): the check is covered by unit tests
        }
        let path_arg = path.to_string_lossy().to_string();
        let (registry, root) = temp_registry();
        let key = [3u8; 32];
        let token = harnessos_cap_token::CapabilityToken::new(
            "a-obs-test",
            1,
            harnessos_cap_token::now_ms() + 60_000,
            harnessos_agent_core::CapabilitySet::new(vec![
                harnessos_agent_core::Capability::Tool {
                    name: "fs.read".to_string(),
                },
                harnessos_agent_core::Capability::Tool {
                    name: "fs.write".to_string(),
                },
            ]),
        )
        .unwrap();
        let encoded = harnessos_cap_token::mint(&key, &token).unwrap();
        let session = format!("s-obs-{}", std::process::id());

        let call = |id: u64, name: &str, arguments: Value| {
            format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"session":"{session}","name":"{name}","arguments":{arguments},"agent_token":"{encoded}"}}}}"#
            )
        };
        let run = |request: &str| -> Value {
            serde_json::from_str(&handle_line_with_identity(
                request,
                &registry,
                &NetPolicy::default(),
                Some(60_042),
                Some(&key),
            ))
            .unwrap()
        };

        let write = call(1, "fs.write", json!({"path": path_arg, "content": "two"}));
        let denied = run(&write);
        assert!(
            denied["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains("FS_NOT_OBSERVED"),
            "overwrite without a read must be denied: {denied}"
        );

        let read = call(2, "fs.read", json!({"path": path_arg}));
        let read_reply = run(&read);
        assert!(read_reply.get("error").is_none(), "{read_reply}");
        assert!(read_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("[version: sha256:"));

        let rewrite = call(3, "fs.write", json!({"path": path_arg, "content": "two"}));
        let rewritten = run(&rewrite);
        assert!(rewritten.get("error").is_none(), "{rewritten}");

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unknown_tool_is_an_error() {
        let (registry, root) = temp_registry();
        let response = handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
            &registry,
            &NetPolicy::default(),
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["error"]["code"], -32602);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn random_inputs_do_not_panic() {
        let (registry, root) = temp_registry();
        let mut seed: u64 = 0xdead_beef_0bad_cafe;
        let iterations: usize = std::env::var("HARNESSOS_FUZZ_ITERATIONS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(300);
        for _ in 0..iterations {
            let mut input = String::new();
            for _ in 0..64 {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let byte = ((seed >> 33) % 95) as u8 + 32;
                input.push(byte as char);
            }
            let response = handle_line(&input, &registry, &NetPolicy::default());
            let _: Value = serde_json::from_str(&response).expect("response is json");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn network_destination_and_allowlist() {
        assert_eq!(
            url_destination("http://127.0.0.1:8080/x").unwrap(),
            "127.0.0.1:8080"
        );
        assert_eq!(
            url_destination("https://api.example.com/v1").unwrap(),
            "api.example.com:443"
        );
        assert!(url_destination("ftp://example.com").is_err());

        let policy = NetPolicy::new(vec!["127.0.0.1:8080".to_string()]);
        assert!(validate_network(&policy, &json!({"url": "http://127.0.0.1:8080/ok"})).is_ok());
        assert!(validate_network(&policy, &json!({"url": "http://127.0.0.1:9999/x"})).is_err());
        assert!(validate_network(
            &NetPolicy::default(),
            &json!({"url": "http://127.0.0.1:8080/x"})
        )
        .is_err());
    }

    #[test]
    fn invalid_json_is_a_parse_error() {
        let (registry, root) = temp_registry();
        let value: Value =
            serde_json::from_str(&handle_line("not json", &registry, &NetPolicy::default()))
                .unwrap();
        assert_eq!(value["error"]["code"], -32700);
        let _ = std::fs::remove_dir_all(root);
    }
}
