//! Agent-to-agent IPC broker.
//!
//! The socket is group-accessible to `harness-agent`; every call must carry a
//! broker-issued HMAC token. The caller identity comes from the token, while
//! the peer uid is an additional audit/defence check. Children may only be
//! called/stopped by their registered parent.

use crate::control::ControlState;
use crate::developer;
use harnessos_agent_core::AgentId;
use harnessos_cap_token::CapabilityToken;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const IPC_SOCKET: &str = "/run/harness/ipc.sock";

/// Events agentd may report into the trusted audit chain. Keep in sync with
/// `Agent::record`/`record_checked` in crates/agentd.
const AGENT_AUDIT_EVENTS: &[&str] = &[
    "access.auto_allow",
    "access.mode",
    "approval.auto_allowed",
    "approval.auto_granted",
    "approval.denied",
    "approval.grant",
    "approval.granted",
    "approval.request",
    "approval.revoke",
    "budget.exceeded",
    "compaction.summary",
    "eval.task",
    "goal.blocked",
    "goal.create",
    "goal.done",
    "goal.failed",
    "goal.start",
    "memory.evict",
    "memory.read",
    "memory.reset",
    "memory.write",
    "fs.patched",
    "model.request",
    "model.response",
    "policy.decision",
    "session.final",
    "session.invalid_answer",
    "session.start",
    "todo",
    "tool.call",
    "tool.call.direct",
    "tool.denied",
    "tool.load",
    "tool.loop_guard",
    "tool.result",
    "tool.scope",
    "ui",
    "ui.source",
    "user.answer",
    "user.question",
    "user.timeout",
];

const MAX_AUDIT_DETAIL_BYTES: usize = 16 * 1024;
const AUDIT_RATE_WINDOW_MS: u64 = 10_000;
const AUDIT_RATE_MAX: u32 = 200;

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn caps_has_tool(payload: &CapabilityToken, name: &str) -> bool {
    payload.caps.as_slice().iter().any(
        |cap| matches!(cap, harnessos_agent_core::Capability::Tool { name: tool } if tool == name),
    )
}

fn caps_has_manage_apps(payload: &CapabilityToken) -> bool {
    payload
        .caps
        .as_slice()
        .iter()
        .any(|cap| matches!(cap, harnessos_agent_core::Capability::ManageApps))
}

/// Forward a search request to the root-owned webgw Unix socket.
fn webgw_search(params: &Value) -> Result<Value, String> {
    let socket = std::env::var("HARNESSOS_WEBGW_SOCKET")
        .unwrap_or_else(|_| "/run/harness/webgw.sock".to_string());
    webgw_search_at(&socket, params)
}

fn webgw_search_at(socket: &str, params: &Value) -> Result<Value, String> {
    let stream = UnixStream::connect(socket)
        .map_err(|err| format!("webgw unavailable at {socket}: {err}"))?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(90)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(90)));
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "search",
        "params": {
            "queries": params.get("queries").cloned().unwrap_or(Value::Null),
            "max_results": params.get("max_results").cloned().unwrap_or(Value::Null),
        }
    });
    writer
        .write_all(request.to_string().as_bytes())
        .map_err(|err| format!("webgw write: {err}"))?;
    writer
        .write_all(b"\n")
        .map_err(|err| format!("webgw write: {err}"))?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("webgw read: {err}"))?;
    if line.trim().is_empty() {
        return Err("webgw returned an empty response".to_string());
    }
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("invalid webgw json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("webgw error: {error}"));
    }
    Ok(response["result"].clone())
}

#[repr(C)]
struct PeerCred {
    pid: libc::pid_t,
    uid: libc::uid_t,
    gid: libc::gid_t,
}

const SO_PEERCRED: libc::c_int = 17;

pub fn bind() -> Result<UnixListener, String> {
    let path = Path::new(IPC_SOCKET);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("create {}: {err}", parent.display()))?;
    }
    let _ = std::fs::remove_file(path);
    let listener =
        UnixListener::bind(path).map_err(|err| format!("bind {}: {err}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))
        .map_err(|err| format!("chmod {}: {err}", path.display()))?;
    if let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) {
        // SAFETY: chown on a valid NUL-terminated path; ignore in host tests
        // where group 60042 may not exist.
        unsafe {
            libc::chown(c_path.as_ptr(), 0, 60_042);
        }
    }
    listener
        .set_nonblocking(true)
        .map_err(|err| format!("nonblocking: {err}"))?;
    Ok(listener)
}

pub fn handle_client(stream: UnixStream, state: &ControlState) {
    let peer_uid = peer_uid(&stream);
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(600)));
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let response = handle_line(line.trim(), peer_uid, state);
    let mut writer = stream;
    let _ = writer.write_all(response.as_bytes());
    let _ = writer.write_all(b"\n");
    let _ = writer.flush();
}

fn handle_line(line: &str, peer_uid: Option<u32>, state: &ControlState) -> String {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => return error(Value::Null, -32700, format!("parse error: {err}")),
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let Some(token) = params.get("agent_token").and_then(Value::as_str) else {
        return error(id, -32003, "IPC requires agent_token".to_string());
    };
    let key = match harnessos_cap_token::read_key(Path::new("/run/harness/cap.key")) {
        Ok(key) => key,
        Err(err) => return error(id, -32003, format!("cap key unavailable: {err}")),
    };
    let payload: CapabilityToken =
        match harnessos_cap_token::verify(&key, token, harnessos_cap_token::now_ms()) {
            Ok(payload) => payload,
            Err(err) => return error(id, -32003, format!("invalid agent token: {err}")),
        };
    let Ok(caller) = AgentId::parse(&payload.agent) else {
        return error(id, -32003, "invalid caller id".to_string());
    };
    let peer_uid = peer_uid.unwrap_or(u32::MAX);

    match method {
        "security.freeze" | "security.resume" | "security.revoke" => {
            if !payload
                .caps
                .as_slice()
                .iter()
                .any(|cap| matches!(cap, harnessos_agent_core::Capability::Spawn { .. }))
            {
                return error(id, -32003, "caller lacks spawn cap".to_string());
            }
            let Some(child) = params.get("id").and_then(Value::as_str) else {
                return error(id, -32602, "security.freeze requires params.id".to_string());
            };
            let Ok(child) = AgentId::parse(child) else {
                return error(id, -32602, "invalid child id".to_string());
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            let Some(record) = manager.inspect_json(&child).ok() else {
                return error(id, -32004, "unknown child".to_string());
            };
            if record
                .get("acb")
                .and_then(|acb| acb.get("parent"))
                .and_then(Value::as_str)
                != Some(caller.as_str())
            {
                return error(id, -32003, "caller is not the child's parent".to_string());
            }
            let result = if method == "security.freeze" {
                manager.freeze_agent(&child)
            } else if method == "security.resume" {
                manager.resume_agent(&child)
            } else {
                manager.revoke_agent(&child)
            };
            match result {
                Ok(()) => ok(id, json!({"id": child.as_str(), "ok": true})),
                Err(err) => error(id, -32000, err),
            }
        }
        "app.verify" => {
            if !caps_has_manage_apps(&payload) || !caps_has_tool(&payload, "app.verify") {
                return error(id, -32003, "caller lacks app.verify capability".to_string());
            }
            let Ok(manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            let result = if let Some(draft) = params.get("draft") {
                manager.verify_draft(&caller, draft)
            } else if let Some(id_text) = params.get("id").and_then(Value::as_str) {
                match AgentId::parse(id_text) {
                    Ok(agent) => manager.verify_installed(&agent),
                    Err(err) => return error(id, -32602, err.to_string()),
                }
            } else if let Some(name) = params.get("name").and_then(Value::as_str) {
                manager.verify_package_name(name)
            } else if let Some(path) = params.get("path").and_then(Value::as_str) {
                manager.verify_package(path)
            } else {
                return error(
                    id,
                    -32602,
                    "app.verify requires draft, id, name or path".to_string(),
                );
            };
            match result {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "app.pack" => {
            if !caps_has_manage_apps(&payload) || !caps_has_tool(&payload, "app.pack") {
                return error(id, -32003, "caller lacks app.pack capability".to_string());
            }
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return error(id, -32602, "app.pack requires params.id".to_string());
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return error(id, -32602, "invalid agent id".to_string());
            };
            let Some(format) = params.get("format").and_then(Value::as_str) else {
                return error(id, -32602, "app.pack requires params.format".to_string());
            };
            let out = params.get("out").and_then(Value::as_str);
            let rootfs = params.get("rootfs").and_then(Value::as_str);
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            match manager.pack_app(&agent_id, format, out, rootfs) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "app.install" | "app.update" => {
            let tool = method;
            if !caps_has_manage_apps(&payload) || !caps_has_tool(&payload, tool) {
                return error(id, -32003, format!("caller lacks {tool} capability"));
            }
            let name = params.get("name").and_then(Value::as_str);
            let path = params.get("path").and_then(Value::as_str);
            if name.is_none() && path.is_none() {
                return error(
                    id,
                    -32602,
                    format!("{tool} requires params.name or params.path"),
                );
            }
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            match manager.install_request(name, path, method == "app.update") {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "web.search" => {
            if !caps_has_tool(&payload, "web.search") {
                return error(id, -32003, "caller lacks web.search capability".to_string());
            }
            match webgw_search(&params) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "app.list" | "app.check-updates" | "app.search" | "app.show" => {
            let tool = method;
            if !caps_has_manage_apps(&payload) || !caps_has_tool(&payload, tool) {
                return error(id, -32003, format!("caller lacks {tool} capability"));
            }
            let Ok(manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            let result = match method {
                "app.list" => manager.package_catalog(),
                "app.check-updates" => manager.check_updates(),
                "app.search" => {
                    let query = params.get("query").and_then(Value::as_str).unwrap_or("");
                    manager.search_packages(query)
                }
                _ => {
                    let Some(query) = params
                        .get("name")
                        .and_then(Value::as_str)
                        .or_else(|| params.get("id").and_then(Value::as_str))
                        .or_else(|| params.get("query").and_then(Value::as_str))
                    else {
                        return error(id, -32602, "app.show requires name or id".to_string());
                    };
                    manager.show_package(query)
                }
            };
            match result {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "app.rollback" | "app.remove" | "app.promote" => {
            let tool = method;
            if !caps_has_manage_apps(&payload) || !caps_has_tool(&payload, tool) {
                return error(id, -32003, format!("caller lacks {tool} capability"));
            }
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return error(id, -32602, format!("{tool} requires params.id"));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return error(id, -32602, "invalid agent id".to_string());
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            let result = match method {
                "app.rollback" => manager.rollback_app(&agent_id),
                "app.remove" => manager.remove_app(&agent_id),
                _ => manager.promote_app(&agent_id),
            };
            match result {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "pkg.list" => {
            let Ok(manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            ok(id, json!({"packages": manager.catalog_json()}))
        }
        "dev.build" => {
            if !caps_has_tool(&payload, "dev.build") {
                return error(id, -32003, "caller lacks dev.build capability".to_string());
            }
            let state_root = match state.assistant.lock() {
                Ok(manager) => manager.state_root().to_path_buf(),
                Err(_) => return error(id, -32000, "agent manager lock poisoned".to_string()),
            };
            let policy = match developer::read_policy(&state_root, caller.as_str()) {
                Ok(policy) => policy,
                Err(err) => return error(id, -32000, err),
            };
            if !policy.can_build() {
                return error(
                    id,
                    -32003,
                    "developer build is not enabled for this agent; ask the operator to set agent policy".to_string(),
                );
            }
            match developer::run_build(caller.as_str(), &params) {
                Ok(value) => {
                    if let Ok(manager) = state.assistant.lock() {
                        let _ = manager.audit_event(
                            "agent",
                            "dev.build",
                            json!({
                                "agent": caller.as_str(),
                                "source_dir": params.get("source_dir"),
                                "kind": params.get("kind"),
                                "name": params.get("name"),
                                "version": params.get("version"),
                                "ok": value.get("ok"),
                                "out": value.get("out"),
                            }),
                        );
                    }
                    ok(id, value)
                }
                Err(err) => error(id, -32000, err),
            }
        }
        "pkg.sign" => {
            if !caps_has_tool(&payload, "pkg.sign") {
                return error(id, -32003, "caller lacks pkg.sign capability".to_string());
            }
            let Some(kind_text) = params.get("kind").and_then(Value::as_str) else {
                return error(id, -32602, "pkg.sign requires params.kind".to_string());
            };
            let Some(path) = params.get("path").and_then(Value::as_str) else {
                return error(id, -32602, "pkg.sign requires params.path".to_string());
            };
            let state_root = match state.assistant.lock() {
                Ok(manager) => manager.state_root().to_path_buf(),
                Err(_) => return error(id, -32000, "agent manager lock poisoned".to_string()),
            };
            let policy = match developer::read_policy(&state_root, caller.as_str()) {
                Ok(policy) => policy,
                Err(err) => return error(id, -32000, err),
            };
            if !policy.can_sign(kind_text) {
                return error(
                    id,
                    -32003,
                    format!("signing kind '{kind_text}' is not enabled for this agent"),
                );
            }
            match developer::sign_artifact(caller.as_str(), kind_text, path) {
                Ok(value) => {
                    if let Ok(manager) = state.assistant.lock() {
                        let _ = manager.audit_event(
                            "package",
                            "package.sign",
                            json!({
                                "agent": caller.as_str(),
                                "kind": kind_text,
                                "path": path,
                                "key_id": value.get("key_id"),
                                "result": "ok",
                            }),
                        );
                    }
                    ok(id, value)
                }
                Err(err) => error(id, -32000, err),
            }
        }
        "dev.install" => {
            if !caps_has_tool(&payload, "dev.install") {
                return error(
                    id,
                    -32003,
                    "caller lacks dev.install capability".to_string(),
                );
            }
            let action = params
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("install");
            if action == "rollback" {
                let Some(kind) = params.get("kind").and_then(Value::as_str) else {
                    return error(
                        id,
                        -32602,
                        "dev.install rollback requires params.kind".to_string(),
                    );
                };
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return error(
                        id,
                        -32602,
                        "dev.install rollback requires params.name".to_string(),
                    );
                };
                if !matches!(kind, "tool" | "runtime") {
                    return error(
                        id,
                        -32602,
                        "dev.install rollback supports tool or runtime".to_string(),
                    );
                }
                let state_root = match state.assistant.lock() {
                    Ok(manager) => manager.state_root().to_path_buf(),
                    Err(_) => return error(id, -32000, "agent manager lock poisoned".to_string()),
                };
                let policy = match developer::read_policy(&state_root, caller.as_str()) {
                    Ok(policy) => policy,
                    Err(err) => return error(id, -32000, err),
                };
                if !policy.can_install(kind) {
                    return error(
                        id,
                        -32003,
                        format!("installing kind '{kind}' is not enabled for this agent"),
                    );
                }
                let result = if kind == "tool" {
                    let binary = std::env::var("HARNESSOS_TOOLD_BIN")
                        .unwrap_or_else(|_| "/usr/lib/harness/toold".to_string());
                    match std::process::Command::new(&binary)
                        .arg("rollback")
                        .arg(name)
                        .output()
                    {
                        Ok(output) if output.status.success() => Ok(json!({
                            "kind": "tool",
                            "name": name,
                            "action": "rollback",
                            "result": "ok",
                            "output": String::from_utf8_lossy(&output.stdout).trim(),
                        })),
                        Ok(output) => Err(format!(
                            "tool rollback failed: {}{}",
                            String::from_utf8_lossy(&output.stdout),
                            String::from_utf8_lossy(&output.stderr)
                        )),
                        Err(err) => Err(format!("cannot run toold: {err}")),
                    }
                } else {
                    match state.runtime.lock() {
                        Ok(mut runtime) => runtime.rollback(name),
                        Err(_) => Err("runtime manager lock poisoned".to_string()),
                    }
                    .map(|value| {
                        json!({
                            "kind": "runtime",
                            "name": name,
                            "action": "rollback",
                            "result": value,
                        })
                    })
                };
                return match result {
                    Ok(value) => {
                        if let Ok(manager) = state.assistant.lock() {
                            let _ = manager.audit_event(
                                "package",
                                "package.rollback",
                                json!({
                                    "agent": caller.as_str(),
                                    "kind": kind,
                                    "name": name,
                                    "result": "ok",
                                }),
                            );
                        }
                        ok(id, value)
                    }
                    Err(err) => error(id, -32000, err),
                };
            }
            let Some(path) = params.get("path").and_then(Value::as_str) else {
                return error(id, -32602, "dev.install requires params.path".to_string());
            };
            let canonical_work = std::fs::canonicalize("/work")
                .unwrap_or_else(|_| std::path::PathBuf::from("/work"));
            let canonical = match std::fs::canonicalize(path) {
                Ok(path) => path,
                Err(err) => return error(id, -32000, format!("path {path}: {err}")),
            };
            if !canonical.starts_with(&canonical_work) {
                return error(
                    id,
                    -32003,
                    "dev.install artifact must be under /work".to_string(),
                );
            }
            let kernel = path;
            let kind = if kernel.ends_with(".tool") || kernel.ends_with(".tool.sig") {
                "tool"
            } else if kernel.ends_with(".runtime")
                || kernel.ends_with(".tar.gz")
                || kernel.ends_with(".tgz")
                || kernel.ends_with(".tar.zst")
            {
                "runtime"
            } else {
                "agent"
            };
            let state_root = match state.assistant.lock() {
                Ok(manager) => manager.state_root().to_path_buf(),
                Err(_) => return error(id, -32000, "agent manager lock poisoned".to_string()),
            };
            let policy = match developer::read_policy(&state_root, caller.as_str()) {
                Ok(policy) => policy,
                Err(err) => return error(id, -32000, err),
            };
            if !policy.can_install(kind) {
                return error(
                    id,
                    -32003,
                    format!("installing kind '{kind}' is not enabled for this agent"),
                );
            }
            let result = match kind {
                "tool" => {
                    let binary = std::env::var("HARNESSOS_TOOLD_BIN")
                        .unwrap_or_else(|_| "/usr/lib/harness/toold".to_string());
                    let output = std::process::Command::new(&binary)
                        .arg("install")
                        .arg(kernel)
                        .output();
                    match output {
                        Ok(output) if output.status.success() => Ok(json!({
                            "kind": "tool",
                            "path": kernel,
                            "result": "installed",
                            "output": String::from_utf8_lossy(&output.stdout).trim(),
                        })),
                        Ok(output) => Err(format!(
                            "tool install failed: {}{}",
                            String::from_utf8_lossy(&output.stdout),
                            String::from_utf8_lossy(&output.stderr)
                        )),
                        Err(err) => Err(format!("cannot run toold: {err}")),
                    }
                }
                "runtime" => match state.runtime.lock() {
                    Ok(mut runtime) => runtime.install_package(std::path::Path::new(kernel)),
                    Err(_) => Err("runtime manager lock poisoned".to_string()),
                }
                .map(|value| json!({"kind": "runtime", "result": value})),
                _ => match state.assistant.lock() {
                    Ok(mut manager) => manager.install_app(kernel, false),
                    Err(_) => Err("agent manager lock poisoned".to_string()),
                }
                .map(|value| json!({"kind": "agent", "result": value})),
            };
            match result {
                Ok(value) => {
                    if let Ok(manager) = state.assistant.lock() {
                        let _ = manager.audit_event(
                            "package",
                            "package.install",
                            json!({
                                "agent": caller.as_str(),
                                "kind": kind,
                                "path": kernel,
                                "result": "installed",
                            }),
                        );
                    }
                    ok(id, value)
                }
                Err(err) => error(id, -32000, err),
            }
        }
        "pkg.install" => {
            if !payload
                .caps
                .as_slice()
                .iter()
                .any(|cap| matches!(cap, harnessos_agent_core::Capability::Spawn { .. }))
            {
                return error(id, -32003, "caller lacks spawn cap".to_string());
            }
            if !caps_has_manage_apps(&payload) {
                return error(
                    id,
                    -32003,
                    "only the app-manager may install packages".to_string(),
                );
            }
            let Some(path) = params.get("path").and_then(Value::as_str) else {
                return error(id, -32602, "pkg.install requires params.path".to_string());
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            match manager.install_app(path, false) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "agent.list" => {
            if !payload
                .caps
                .as_slice()
                .iter()
                .any(|cap| matches!(cap, harnessos_agent_core::Capability::Spawn { .. }))
            {
                return error(id, -32003, "caller lacks spawn cap".to_string());
            }
            let Ok(manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            ok(id, json!({"agents": manager.list_json()}))
        }
        "agent.wait" => {
            let Some(child) = params.get("id").and_then(Value::as_str) else {
                return error(id, -32602, "agent.wait requires params.id".to_string());
            };
            let Ok(child) = AgentId::parse(child) else {
                return error(id, -32602, "invalid child id".to_string());
            };
            let timeout_ms = params
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(30_000)
                .clamp(1, 300_000);
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
            loop {
                let record = {
                    let Ok(manager) = state.assistant.lock() else {
                        return error(id, -32000, "agent manager lock poisoned".to_string());
                    };
                    manager.inspect_json(&child).ok()
                };
                let Some(record) = record else {
                    return error(id, -32004, "unknown child".to_string());
                };
                if record
                    .get("acb")
                    .and_then(|acb| acb.get("parent"))
                    .and_then(Value::as_str)
                    != Some(caller.as_str())
                {
                    return error(id, -32003, "caller is not the child's parent".to_string());
                }
                let terminal = record
                    .get("acb")
                    .and_then(|acb| acb.get("state"))
                    .and_then(Value::as_str)
                    .map(|state| matches!(state, "terminated" | "failed"))
                    .unwrap_or(true);
                if terminal || std::time::Instant::now() >= deadline {
                    return ok(id, record);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        "agent.interrupt" => {
            let Some(child) = params.get("id").and_then(Value::as_str) else {
                return error(id, -32602, "agent.interrupt requires params.id".to_string());
            };
            let Ok(child) = AgentId::parse(child) else {
                return error(id, -32602, "invalid child id".to_string());
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            let Some(record) = manager.inspect_json(&child).ok() else {
                return error(id, -32004, "unknown child".to_string());
            };
            if record
                .get("acb")
                .and_then(|acb| acb.get("parent"))
                .and_then(Value::as_str)
                != Some(caller.as_str())
            {
                return error(id, -32003, "caller is not the child's parent".to_string());
            }
            match manager.stop_agent(&child) {
                Ok(()) => ok(id, json!({"id": child.as_str(), "interrupted": true})),
                Err(err) => error(id, -32000, err),
            }
        }
        "agent.define" => {
            let Some(draft) = params.get("draft") else {
                return error(id, -32602, "agent.define requires params.draft".to_string());
            };
            if draft.get("ui").is_some() && !caps_has_manage_apps(&payload) {
                return error(
                    id,
                    -32003,
                    "only the app-manager may define apps with a UI".to_string(),
                );
            }
            if !payload
                .caps
                .as_slice()
                .iter()
                .any(|cap| matches!(cap, harnessos_agent_core::Capability::Spawn { .. }))
            {
                return error(id, -32003, "caller lacks spawn cap".to_string());
            }
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            match manager.define_from_agent(&caller, draft) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "agent.catalog" => {
            if !payload
                .caps
                .as_slice()
                .iter()
                .any(|cap| matches!(cap, harnessos_agent_core::Capability::Spawn { .. }))
            {
                return error(id, -32003, "caller lacks spawn cap".to_string());
            }
            let Ok(manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            ok(id, json!({"manifests": manager.catalog_json()}))
        }
        "agent.spawn" => {
            let Some(manifest) = params.get("manifest").and_then(Value::as_str) else {
                return error(
                    id,
                    -32602,
                    "agent.spawn requires params.manifest".to_string(),
                );
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            let resolved = match manager.resolve_installed(manifest) {
                Ok(manifest) => manifest,
                Err(err) => return error(id, -32003, err),
            };
            let digest = resolved.metadata.digest.clone();
            let cap_ok = payload.caps.as_slice().iter().any(|cap| {
                matches!(
                    cap,
                    harnessos_agent_core::Capability::Spawn { manifest_digest }
                        if manifest_digest == &digest
                )
            });
            if !cap_ok && !manager.has_spawn_grant(&caller, &digest) {
                return error(
                    id,
                    -32003,
                    format!(
                        "parent lacks Cap::Spawn for manifest digest {digest}; define the agent with `spawn: true` and approve it, or ask the operator for a grant"
                    ),
                );
            }
            match manager.spawn_manifest(resolved, caller.clone()) {
                Ok(child) => ok(
                    id,
                    json!({"id": child.as_str(), "caller": caller.as_str(), "peer_uid": peer_uid}),
                ),
                Err(err) => error(id, -32000, err),
            }
        }
        "agent.call" => {
            let Some(child) = params.get("id").and_then(Value::as_str) else {
                return error(id, -32602, "agent.call requires params.id".to_string());
            };
            let Some(message) = params.get("message").and_then(Value::as_str) else {
                return error(id, -32602, "agent.call requires params.message".to_string());
            };
            let Ok(child) = AgentId::parse(child) else {
                return error(id, -32602, "invalid child id".to_string());
            };
            // Parent check and socket lookup under a short lock; the RPC
            // itself runs unlocked so a slow generation cannot stall the
            // harnessd main loop heartbeat or other broker clients.
            let (socket, session) = {
                let Ok(mut manager) = state.assistant.lock() else {
                    return error(id, -32000, "agent manager lock poisoned".to_string());
                };
                let Some(record) = manager
                    .inspect_json(&child)
                    .ok()
                    .and_then(|value| value.get("acb").cloned())
                else {
                    return error(id, -32004, "unknown child".to_string());
                };
                if record.get("parent").and_then(Value::as_str) != Some(caller.as_str()) {
                    return error(id, -32003, "caller is not the child's parent".to_string());
                }
                let session = match manager.create_session_model(&child, None) {
                    Ok(session) => session,
                    Err(err) => return error(id, -32000, err),
                };
                (manager.worker_socket(&child), session)
            };
            let socket = match socket {
                Ok(socket) => socket,
                Err(err) => return error(id, -32000, err),
            };
            let traceparent = params.get("traceparent").and_then(Value::as_str);
            match crate::agent_manager::rpc_chat_session(
                &socket,
                message,
                traceparent,
                Some(&session),
            ) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "agent.stop" => {
            let Some(child) = params.get("id").and_then(Value::as_str) else {
                return error(id, -32602, "agent.stop requires params.id".to_string());
            };
            let Ok(child) = AgentId::parse(child) else {
                return error(id, -32602, "invalid child id".to_string());
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            let Some(record) = manager.inspect_json(&child).ok() else {
                return error(id, -32004, "unknown child".to_string());
            };
            if record
                .get("acb")
                .and_then(|acb| acb.get("parent"))
                .and_then(Value::as_str)
                != Some(caller.as_str())
            {
                return error(id, -32003, "caller is not the child's parent".to_string());
            }
            match manager.stop_agent(&child) {
                Ok(()) => ok(id, json!({"ok": true})),
                Err(err) => error(id, -32000, err),
            }
        }
        "audit.append" => {
            if !matches!(peer_uid, 0 | 60_042) {
                return error(
                    id,
                    -32003,
                    "audit.append requires the agent uid".to_string(),
                );
            }
            let (session_key, event, detail) = match audit_append_params(&params, &caller) {
                Ok(value) => value,
                Err(message) => return error(id, -32602, message),
            };
            {
                let now = now_unix_ms();
                let Ok(mut buckets) = state.audit_rate.lock() else {
                    return error(id, -32000, "audit rate lock poisoned".to_string());
                };
                let entry = buckets
                    .entry(caller.as_str().to_string())
                    .or_insert((now, 0));
                if now.saturating_sub(entry.0) > AUDIT_RATE_WINDOW_MS {
                    *entry = (now, 0);
                }
                entry.1 = entry.1.saturating_add(1);
                if entry.1 > AUDIT_RATE_MAX {
                    return error(id, -32029, "audit.append: rate limit exceeded".to_string());
                }
            }
            let Ok(manager) = state.assistant.lock() else {
                return error(id, -32000, "agent manager lock poisoned".to_string());
            };
            if manager.inspect_json(&caller).is_err() {
                return error(id, -32003, "audit.append: unknown caller".to_string());
            }
            match manager.audit_event(&session_key, &event, detail) {
                Ok(event) => ok(
                    id,
                    json!({
                        "seq": event.get("seq").cloned().unwrap_or(Value::Null),
                        "hash": event.get("hash").cloned().unwrap_or(Value::Null),
                    }),
                ),
                Err(err) => error(id, -32000, format!("audit.append failed: {err}")),
            }
        }
        "ping" => ok(id, json!({"pong": true, "agent": caller.as_str()})),
        other => error(id, -32601, format!("unknown IPC method '{other}'")),
    }
}

/// Validate an `audit.append` payload and bind it to the authenticated caller.
/// The session key is namespaced (`agent:<id>:<session>`) and the `agent`
/// field is overwritten with the token identity, never trusted from the body.
fn audit_append_params(
    params: &Value,
    caller: &AgentId,
) -> Result<(String, String, Value), String> {
    let Some(session) = params.get("session").and_then(Value::as_str) else {
        return Err("audit.append requires params.session".to_string());
    };
    if session.is_empty() || session.len() > 128 || session.chars().any(char::is_control) {
        return Err("audit.append: invalid session id".to_string());
    }
    let Some(event) = params.get("event").and_then(Value::as_str) else {
        return Err("audit.append requires params.event".to_string());
    };
    if !AGENT_AUDIT_EVENTS.contains(&event) {
        return Err(format!("audit.append: unknown event '{event}'"));
    }
    let detail = params.get("detail").cloned().unwrap_or_else(|| json!({}));
    let Value::Object(mut detail_map) = detail else {
        return Err("audit.append: detail must be a JSON object".to_string());
    };
    detail_map.insert("agent".to_string(), json!(caller.as_str()));
    let detail = Value::Object(detail_map);
    let size = serde_json::to_string(&detail)
        .map(|text| text.len())
        .unwrap_or(usize::MAX);
    if size > MAX_AUDIT_DETAIL_BYTES {
        return Err("audit.append: detail too large".to_string());
    }
    Ok((
        format!("agent:{}:{}", caller.as_str(), session),
        event.to_string(),
        detail,
    ))
}

fn peer_uid(stream: &UnixStream) -> Option<u32> {
    use std::os::unix::io::AsRawFd;
    let mut cred = PeerCred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<PeerCred>() as libc::socklen_t;
    // SAFETY: getsockopt writes into a correctly sized `ucred`-shaped struct.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            SO_PEERCRED,
            &mut cred as *mut PeerCred as *mut libc::c_void,
            &mut len,
        )
    };
    if rc == 0 {
        Some(cred.uid)
    } else {
        None
    }
}

fn ok(id: Value, result: Value) -> String {
    json!({"jsonrpc":"2.0","id":id,"result":result}).to_string()
}

fn error(id: Value, code: i64, message: String) -> String {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caller() -> AgentId {
        AgentId::parse("a-assistant").expect("agent id")
    }

    #[test]
    fn webgw_search_forwards_only_query_fields() {
        use std::io::{BufRead, BufReader, Write};
        let path = std::env::temp_dir().join(format!(
            "harness-webgw-test-{}-{}.sock",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind test webgw");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut line = String::new();
            BufReader::new(stream.try_clone().expect("clone"))
                .read_line(&mut line)
                .expect("read request");
            let request: Value = serde_json::from_str(line.trim()).expect("json request");
            assert_eq!(request["method"], "search");
            assert_eq!(request["params"]["queries"][0], "rust");
            assert_eq!(request["params"]["max_results"], 3);
            assert!(request
                .get("params")
                .and_then(|p| p.get("agent_token"))
                .is_none());
            stream
                .write_all(br#"{"jsonrpc":"2.0","id":1,"result":{"text":"search ok"}}"#)
                .expect("write response");
            stream.write_all(b"\n").expect("write newline");
        });
        let result = webgw_search_at(
            path.to_str().expect("path"),
            &json!({"queries": ["rust"], "max_results": 3, "agent_token": "secret"}),
        )
        .expect("webgw result");
        assert_eq!(result["text"], "search ok");
        server.join().expect("server thread");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn audit_append_binds_caller_and_namespaces_session() {
        let params = json!({
            "session": "s-abc",
            "event": "tool.call",
            "detail": {"tool": "calc", "agent": "a-other"},
            "agent_token": "ignored"
        });
        let (session, event, detail) = audit_append_params(&params, &caller()).expect("valid");
        assert_eq!(session, "agent:a-assistant:s-abc");
        assert_eq!(event, "tool.call");
        assert_eq!(detail["agent"], "a-assistant");
    }

    #[test]
    fn audit_append_rejects_bad_payloads() {
        let caller = caller();
        let cases = [
            json!({}),
            json!({"session": "", "event": "tool.call"}),
            json!({"session": "s", "event": "evil.event"}),
            json!({"session": "s", "event": "tool.call", "detail": []}),
            json!({"session": "s", "event": "tool.call", "detail": {"big": "x".repeat(20 * 1024)}}),
        ];
        for params in cases {
            assert!(
                audit_append_params(&params, &caller).is_err(),
                "should reject {params}"
            );
        }
    }

    #[test]
    fn audit_append_accepts_all_known_events() {
        for event in AGENT_AUDIT_EVENTS {
            let params = json!({"session": "s", "event": event, "detail": {}});
            assert!(audit_append_params(&params, &caller()).is_ok(), "{event}");
        }
    }
}
