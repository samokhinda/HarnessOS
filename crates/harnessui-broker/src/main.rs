//! Root-owned fixed-allowlist broker for `harnessui`.
//!
//! The browser-facing UI never talks to control/agent sockets directly. This
//! process is intentionally tiny: unix socket, strict method allowlist, JSON
//! pass-through for read-only status and agent metadata. No HTTP, no shell,
//! no arbitrary paths.

// Logging must never panic: the daemon is built with `panic = "abort"` and a
// full filesystem turns `println!`/`eprintln!` into ENOSPC -> abort. These
// macros ignore write errors so the broker keeps running.
#[allow(unused_macros)]
macro_rules! print {
    ($($arg:tt)*) => {{
        $crate::say(format_args!($($arg)*))
    }};
}

#[allow(unused_macros)]
macro_rules! println {
    () => {{
        $crate::say(format_args!("\n"))
    }};
    ($($arg:tt)*) => {{
        $crate::say(format_args!(concat!("{}", "\n"), format_args!($($arg)*)))
    }};
}

#[allow(unused_macros)]
macro_rules! eprintln {
    () => {{
        $crate::say_err(format_args!("\n"))
    }};
    ($($arg:tt)*) => {{
        $crate::say_err(format_args!(concat!("{}", "\n"), format_args!($($arg)*)))
    }};
}

/// Best-effort stdout write (ignores ENOSPC/closed pipes).
pub fn say(args: std::fmt::Arguments<'_>) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(args);
    let _ = out.flush();
}

/// Best-effort stderr write.
pub fn say_err(args: std::fmt::Arguments<'_>) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_fmt(args);
    let _ = err.flush();
}

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const BROKER_SOCKET: &str = "/run/harness/ui-broker.sock";
const CONTROL_SOCKET: &str = "/run/harness/control.sock";
const TOOLD_SOCKET: &str = "/run/harness/tools.sock";
const AGENT_SOCKET: &str = "/run/harness/agent.sock";
/// Per-agent RPC sockets: `/run/harness/agents/<id>.sock`. The compat symlink
/// above stays for the built-in assistant / legacy callers.
const AGENTS_SOCKET_DIR: &str = "/run/harness/agents";
const UI_TOKEN: &str = "/run/harness/ui.token";
const LLMGW_CONFIG: &str = "/etc/llmgw.json";
const MODELS_DIR: &str = "/models";
const HARNESSCTL: &str = "/usr/lib/harness/harnessctl";
const AUDIT_LOG: &str = "/var/lib/harness/audit.jsonl";
const AGENTS_DIR: &str = "/var/lib/harness/agents";
/// Transcripts are append-only JSONL; the UI only ever needs the tail.
const MAX_TRANSCRIPT_BYTES: u64 = 4 * 1024 * 1024;
const DEFAULT_EVENTS: usize = 200;
const MAX_EVENTS: usize = 500;
const MAX_SESSIONS: usize = 50;
/// Trace panel limits: the broker reads only the tail of each span log.
const DEFAULT_SPANS: usize = 200;
const MAX_SPANS: usize = 500;
const MAX_SPAN_FILE_BYTES: u64 = 512 * 1024;
/// Administration read limits: logs and the audit chain.
const LOG_DIR: &str = "/var/log/harness";
/// System agents (S7): one socket + one health directory per role. The broker
/// probes each socket with a short timeout and reads the role's `health.json`.
const SYSTEM_SOCKET_DIR: &str = "/run/harness/system";
const SYSTEM_STATE_DIR: &str = "/var/lib/harness/system";
const SYSTEM_ROLES: [&str; 5] = ["stored", "logd", "guardd", "updated", "netd"];
const CONFIG_FILE: &str = "/etc/harness.toml";
const MAX_LOG_BYTES: u64 = 256 * 1024;
const DEFAULT_LOG_LINES: usize = 200;
const MAX_LOG_LINES: usize = 1000;
const DEFAULT_AUDIT_EVENTS: usize = 50;
const MAX_AUDIT_EVENTS: usize = 500;
/// OCI packages: one fixed directory, one trust key (harnessd picks the oci
/// key when present and falls back to the agent key).
const PACKAGE_DIR: &str = "/var/lib/harness/packages";
/// Direct tool calls: arguments are JSON for one call, never a payload.
const MAX_TOOL_ARGS_BYTES: usize = 4096;
const UI_UID: u32 = 60_043;
const UI_GID: u32 = 60_043;

#[repr(C)]
struct PeerCred {
    pid: libc::pid_t,
    uid: libc::uid_t,
    gid: libc::gid_t,
}
const SO_PEERCRED: libc::c_int = 17;

fn main() -> ExitCode {
    let socket = PathBuf::from(
        std::env::var("HARNESS_UI_BROKER_SOCKET").unwrap_or_else(|_| BROKER_SOCKET.to_string()),
    );
    if let Some(parent) = socket.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            eprintln!("harnessui-broker: create {}: {err}", parent.display());
            return ExitCode::FAILURE;
        }
    }
    let _ = fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("harnessui-broker: bind {}: {err}", socket.display());
            return ExitCode::FAILURE;
        }
    };
    let _ = fs::set_permissions(&socket, fs::Permissions::from_mode(0o660));
    set_owner(&socket, 0, UI_GID);
    if let Err(err) = write_token(UI_TOKEN) {
        eprintln!("harnessui-broker: token: {err}");
        return ExitCode::FAILURE;
    }
    println!("harnessui-broker: socket {}", socket.display());
    // Thread per connection: `agent.stream` holds its connection for the whole
    // model generation, and a single-threaded accept loop would stall the
    // read-only status/models calls the UI polls every second.
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                std::thread::spawn(move || handle_client(stream));
            }
            Err(err) => eprintln!("harnessui-broker: accept: {err}"),
        }
    }
    ExitCode::SUCCESS
}

fn write_token(path: &str) -> Result<(), String> {
    let path = Path::new(path);
    // Keep the existing per-boot token across a broker restart so an open UI
    // page stays authenticated. /run is cleared on boot, so this still yields
    // a fresh token for every OS boot.
    if let Ok(existing) = fs::read_to_string(path) {
        if !existing.trim().is_empty() {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))
                .map_err(|err| format!("chmod {}: {err}", path.display()))?;
            set_owner(path, UI_UID, UI_GID);
            return Ok(());
        }
    }
    let mut bytes = [0u8; 32];
    use std::io::Read;
    let mut urandom = fs::File::open("/dev/urandom").map_err(|err| err.to_string())?;
    urandom
        .read_exact(&mut bytes)
        .map_err(|err| err.to_string())?;
    let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    fs::write(path, format!("{token}\n"))
        .map_err(|err| format!("write {}: {err}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", path.display()))?;
    set_owner(path, UI_UID, UI_GID);
    Ok(())
}

fn set_owner(path: &Path, uid: u32, gid: u32) {
    if let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) {
        // SAFETY: chown on a valid NUL-terminated path.
        unsafe {
            libc::chown(c_path.as_ptr(), uid, gid);
        }
    }
}

fn handle_client(stream: UnixStream) {
    let peer_uid = peer_uid(&stream).unwrap_or(u32::MAX);
    if peer_uid != 0 && peer_uid != UI_UID {
        let _ = respond(
            stream,
            error(Value::Null, -32003, "peer is not harnessui/root"),
        );
        return;
    }
    let reader_stream = match stream.try_clone() {
        Ok(stream) => stream,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    if let Ok(request) = serde_json::from_str::<Value>(line.trim()) {
        if request.get("method").and_then(Value::as_str) == Some("agent.stream") {
            let _ = stream_agent(stream, &request);
            return;
        }
    }
    let response = handle_line(line.trim());
    let _ = respond(stream, response);
}

/// Resolve the agent RPC socket for a chat stream. No agent means the legacy
/// default compat socket; an explicit id must pass the same validation as the
/// registry and then maps to its own `/run/harness/agents/<id>.sock`.
fn agent_chat_socket(agent: Option<&str>) -> Result<PathBuf, String> {
    match agent {
        Some(id) if !id.is_empty() => {
            if !valid_id(id) {
                return Err(format!("invalid agent id '{id}'"));
            }
            Ok(Path::new(AGENTS_SOCKET_DIR).join(format!("{id}.sock")))
        }
        _ => Ok(PathBuf::from(AGENT_SOCKET)),
    }
}

fn stream_agent(mut client: UnixStream, request: &Value) -> std::io::Result<()> {
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let message = params.get("message").and_then(Value::as_str).unwrap_or("");
    let explicit_agent = params.get("agent").and_then(Value::as_str);
    let agent_id = match explicit_agent {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => default_agent_id().unwrap_or_else(|| "a-assistant".to_string()),
    };
    if !valid_id(&agent_id) {
        let _ = client.write_all(
            format!(
                "{}\n",
                json!({"event":"error","message":"invalid agent id"})
            )
            .as_bytes(),
        );
        let _ = client.flush();
        return Ok(());
    }
    let mut create_params = json!({"agent": agent_id});
    if let Some(session) = params.get("session").and_then(Value::as_str) {
        create_params["session"] = json!(session);
    }
    let session = match control_params(
        "session.create",
        create_params,
        std::time::Duration::from_secs(15),
    ) {
        Ok(value) => value,
        Err(err) => {
            let _ = client
                .write_all(format!("{}\n", json!({"event":"error","message":err})).as_bytes());
            let _ = client.flush();
            return Ok(());
        }
    };
    let session_id = session["session"].as_str().unwrap_or("");
    let model_profile = session["profile"].as_str().unwrap_or("");
    let model_source = session["source"].as_str().unwrap_or("agent_default");
    let mut payload = json!({
        "jsonrpc":"2.0",
        "id":1,
        "method":"chat_stream",
        "params":{
            "message":message,
            "session":session_id,
            "model":model_profile,
            "model_source":model_source,
        }
    });
    if let Some(access) = params.get("access").and_then(Value::as_str) {
        payload["params"]["access"] = json!(access);
    }
    let socket = match agent_chat_socket(Some(&agent_id)) {
        Ok(socket) => socket,
        Err(message) => {
            let _ = client
                .write_all(format!("{}\n", json!({"event":"error","message":message})).as_bytes());
            let _ = client.flush();
            return Ok(());
        }
    };
    let upstream = match UnixStream::connect(&socket) {
        Ok(upstream) => upstream,
        Err(err) => {
            let message = format!("agent unavailable: {err}");
            let _ = client
                .write_all(format!("{}\n", json!({"event":"error","message":message})).as_bytes());
            let _ = client.flush();
            return Ok(());
        }
    };
    let _ = upstream.set_read_timeout(Some(std::time::Duration::from_secs(3600)));
    let mut writer = upstream.try_clone()?;
    writer.write_all(format!("{payload}\n").as_bytes())?;
    writer.flush()?;
    let mut reader = BufReader::new(upstream);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(line.trim()) {
            Ok(value) => value,
            Err(err) => json!({"event":"error","message":format!("agent stream json: {err}")}),
        };
        client.write_all(format!("{value}\n").as_bytes())?;
        client.flush()?;
        if value.get("event").and_then(Value::as_str) == Some("final") {
            break;
        }
    }
    Ok(())
}

fn default_agent_id() -> Option<String> {
    control_params(
        "agent.default",
        json!({}),
        std::time::Duration::from_secs(5),
    )
    .ok()
    .and_then(|value| value["id"].as_str().map(ToString::to_string))
}

fn respond(mut stream: UnixStream, response: String) -> std::io::Result<()> {
    stream.write_all(response.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn handle_line(line: &str) -> String {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => return error(Value::Null, -32700, format!("parse error: {err}")),
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    match method {
        "ping" => ok(id, json!({"pong": true})),
        "harness.status" => forward(id, "status"),
        "harness.health" => forward(id, "health"),
        "agent.list" => forward(id, "agent.list"),
        "agent.catalog" => forward(id, "agent.catalog"),
        "memory.list" | "memory.show" | "memory.stats" | "memory.evict" => {
            match control_params(
                method,
                request.get("params").cloned().unwrap_or_else(|| json!({})),
                std::time::Duration::from_secs(10),
            ) {
                Ok(result) => ok(id, result),
                Err(err) => error(id, -32000, err),
            }
        }
        "agent.ui" => match control_params(
            "agent.ui",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.ui.tool" => match control_params(
            "agent.ui.tool",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(70),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.ui.validate" => match control_params(
            "agent.ui.validate",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.ui.action" => {
            let result = control_params(
                "agent.ui.action",
                request.get("params").cloned().unwrap_or_else(|| json!({})),
                std::time::Duration::from_secs(70),
            );
            if let Ok(value) = &result {
                if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
                    let _ = audit.append(
                        "ui",
                        "ui.action",
                        json!({
                            "action": value.get("action").and_then(Value::as_str).unwrap_or_default(),
                            "tool": value.get("tool").and_then(Value::as_str).unwrap_or_default(),
                        }),
                    );
                }
            }
            match result {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "agent.default" => forward(id, "agent.default"),
        "trace.recent" => match recent_spans(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "models.list" => match models() {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // The only mutating method: switch the OS-wide model profile. Root/UI
        // only (peer is checked in handle_client), the profile must exist in
        // the gateway config, and every call is audited.
        "model.use" => match model_use(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "model.thinking" => match model_thinking(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Add a local .gguf or a cloud/provider profile. The broker invokes
        // harnessctl as root; the browser never gets a shell. API keys travel
        // in a root-only temp file and are removed immediately.
        "model.add" => match model_add(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Edit an existing profile (cloud endpoint/model/key) or the local
        // llama parameters (file/ctx/threads/memory) in harness.toml.
        "model.update" => match model_update(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "model.local" => match model_local_update(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Local agent lifecycle. Every mutating method below is root-only by
        // the broker's own uid and is audited; harnessd re-validates the
        // request (signature, caps, quota) so the UI never bypasses policy.
        "agent.create" => agent_mutate(id, "agent.create", request.get("params")),
        "agent.promote" => agent_mutate(id, "agent.promote", request.get("params")),
        "agent.use" => agent_mutate(id, "agent.use", request.get("params")),
        "agent.spawn" => agent_mutate(id, "agent.spawn", request.get("params")),
        "agent.remove" => agent_mutate(id, "agent.remove", request.get("params")),
        "agent.settings" => match control_params(
            "agent.settings",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.update" => agent_mutate(id, "agent.update", request.get("params")),
        "agent.tools" => {
            match control_params("agent.tools", json!({}), std::time::Duration::from_secs(15)) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "tools.mcp" => match mcp_catalog() {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.template" => match control_params(
            "agent.template",
            json!({}),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.grants.spawn" => match control_params(
            "agent.grants.spawn",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.grants.spawn.revoke" => {
            agent_mutate(id, "agent.grants.spawn.revoke", request.get("params"))
        }
        // Restart one agent so it re-reads the system model. The id is
        // validated here; harnessd still decides what may be restarted.
        "agent.restart" => match agent_restart(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Stop one agent (closing its desktop window). harnessd still owns
        // lifecycle policy, but the UI action is a direct operator decision.
        "agent.stop" => match agent_stop(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Explicit operator decision for a pending tool approval. The browser
        // must present the session and state_digest from the approval event;
        // harnessd verifies them again and agentd consumes the pending entry.
        // `scope: "session"` turns the decision into a 24h grant for the exact
        // tool in this session (agentd validates grantability).
        "approvals.pending" => match approvals_pending(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "approval.decide" => match approval_decide(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Answer to a blocked `ask_user` question. The question itself came
        // from the agent; the reply is written by harnessd/agentd into the
        // session's question channel, never as a tool approval.
        "user.answer" => match user_answer(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Session grants: list is read-only, revoke is an explicit operator
        // action (same principal as approval.decide) and is audited.
        "grants.list" => match grants_list(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "grants.revoke" => match grants_revoke(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "shell.exec" => match shell_exec(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Per-agent model profile (personal setting). Empty profile clears the
        // override and returns the agent to the system active profile.
        "agent.model.set" | "agent.default_model.set" => {
            match agent_model_set(request.get("params")) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        // Root-owned session model selection. The chat UI changes only the
        // current session; the agent default lives in agent.model.set.
        "session.create" => match control_params(
            "session.create",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "session.model.get" => match control_params(
            "session.model.get",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "session.model.set" => match control_params(
            "session.model.set",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(15),
        ) {
            Ok(value) => {
                if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
                    let _ = audit.append(
                        "ui",
                        "ui.session_model",
                        json!({
                            "agent": value.get("agent").cloned().unwrap_or(Value::Null),
                            "session": value.get("session").cloned().unwrap_or(Value::Null),
                            "profile": value.get("profile").cloned().unwrap_or(Value::Null),
                        }),
                    );
                }
                ok(id, value)
            }
            Err(err) => error(id, -32000, err),
        },
        // Read-only transcript access: the chat history lives in
        // `<agents>/<id>/transcripts/<session>.jsonl` (root-owned state).
        "agent.sessions" => match agent_sessions(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "agent.transcript" => match agent_transcript(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Read-only administration surfaces: service logs, the audit chain and
        // the parsed harness.toml. Nothing here writes to the OS.
        "logs.list" => match logs() {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "logs.tail" => match log_tail(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "audit.tail" => match audit_tail(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "config.snapshot" => match config_snapshot() {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Read-only system agents panel (S7): probes the five role sockets with
        // a short timeout and merges harnessd's supervisor view. Mutating
        // `system.*` methods stay off the allowlist on purpose.
        "system.status" => match system_status() {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Package catalog: the installed manifests are read through the control
        // socket, the installable packages come from one fixed directory. The
        // signature check stays inside harnessd (`agent.install_oci`).
        "catalog.list" => match catalog_list() {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "catalog.install" => match catalog_install(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "catalog.rollback" => match catalog_rollback(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        "catalog.remove" => match catalog_remove(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // Composer access mode for the current conversation. The mode is
        // checked in agentd after the policy pipeline; Full only skips the
        // human approval gate, never a Deny.
        "agent.access" => match agent_rpc(
            "set_access",
            request.get("params").cloned().unwrap_or_else(|| json!({})),
            std::time::Duration::from_secs(5),
        ) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        // One direct tool call for the operator. Approval-gated tools are
        // refused by agentd: the UI never approves, it only shows the hint.
        "tool.call" => match tool_call(request.get("params")) {
            Ok(value) => ok(id, value),
            Err(err) => error(id, -32000, err),
        },
        other => error(id, -32601, format!("method not allowed: {other}")),
    }
}

/// Switch `/var/lib/harness/llm-active` to a configured gateway profile.
///
/// The file is written through a temp file + rename so a crash cannot leave a
/// half-written active profile, and the change is appended to the audit chain.
fn model_use(params: Option<&Value>) -> Result<Value, String> {
    let profile = params
        .and_then(|params| params.get("profile"))
        .and_then(Value::as_str)
        .ok_or_else(|| "model.use requires params.profile".to_string())?;
    if profile.is_empty()
        || profile.len() > 64
        || !profile.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
    {
        return Err(format!("invalid profile name '{profile}'"));
    }
    let effective = harnessos_llm_config::load(LLMGW_CONFIG)
        .map_err(|err| format!("load {LLMGW_CONFIG}: {err}"))?;
    let local_model = harnessos_llm_config::local_model_path();
    let Some(profile_value) = effective.profile(profile) else {
        return Err(format!("unknown profile '{profile}'"));
    };
    if !harnessos_llm_config::is_installed(profile_value, &local_model) {
        return Err(format!(
            "profile '{profile}' is not installed (model, key or egress missing)"
        ));
    }
    if harnessos_llm_config::profile_scope(profile_value) != "os" {
        return Err(format!(
            "profile '{profile}' is agent-scoped and cannot be the system model"
        ));
    }
    let active_file = effective.config["active_file"]
        .as_str()
        .unwrap_or("/var/lib/harness/llm-active");
    let previous = fs::read_to_string(active_file)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let temp = PathBuf::from(format!("{active_file}.tmp"));
    fs::write(&temp, format!("{profile}\n"))
        .map_err(|err| format!("write {}: {err}", temp.display()))?;
    fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", temp.display()))?;
    fs::rename(&temp, active_file).map_err(|err| format!("rename {}: {err}", temp.display()))?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.model_use",
            json!({"profile": profile, "previous": previous}),
        );
    }
    Ok(json!({"active": profile, "previous": previous}))
}

fn forward(id: Value, method: &str) -> String {
    match control(method) {
        Ok(result) => ok(id, result),
        Err(err) => error(id, -32000, err),
    }
}

/// Mutating agent lifecycle call. The broker is root, but the decision is
/// still harnessd's: it re-validates the manifest and the audit chain.
fn agent_mutate(id: Value, method: &str, params: Option<&Value>) -> String {
    let params = params.cloned().unwrap_or_else(|| json!({}));
    match control_params(method, params, std::time::Duration::from_secs(300)) {
        Ok(result) => {
            if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
                let target = result.get("id").and_then(Value::as_str).unwrap_or_default();
                let _ = audit.append(
                    "ui",
                    "ui.agent_mutation",
                    json!({"method": method, "id": target}),
                );
            }
            ok(id, result)
        }
        Err(err) => error(id, -32000, err),
    }
}

fn control(method: &str) -> Result<Value, String> {
    // Read-only control calls are polled by the UI every second. Keep their
    // deadline short so a busy/startup harnessd cannot block the status feed.
    control_params(method, json!({}), std::time::Duration::from_secs(3))
}

/// Read-only pending approval polling for the A2UI approval card.
fn approvals_pending(params: Option<&Value>) -> Result<Value, String> {
    let params = params.cloned().unwrap_or_else(|| json!({}));
    if let Some(session) = params.get("session").and_then(Value::as_str) {
        if !valid_session(session) {
            return Err(format!("invalid session id '{session}'"));
        }
    }
    if let Some(id) = params.get("id").and_then(Value::as_str) {
        if !valid_id(id) {
            return Err(format!("invalid agent id '{id}'"));
        }
    }
    control_params("agent.pending", params, std::time::Duration::from_secs(15))
}

/// Approve or deny a pending tool call for one session.
///
/// This is a root/UI-only path. The session and state digest come from the
/// approval event; harnessd/agentd still verify the digest and consume the
/// pending approval exactly once, and the decision is audited.
fn approval_decide(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "approval.decide requires params".to_string())?;
    let session = params
        .get("session")
        .and_then(Value::as_str)
        .ok_or_else(|| "approval.decide requires params.session".to_string())?;
    if !valid_session(session) {
        return Err(format!("invalid session id '{session}'"));
    }
    let allow = params
        .get("allow")
        .and_then(Value::as_bool)
        .ok_or_else(|| "approval.decide requires params.allow".to_string())?;
    let digest = params
        .get("state_digest")
        .and_then(Value::as_str)
        .ok_or_else(|| "approval.decide requires params.state_digest".to_string())?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid state_digest".to_string());
    }
    let scope = match params.get("scope").and_then(Value::as_str) {
        None => "once",
        Some("once") => "once",
        Some("session") => "session",
        Some(other) => return Err(format!("invalid approval scope '{other}' (once|session)")),
    };
    if scope == "session" && !allow {
        return Err("session scope requires a positive decision".to_string());
    }
    let agent = params.get("agent").and_then(Value::as_str);
    if let Some(id) = agent {
        if !valid_id(id) {
            return Err(format!("invalid agent id '{id}'"));
        }
    }
    let mut decide = json!({
        "session": session,
        "allow": allow,
        "state_digest": digest,
        "scope": scope,
    });
    if let Some(id) = agent {
        // harnessd's control API selects the agent socket with `id`; omit it
        // for the legacy default-agent path.
        decide["id"] = json!(id);
    }
    // The decision resumes the model run and may not reply until the next
    // approval or the final answer; wait without a timeout.
    let result = control_params_indefinite("agent.approve", decide)?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.approval",
            json!({"session": session, "agent": agent, "allow": allow, "state_digest": digest, "scope": scope}),
        );
    }
    Ok(result)
}

/// Deliver the operator's answer to a pending `ask_user`.
///
/// The answer is not an approval: it grants no capability and agentd records
/// it as `user.answer` in the session transcript. The UI supplies the session
/// from the question event; the agent id is optional and selects the default
/// agent when omitted (same convention as `approval.decide`).
fn user_answer(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "user.answer requires params".to_string())?;
    let session = params
        .get("session")
        .and_then(Value::as_str)
        .ok_or_else(|| "user.answer requires params.session".to_string())?;
    if !valid_session(session) {
        return Err(format!("invalid session id '{session}'"));
    }
    let answer = params
        .get("answer")
        .and_then(Value::as_str)
        .ok_or_else(|| "user.answer requires params.answer".to_string())?;
    let answer = answer.trim();
    if answer.is_empty() {
        return Err("answer must not be empty".to_string());
    }
    if answer.len() > 16_000 {
        return Err("answer is too long (max 16000 bytes)".to_string());
    }
    let agent = params.get("agent").and_then(Value::as_str);
    if let Some(id) = agent {
        if !valid_id(id) {
            return Err(format!("invalid agent id '{id}'"));
        }
    }
    let mut request = json!({"session": session, "answer": answer});
    if let Some(id) = agent {
        request["id"] = json!(id);
    }
    let result = control_params("agent.answer", request, std::time::Duration::from_secs(15))?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.user_answer",
            json!({
                "session": session,
                "agent": agent,
                "chars": answer.chars().count(),
            }),
        );
    }
    Ok(result)
}

fn valid_grant_tool(tool: &str) -> bool {
    !tool.is_empty()
        && tool.len() <= 64
        && tool.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'_' || byte == b'-'
        })
}

/// Read-only listing of session grants (optionally one session).
fn grants_list(params: Option<&Value>) -> Result<Value, String> {
    let session = params
        .and_then(|params| params.get("session"))
        .and_then(Value::as_str);
    if let Some(session) = session {
        if !valid_session(session) {
            return Err(format!("invalid session id '{session}'"));
        }
    }
    control_params(
        "agent.grants",
        json!({"session": session}),
        std::time::Duration::from_secs(15),
    )
}

/// Revoke one tool's grant or every grant of the session. Explicit operator
/// action, audited like approval.decide.
fn grants_revoke(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "grants.revoke requires params".to_string())?;
    let session = params
        .get("session")
        .and_then(Value::as_str)
        .ok_or_else(|| "grants.revoke requires params.session".to_string())?;
    if !valid_session(session) {
        return Err(format!("invalid session id '{session}'"));
    }
    let tool = params.get("tool").and_then(Value::as_str);
    if let Some(tool) = tool {
        if !valid_grant_tool(tool) {
            return Err(format!("invalid tool name '{tool}'"));
        }
    }
    let result = control_params(
        "agent.grants.revoke",
        json!({"session": session, "tool": tool}),
        std::time::Duration::from_secs(30),
    )?;
    let removed = result.get("removed").and_then(Value::as_u64).unwrap_or(0);
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.grant_revoke",
            json!({"session": session, "tool": tool, "removed": removed}),
        );
    }
    Ok(result)
}

fn model_add(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "model.add requires params".to_string())?;
    let kind = params
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("profile");
    if kind == "local" {
        let file = params
            .get("file")
            .and_then(Value::as_str)
            .ok_or_else(|| "local model requires params.file".to_string())?;
        if file.is_empty()
            || file.len() > 128
            || file.contains('/')
            || file.contains('\\')
            || !file.ends_with(".gguf")
            || file == "."
            || file == ".."
        {
            return Err("invalid local model file".to_string());
        }
        if is_embedding_model(file) {
            return Err(format!(
                "model file '{file}' is the embedding model managed by [memory] and cannot be selected for chat/system"
            ));
        }
        let path = Path::new(MODELS_DIR).join(file);
        if !path.is_file() {
            return Err(format!("model file not found: {}", path.display()));
        }
        let output = Command::new(HARNESSCTL)
            .args(["model", "use", file])
            .output()
            .map_err(|err| format!("cannot run harnessctl: {err}"))?;
        if !output.status.success() {
            return Err(format!(
                "model activation failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        audit_model_add("local", file, false);
        return Ok(json!({"ok": true, "kind": "local", "file": file, "output": text}));
    }
    if kind == "dmr" {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "DMR model requires params.name".to_string())?;
        if !valid_profile_name(name) || name == "local" {
            return Err(format!("invalid profile name '{name}'"));
        }
        let base_url = params
            .get("base_url")
            .or_else(|| params.get("url"))
            .and_then(Value::as_str)
            .ok_or_else(|| "DMR model requires params.base_url".to_string())?;
        if !(base_url.starts_with("https://") || base_url.starts_with("http://"))
            || base_url.len() > 512
        {
            return Err("DMR url must be http(s) and shorter than 512 bytes".to_string());
        }
        let model = params
            .get("model")
            .and_then(Value::as_str)
            .ok_or_else(|| "DMR model requires params.model".to_string())?;
        if model.is_empty()
            || model.len() > 200
            || !model
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':'))
        {
            return Err("invalid DMR model id".to_string());
        }
        let provider = params
            .get("provider")
            .and_then(Value::as_str)
            .map(harnessos_llm_config::sanitize_provider)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "Docker Model Runner".to_string());
        let use_it = params.get("use").and_then(Value::as_bool).unwrap_or(false);
        let mut command = Command::new(HARNESSCTL);
        command.args([
            "llm",
            "add-profile",
            name,
            "--protocol",
            "dmr",
            "--provider",
            &provider,
            "--base-url",
            base_url,
            "--model",
            model,
        ]);
        if use_it {
            command.arg("--use");
        }
        let output = command
            .output()
            .map_err(|err| format!("cannot run harnessctl: {err}"))?;
        if !output.status.success() {
            return Err(format!(
                "DMR profile failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        audit_model_add("dmr", name, false);
        return Ok(json!({
            "ok": true,
            "kind": "dmr",
            "name": name,
            "model": model,
            "url": base_url,
            "used": use_it,
            "output": String::from_utf8_lossy(&output.stdout).trim()
        }));
    }

    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "profile requires params.name".to_string())?;
    if name.is_empty()
        || name.len() > 64
        || name == "local"
        || !name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
    {
        return Err(format!("invalid profile name '{name}'"));
    }
    let protocol = params
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("openai");
    if !matches!(protocol, "openai" | "anthropic" | "gemini") {
        return Err(format!("unsupported protocol '{protocol}'"));
    }
    let base_url = params
        .get("base_url")
        .and_then(Value::as_str)
        .ok_or_else(|| "profile requires params.base_url".to_string())?;
    if !(base_url.starts_with("https://") || base_url.starts_with("http://"))
        || base_url.len() > 512
    {
        return Err("base_url must be http(s) and shorter than 512 bytes".to_string());
    }
    let model = params
        .get("model")
        .and_then(Value::as_str)
        .ok_or_else(|| "profile requires params.model".to_string())?;
    if model.is_empty() || model.len() > 200 {
        return Err("invalid model name".to_string());
    }
    let provider = params
        .get("provider")
        .and_then(Value::as_str)
        .map(harnessos_llm_config::sanitize_provider);
    let egress = params
        .get("egress")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let use_it = params.get("use").and_then(Value::as_bool).unwrap_or(false);
    let api_key = params
        .get("api_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if api_key.len() > 8192 {
        return Err("api_key is too long".to_string());
    }

    let key_path = if !api_key.is_empty() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = PathBuf::from("/run/harness").join(format!("ui-model-key-{stamp}"));
        fs::write(&path, api_key).map_err(|err| format!("cannot write key file: {err}"))?;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        Some(path)
    } else {
        None
    };

    let mut command = Command::new(HARNESSCTL);
    command.args([
        "llm",
        "add-profile",
        name,
        "--protocol",
        protocol,
        "--base-url",
        base_url,
        "--model",
        model,
    ]);
    if let Some(provider) = provider.as_deref() {
        command.args(["--provider", provider]);
    }
    if egress {
        command.arg("--egress");
    }
    if use_it {
        command.arg("--use");
    }
    if let Some(key_path) = key_path.as_ref() {
        command.arg("--key-file").arg(key_path);
    }
    let output = command.output();
    if let Some(key_path) = key_path.as_ref() {
        let _ = fs::remove_file(key_path);
    }
    let output = output.map_err(|err| format!("cannot run harnessctl: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "model profile failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    audit_model_add("profile", name, egress);
    Ok(json!({
        "ok": true,
        "kind": "profile",
        "name": name,
        "protocol": protocol,
        "egress": egress,
        "used": use_it,
        "output": String::from_utf8_lossy(&output.stdout).trim()
    }))
}

fn audit_model_add(kind: &str, name: &str, egress: bool) {
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.model_add",
            json!({"kind": kind, "name": name, "egress": egress}),
        );
    }
}

fn valid_profile_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "local"
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Edit a cloud/custom profile through `harnessctl llm set-profile`.
///
/// Key material never enters the config: it is written to a root-only temp file,
/// handed to `llm set-key`, and removed. `set-key` runs before `set-profile`
/// because the latter restarts llmgw and makes it re-read the profile + key.
fn model_update(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "model.update requires params".to_string())?;
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "model.update requires params.name".to_string())?;
    if !valid_profile_name(name) {
        return Err(format!("invalid profile name '{name}'"));
    }
    let api_key = params
        .get("api_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if api_key.len() > 8192 {
        return Err("api_key is too long".to_string());
    }
    let key_updated = !api_key.is_empty();
    if key_updated {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let key_path = PathBuf::from("/run/harness").join(format!("ui-model-key-{stamp}"));
        fs::write(&key_path, api_key).map_err(|err| format!("cannot write key file: {err}"))?;
        let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
        let output = Command::new(HARNESSCTL)
            .args(["llm", "set-key", name])
            .arg(&key_path)
            .output();
        let _ = fs::remove_file(&key_path);
        let output = output.map_err(|err| format!("cannot run harnessctl: {err}"))?;
        if !output.status.success() {
            return Err(format!(
                "key update failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
    }

    let mut command = Command::new(HARNESSCTL);
    command.args(["llm", "set-profile", name]);
    for (flag, field) in [
        ("--provider", "provider"),
        ("--protocol", "protocol"),
        ("--base-url", "base_url"),
        ("--model", "model"),
    ] {
        if let Some(value) = params.get(field).and_then(Value::as_str) {
            command.arg(flag).arg(value);
        }
    }
    for (flag, field, low, high) in [
        ("--timeout", "timeout_s", 1u64, 600u64),
        ("--retries", "retries", 0u64, 5u64),
    ] {
        if let Some(value) = params.get(field).and_then(Value::as_u64) {
            if value < low || value > high {
                return Err(format!("{field} must be {low}..={high}"));
            }
            command.arg(flag).arg(value.to_string());
        }
    }
    if let Some(value) = params.get("thinking").and_then(Value::as_str) {
        if !matches!(value, "default" | "enabled" | "disabled") {
            return Err("thinking must be default|enabled|disabled".to_string());
        }
        command.arg("--thinking").arg(value);
    }
    if let Some(egress) = params.get("egress").and_then(Value::as_bool) {
        command.arg(if egress { "--egress" } else { "--no-egress" });
    }
    if let Some(options) = params.get("options") {
        if options.is_null() {
            command.arg("--clear-options");
        } else if options.is_object() {
            command.arg("--options").arg(options.to_string());
        } else {
            return Err("options must be a JSON object or null".to_string());
        }
    }
    let output = command
        .output()
        .map_err(|err| format!("cannot run harnessctl: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "profile update failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.model_update",
            json!({"profile": name, "key_updated": key_updated}),
        );
    }
    Ok(json!({"ok": true, "name": name, "key_updated": key_updated}))
}

/// Edit the local llama parameters in harness.toml through `harnessctl model set`.
fn model_local_update(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "model.local requires params".to_string())?;
    let external = params.get("external").and_then(Value::as_bool);
    let file = params
        .get("file")
        .and_then(Value::as_str)
        .filter(|file| !file.is_empty());
    if let Some(file) = file {
        if file.len() > 128 || file.contains('/') || file.contains('\\') || !file.ends_with(".gguf")
        {
            return Err("invalid local model file".to_string());
        }
        if is_embedding_model(file) {
            return Err(format!(
                "model file '{file}' is the embedding model managed by [memory] and cannot be selected for chat/system"
            ));
        }
        let path = Path::new(MODELS_DIR).join(file);
        if !path.is_file() {
            return Err(format!("model file not found: {}", path.display()));
        }
    } else if external != Some(true) {
        return Err("model.local requires params.file".to_string());
    }
    let local_url = params
        .get("local_url")
        .and_then(Value::as_str)
        .map(harnessos_config::normalize_local_url)
        .transpose()?;
    let ctx = params
        .get("ctx")
        .and_then(Value::as_u64)
        .ok_or_else(|| "model.local requires params.ctx".to_string())?;
    let threads = params
        .get("threads")
        .and_then(Value::as_u64)
        .ok_or_else(|| "model.local requires params.threads".to_string())?;
    let mem_mb = params
        .get("mem_mb")
        .and_then(Value::as_u64)
        .ok_or_else(|| "model.local requires params.mem_mb".to_string())?;
    if !(512..=32768).contains(&ctx) {
        return Err("ctx must be 512..=32768".to_string());
    }
    if !(1..=64).contains(&threads) {
        return Err("threads must be 1..=64".to_string());
    }
    if !(256..=16384).contains(&mem_mb) {
        return Err("mem_mb must be 256..=16384".to_string());
    }
    let mut args = vec![
        "model".to_string(),
        "set".to_string(),
        "--ctx".to_string(),
        ctx.to_string(),
        "--threads".to_string(),
        threads.to_string(),
        "--mem-mb".to_string(),
        mem_mb.to_string(),
    ];
    if let Some(file) = file {
        args.push("--file".to_string());
        args.push(file.to_string());
    }
    if let Some(url) = local_url.as_deref() {
        args.push("--local-url".to_string());
        args.push(url.to_string());
    }
    if let Some(external) = external {
        args.push(if external { "--external" } else { "--managed" }.to_string());
    }
    for (field, flag) in [
        ("batch_size", "--batch-size"),
        ("ubatch_size", "--ubatch-size"),
        ("parallel", "--parallel"),
        ("threads_batch", "--threads-batch"),
        ("seed", "--seed"),
        ("temperature", "--temperature"),
        ("top_p", "--top-p"),
        ("top_k", "--top-k"),
        ("repeat_penalty", "--repeat-penalty"),
        ("repeat_last_n", "--repeat-last-n"),
    ] {
        if let Some(value) = params.get(field) {
            if !value.is_number() {
                return Err(format!("{field} must be a number"));
            }
            args.push(flag.to_string());
            args.push(value.to_string());
        }
    }
    for (field, flag) in [("flash_attn", "--flash-attn"), ("load_mode", "--load-mode")] {
        if let Some(value) = params.get(field) {
            let text = value
                .as_str()
                .ok_or_else(|| format!("{field} must be a string"))?;
            args.push(flag.to_string());
            args.push(text.to_string());
        }
    }
    let thinking = params.get("thinking").map(|value| {
        value
            .as_bool()
            .ok_or_else(|| "thinking must be a boolean".to_string())
    });
    let thinking = match thinking {
        Some(Ok(value)) => Some(value),
        Some(Err(err)) => return Err(err),
        None => None,
    };
    let output = Command::new(HARNESSCTL)
        .args(&args)
        .output()
        .map_err(|err| format!("cannot run harnessctl: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "local model update failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if let Some(enabled) = thinking {
        set_local_model_thinking(enabled)?;
    }
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let mut event = json!({"file": file, "ctx": ctx, "threads": threads, "mem_mb": mem_mb});
        for field in [
            "batch_size",
            "ubatch_size",
            "parallel",
            "threads_batch",
            "flash_attn",
            "load_mode",
            "seed",
            "temperature",
            "top_p",
            "top_k",
            "repeat_penalty",
            "repeat_last_n",
            "thinking",
        ] {
            if let Some(value) = params.get(field) {
                event[field] = value.clone();
            }
        }
        let _ = audit.append("ui", "ui.model_local", event);
    }
    Ok(json!({
        "ok": true,
        "file": file,
        "ctx": ctx,
        "threads": threads,
        "mem_mb": mem_mb,
        "local_url": local_url,
        "external": external,
        "thinking": thinking,
    }))
}

/// Update only the local llama.cpp thinking flag. The global model switch
/// (`llm use --thinking`) intentionally updates all OpenAI-compatible cloud
/// profiles; editing the local model must not mutate those profiles.
fn set_local_model_thinking(enabled: bool) -> Result<Value, String> {
    let output = Command::new(HARNESSCTL)
        .args([
            "llm",
            "set-local-thinking",
            if enabled { "enabled" } else { "disabled" },
        ])
        .output()
        .map_err(|err| format!("cannot run harnessctl: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "local thinking update failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(json!({"ok": true, "thinking": enabled}))
}

fn set_model_thinking(enabled: bool) -> Result<Value, String> {
    let flag = if enabled {
        "--thinking"
    } else {
        "--no-thinking"
    };
    let output = Command::new(HARNESSCTL)
        .args(["llm", "use", flag])
        .output()
        .map_err(|err| format!("cannot run harnessctl: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "thinking switch failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append("ui", "ui.model_thinking", json!({"enabled": enabled}));
    }
    Ok(json!({
        "ok": true,
        "thinking": enabled,
        "output": String::from_utf8_lossy(&output.stdout).trim()
    }))
}

fn model_thinking(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "model.thinking requires params".to_string())?;
    let enabled = params
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(|| "model.thinking requires params.enabled".to_string())?;
    set_model_thinking(enabled)
}

/// Restart a single agent through the control socket (the agent re-reads the
/// system model profile at launch).
fn agent_restart(params: Option<&Value>) -> Result<Value, String> {
    let id = params
        .and_then(|params| params.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "agent.restart requires params.id".to_string())?;
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(format!("invalid agent id '{id}'"));
    }
    // A restart kills and relaunches the agent; allow more than the read path.
    let result = control_params(
        "agent.restart",
        json!({"id": id}),
        std::time::Duration::from_secs(60),
    )?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append("ui", "ui.agent_restart", json!({"id": id}));
    }
    Ok(result)
}

/// Stop one agent through the control socket.
fn agent_stop(params: Option<&Value>) -> Result<Value, String> {
    let id = params
        .and_then(|params| params.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "agent.stop requires params.id".to_string())?;
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(format!("invalid agent id '{id}'"));
    }
    let result = control_params(
        "agent.stop",
        json!({"id": id}),
        std::time::Duration::from_secs(30),
    )?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append("ui", "ui.agent_stop", json!({"id": id}));
    }
    Ok(result)
}

/// Change the default model of one agent. The value lives in root-owned
/// agent settings and applies to new sessions; existing sessions keep their own
/// selection. Validation of installed/egress-safe profiles is done by harnessd.
fn agent_model_set(params: Option<&Value>) -> Result<Value, String> {
    let id = params
        .and_then(|params| params.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "agent.model.set requires params.id".to_string())?;
    if !valid_id(id) {
        return Err(format!("invalid agent id '{id}'"));
    }
    let profile = params
        .and_then(|params| params.get("profile"))
        .and_then(Value::as_str)
        .ok_or_else(|| "agent.model.set requires params.profile".to_string())?;
    let profile = profile.trim();
    if profile.is_empty()
        || profile.len() > 64
        || !profile.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
    {
        return Err(format!("invalid profile name '{profile}'"));
    }
    let result = control_params(
        "agent.default_model.set",
        json!({"id": id, "profile": profile}),
        std::time::Duration::from_secs(15),
    )?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.agent_model",
            json!({
                "id": id,
                "profile": profile,
                "previous": result.get("previous").cloned().unwrap_or(Value::Null),
            }),
        );
    }
    Ok(result)
}

/// Validate an agent id the same way the registry does (`a-assistant`).
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn agent_dir(params: Option<&Value>) -> Result<(String, PathBuf), String> {
    let id = params
        .and_then(|params| params.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "agent id required".to_string())?;
    if !valid_id(id) {
        return Err(format!("invalid agent id '{id}'"));
    }
    Ok((id.to_string(), Path::new(AGENTS_DIR).join(id)))
}

fn valid_session(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= 64
        && session
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// List the transcripts of one agent, newest first.
///
/// Only the head of each file is read (for a short preview/title), never the
/// whole transcript, so a long history cannot stall the broker.
fn agent_sessions(params: Option<&Value>) -> Result<Value, String> {
    let (id, dir) = agent_dir(params)?;
    let root = dir.join("transcripts");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({"id": id, "sessions": []}));
        }
        Err(err) => return Err(format!("read {}: {err}", root.display())),
    };
    let mut sessions: Vec<Value> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(session) = name.strip_suffix(".jsonl") else {
            continue;
        };
        if !valid_session(session) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let updated_ms = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|delta| delta.as_millis() as u64)
            .unwrap_or(0);
        let (preview, events) = transcript_head(&path);
        sessions.push(json!({
            "session": session,
            "events": events,
            "bytes": meta.len(),
            "updated_ms": updated_ms,
            "preview": preview,
        }));
    }
    sessions.sort_by(|left, right| {
        right["updated_ms"]
            .as_u64()
            .cmp(&left["updated_ms"].as_u64())
    });
    sessions.truncate(MAX_SESSIONS);
    Ok(json!({"id": id, "sessions": sessions}))
}

/// First user message of a transcript plus the number of lines seen so far.
fn transcript_head(path: &Path) -> (String, u64) {
    let Ok(file) = fs::File::open(path) else {
        return (String::new(), 0);
    };
    let reader = BufReader::new(file);
    let mut preview = String::new();
    let mut events = 0u64;
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // A torn tail after a power loss is not a complete JSON object.
        if !(trimmed.starts_with('{') && trimmed.ends_with('}')) {
            continue;
        }
        events += 1;
        if preview.is_empty() {
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                if value.get("type").and_then(Value::as_str) == Some("user.message") {
                    preview = normalize_preview(value["data"]["content"].as_str().unwrap_or(""));
                }
            }
        }
        if events >= 10_000 {
            break;
        }
    }
    (preview, events)
}

/// One-line, whitespace-collapsed preview for the session rail.
fn normalize_preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(160).collect()
}

/// Last events of one transcript. Torn or invalid lines are skipped: the log
/// is append-only and a power loss can truncate the tail.
fn agent_transcript(params: Option<&Value>) -> Result<Value, String> {
    let (id, dir) = agent_dir(params)?;
    let session = params
        .and_then(|params| params.get("session"))
        .and_then(Value::as_str)
        .ok_or_else(|| "agent.transcript requires params.session".to_string())?;
    if !valid_session(session) {
        return Err(format!("invalid session id '{session}'"));
    }
    let limit = params
        .and_then(|params| params.get("limit"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(DEFAULT_EVENTS)
        .clamp(1, MAX_EVENTS);
    let path = dir.join("transcripts").join(format!("{session}.jsonl"));
    let (tail, total, truncated) = read_transcript_tail(&path, limit)?;
    Ok(json!({
        "id": id,
        "session": session,
        "events": tail,
        "bytes": total,
        "truncated": truncated,
    }))
}

/// Read at most `limit` trailing events from a transcript file.
///
/// Torn or invalid lines are skipped: the log is append-only and a power loss
/// can truncate the tail. Files larger than `MAX_TRANSCRIPT_BYTES` are read
/// from the end so a long history cannot exhaust the broker's memory.
fn read_transcript_tail(path: &Path, limit: usize) -> Result<(Vec<Value>, u64, bool), String> {
    let mut file = fs::File::open(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let total = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let truncated = total > MAX_TRANSCRIPT_BYTES;
    if truncated {
        use std::io::{Seek, SeekFrom};
        file.seek(SeekFrom::Start(total - MAX_TRANSCRIPT_BYTES))
            .map_err(|err| format!("seek {}: {err}", path.display()))?;
    }
    let mut events: Vec<Value> = Vec::new();
    // The first line of a tail read starts mid-record and must be dropped.
    let mut skip_partial = truncated;
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        if skip_partial {
            skip_partial = false;
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            events.push(value);
        }
    }
    let dropped = events.len().saturating_sub(limit);
    let tail: Vec<Value> = events.split_off(dropped);
    Ok((tail, total, truncated || dropped > 0))
}

fn control_params(
    method: &str,
    params: Value,
    timeout: std::time::Duration,
) -> Result<Value, String> {
    control_params_with_timeout(method, params, Some(timeout))
}

fn control_params_indefinite(method: &str, params: Value) -> Result<Value, String> {
    control_params_with_timeout(method, params, None)
}

fn control_params_with_timeout(
    method: &str,
    params: Value,
    timeout: Option<std::time::Duration>,
) -> Result<Value, String> {
    let stream =
        UnixStream::connect(CONTROL_SOCKET).map_err(|err| format!("control unavailable: {err}"))?;
    if let Some(timeout) = timeout {
        let _ = stream.set_read_timeout(Some(timeout));
    }
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write control: {err}"))?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read control: {err}"))?;
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("control json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("control error: {error}"));
    }
    Ok(response["result"].clone())
}

/// Execute one command in the UI's persistent, sandboxed PTY shell.
///
/// This deliberately does not reuse the agent approval queue: the System
/// console is an explicit operator action. It still runs through toold's
/// `/work` workspace sandbox (uid, Landlock, no network) rather than a root
/// shell, and the broker requires the authenticated UI peer.
fn shell_exec(params: Option<&Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "shell.exec requires params".to_string())?;
    let command = params
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "shell.exec requires params.command".to_string())?;
    if command.trim().is_empty() {
        return Err("command must not be empty".to_string());
    }
    if command.len() > 16_000 {
        return Err("command is too long".to_string());
    }
    let response = match toold_call(
        "tools/call",
        json!({
            "session": "ui-console",
            "name": "bash",
            "arguments": {"command": command, "persistent": true},
        }),
    ) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("harnessui-broker: shell.exec: {err}");
            return Err(err);
        }
    };
    let text = response["content"]
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .ok_or_else(|| "toold returned no shell output".to_string())?;
    Ok(json!({"output": text}))
}

/// Installed MCP servers and their tools, discovered through toold. The
/// response is grouped by server and never includes non-MCP tools.
fn mcp_catalog() -> Result<Value, String> {
    let value = toold_call("tools/list", json!({}))?;
    Ok(group_mcp_catalog(&value))
}

fn group_mcp_catalog(value: &Value) -> Value {
    let mut servers: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    if let Some(tools) = value.get("tools").and_then(Value::as_array) {
        for tool in tools {
            let Some(name) = tool.get("name").and_then(Value::as_str) else {
                continue;
            };
            if !name.starts_with("mcp.") {
                continue;
            }
            let rest = &name["mcp.".len()..];
            let server = tool
                .get("mcp_server")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .or_else(|| rest.split_once('.').map(|(server, _)| server.to_string()))
                .unwrap_or_default();
            if server.is_empty() {
                continue;
            }
            let tool_name = tool
                .get("mcp_tool")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .or_else(|| rest.split_once('.').map(|(_, tool)| tool.to_string()))
                .unwrap_or_default();
            servers.entry(server).or_default().push(json!({
                "name": name,
                "tool": tool_name,
                "description": tool.get("description").cloned().unwrap_or(Value::Null),
                "requires_approval": tool
                    .get("requires_approval")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            }));
        }
    }
    let servers: Vec<Value> = servers
        .into_iter()
        .map(|(name, mut tools)| {
            tools.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            json!({"name": name, "tools": tools})
        })
        .collect();
    json!({"servers": servers})
}

fn toold_call(method: &str, params: Value) -> Result<Value, String> {
    let stream =
        UnixStream::connect(TOOLD_SOCKET).map_err(|err| format!("toold unavailable: {err}"))?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(35)));
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write toold: {err}"))?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read toold: {err}"))?;
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("toold json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("toold error: {error}"));
    }
    Ok(response["result"].clone())
}

/// Read-only log browser: only plain names inside `/var/log/harness`.
fn valid_log_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-' || byte == b'_'
        })
}

fn logs() -> Result<Value, String> {
    let entries = match fs::read_dir(LOG_DIR) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({"logs": []}));
        }
        Err(err) => return Err(format!("read {LOG_DIR}: {err}")),
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !valid_log_name(&name) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let updated_ms = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|delta| delta.as_millis() as u64)
            .unwrap_or(0);
        items.push(json!({
            "name": name,
            "bytes": meta.len(),
            "updated_ms": updated_ms,
        }));
    }
    items.sort_by(|left, right| {
        right["updated_ms"]
            .as_u64()
            .cmp(&left["updated_ms"].as_u64())
    });
    Ok(json!({"logs": items}))
}

/// Tail of one log file: the last `lines` lines of the last 256 KiB.
fn log_tail(params: Option<&Value>) -> Result<Value, String> {
    let name = params
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str)
        .ok_or_else(|| "logs.tail requires params.name".to_string())?;
    if !valid_log_name(name) {
        return Err(format!("invalid log name '{name}'"));
    }
    let lines = params
        .and_then(|params| params.get("lines"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(DEFAULT_LOG_LINES)
        .clamp(1, MAX_LOG_LINES);
    let path = Path::new(LOG_DIR).join(name);
    let (text, truncated) = read_text_tail(&path, MAX_LOG_BYTES)?;
    let tail: Vec<&str> = text.lines().rev().take(lines).collect();
    let body: Vec<&str> = tail.into_iter().rev().collect();
    Ok(json!({
        "name": name,
        "lines": body.join("\n"),
        "truncated": truncated || body.len() < text.lines().count(),
    }))
}

/// Last bytes of a text file. The first line is dropped when the file was read
/// from the middle, so a torn line never shows up as a broken entry.
fn read_text_tail(path: &Path, max_bytes: u64) -> Result<(String, bool), String> {
    let mut file = fs::File::open(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let truncated = len > max_bytes;
    if truncated {
        use std::io::{Seek, SeekFrom};
        file.seek(SeekFrom::Start(len - max_bytes))
            .map_err(|err| format!("seek {}: {err}", path.display()))?;
    }
    let mut text = String::new();
    use std::io::Read;
    file.read_to_string(&mut text)
        .map_err(|err| format!("read {}: {err}", path.display()))?;
    if truncated {
        if let Some(index) = text.find('\n') {
            text = text[(index + 1)..].to_string();
        }
    }
    Ok((text, truncated))
}

/// Audit chain: verification report plus the last events. Values that look like
/// credentials are stripped even though the audit is root-owned.
fn audit_tail(params: Option<&Value>) -> Result<Value, String> {
    let path = Path::new(AUDIT_LOG);
    let limit = params
        .and_then(|params| params.get("lines"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(DEFAULT_AUDIT_EVENTS)
        .clamp(1, MAX_AUDIT_EVENTS);
    let report = harnessos_audit::verify(path)?;
    let events = harnessos_audit::read_events(path).unwrap_or_default();
    let dropped = events.len().saturating_sub(limit);
    let tail: Vec<Value> = events
        .into_iter()
        .skip(dropped)
        .map(strip_secrets)
        .collect();
    Ok(json!({
        "ok": report.ok,
        "events": report.events,
        "error": report.error,
        "tail": tail,
        "truncated": dropped > 0,
    }))
}

fn strip_secrets(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, item) in map {
                let lower = key.to_ascii_lowercase();
                if lower.contains("secret")
                    || lower.contains("password")
                    || lower.contains("authorization")
                    || lower.contains("token")
                    || lower.ends_with("_key")
                {
                    out.insert(key, json!("<redacted>"));
                } else {
                    out.insert(key, strip_secrets(item));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(strip_secrets).collect()),
        other => other,
    }
}

/// Parsed `/etc/harness.toml`: the policy knobs an operator needs to see.
fn config_snapshot() -> Result<Value, String> {
    let text =
        fs::read_to_string(CONFIG_FILE).map_err(|err| format!("read {CONFIG_FILE}: {err}"))?;
    let config = harnessos_config::parse(&text)?;
    Ok(json!({
        "source": CONFIG_FILE,
        "hostname": config.hostname,
        "autonomy": config.autonomy,
        "console": config.console,
        "default_agent": config.default_agent,
        "watchdog_s": config.watchdog_s,
        "model": {
            "name": config.model.name,
            "path": config.model.path,
            "ctx": config.model.ctx,
            "threads": config.model.threads,
            "mem_budget_mb": config.model.mem_budget_mb,
            "batch_size": config.model.batch_size,
            "ubatch_size": config.model.ubatch_size,
            "parallel": config.model.parallel,
            "threads_batch": config.model.threads_batch,
            "flash_attn": config.model.flash_attn,
            "load_mode": config.model.load_mode,
            "seed": config.model.seed,
            "temperature": config.model.temperature,
            "top_p": config.model.top_p,
            "top_k": config.model.top_k,
            "repeat_penalty": config.model.repeat_penalty,
            "repeat_last_n": config.model.repeat_last_n,
        },
        "agent": {
            "max_steps": config.agent.max_steps,
            "max_tool_calls": config.agent.max_tool_calls,
            "session_ttl_s": config.agent.session_ttl_s,
            "context_policy": config.agent.context_policy,
        },
        "budget": {
            "tokens_in": config.budget.tokens_in,
            "tokens_out": config.budget.tokens_out,
            "wall_ms": config.budget.wall_ms,
            "cpu_ms": config.budget.cpu_ms,
            "tool_calls": config.budget.tool_calls,
        },
        "tools_enabled": config.tools_enabled,
        "require_approval": config.require_approval,
        "deny_paths": config.deny_paths,
        "allow_net": config.allow_net,
    }))
}

/// Package catalog: installed manifests, packages available for install and
/// the trust key in use. Installing never accepts an arbitrary path — only a
/// plain file name inside `PACKAGE_DIR`, and harnessd verifies the signature.
fn catalog_list() -> Result<Value, String> {
    control("app.list")
}

fn valid_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.starts_with('.')
        && name.ends_with(".oci")
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-' || byte == b'_'
        })
}

/// Install or update one package from `PACKAGE_DIR`. The signature is checked
/// by `harnessd` (`agent.install_oci` → `harnessos_oci::verify`).
fn catalog_install(params: Option<&Value>) -> Result<Value, String> {
    let name = params
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str)
        .ok_or_else(|| "catalog.install requires params.name".to_string())?;
    if !valid_package_name(name) {
        return Err(format!("invalid package name '{name}'"));
    }
    let mode = params
        .and_then(|params| params.get("mode"))
        .and_then(Value::as_str)
        .unwrap_or("install");
    let method = match mode {
        "install" => "app.install",
        "update" => "app.update",
        other => return Err(format!("unknown install mode '{other}'")),
    };
    let path = Path::new(PACKAGE_DIR).join(name);
    if !path.is_dir() {
        return Err(format!("package '{name}' is not in {PACKAGE_DIR}"));
    }
    // Verification and extraction of an image can take a while.
    let result = control_params(
        method,
        json!({"name": name}),
        std::time::Duration::from_secs(120),
    )?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.catalog_install",
            json!({"name": name, "mode": mode}),
        );
    }
    Ok(result)
}

fn catalog_remove(params: Option<&Value>) -> Result<Value, String> {
    let id = params
        .and_then(|params| params.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "catalog.remove requires params.id".to_string())?;
    if !valid_id(id) {
        return Err(format!("invalid agent id '{id}'"));
    }
    let result = control_params(
        "app.remove",
        json!({"id": id}),
        std::time::Duration::from_secs(120),
    )?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append("ui", "ui.catalog_remove", json!({"id": id}));
    }
    Ok(result)
}

fn catalog_rollback(params: Option<&Value>) -> Result<Value, String> {
    let id = params
        .and_then(|params| params.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "catalog.rollback requires params.id".to_string())?;
    if !valid_id(id) {
        return Err(format!("invalid agent id '{id}'"));
    }
    let result = control_params(
        "app.rollback",
        json!({"id": id}),
        std::time::Duration::from_secs(120),
    )?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append("ui", "ui.catalog_rollback", json!({"id": id}));
    }
    Ok(result)
}

/// One direct tool call through `agentd`. The broker only checks the shape of
/// the request: agentd decides whether the tool is enabled, and refuses
/// approval-gated tools because it has no approver on this path.
fn tool_call(params: Option<&Value>) -> Result<Value, String> {
    let session = params
        .and_then(|params| params.get("session"))
        .and_then(Value::as_str)
        .ok_or_else(|| "tool.call requires params.session".to_string())?;
    if !valid_session(session) {
        return Err(format!("invalid session id '{session}'"));
    }
    let tool = params
        .and_then(|params| params.get("tool"))
        .and_then(Value::as_str)
        .ok_or_else(|| "tool.call requires params.tool".to_string())?;
    if tool.is_empty()
        || tool.len() > 64
        || !tool.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-' || byte == b'_'
        })
    {
        return Err(format!("invalid tool name '{tool}'"));
    }
    let arguments = params
        .and_then(|params| params.get("arguments"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return Err("tool.call requires params.arguments to be an object".to_string());
    }
    if arguments.to_string().len() > MAX_TOOL_ARGS_BYTES {
        return Err("tool arguments are too large".to_string());
    }
    let result = agent_rpc(
        "call_tool",
        json!({"session": session, "tool": tool, "arguments": arguments}),
        std::time::Duration::from_secs(60),
    )?;
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new(AUDIT_LOG)) {
        let _ = audit.append(
            "ui",
            "ui.tool_call",
            json!({"session": session, "tool": tool, "status": result["status"]}),
        );
    }
    Ok(result)
}

/// Single request/response exchange with `agentd` (no streaming).
fn agent_rpc(method: &str, params: Value, timeout: std::time::Duration) -> Result<Value, String> {
    let stream =
        UnixStream::connect(AGENT_SOCKET).map_err(|err| format!("agent unavailable: {err}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write agent: {err}"))?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read agent: {err}"))?;
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("agent json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("agent error: {error}"));
    }
    Ok(response["result"].clone())
}

/// Trace panel data: the last spans of every agent plus the lifecycle log.
///
/// Parameters (all optional): `limit` (1..500, default 200), `agent` and
/// `session` filters. Attributes are sanitized before they leave the broker:
/// a span must never carry prompts, tool arguments or secrets into the browser.
fn recent_spans(params: Option<&Value>) -> Result<Value, String> {
    let limit = params
        .and_then(|params| params.get("limit"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(DEFAULT_SPANS)
        .clamp(1, MAX_SPANS);
    let agent = params
        .and_then(|params| params.get("agent"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let session = params
        .and_then(|params| params.get("session"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(AGENTS_DIR) {
        for entry in entries.flatten() {
            let path = entry.path().join("otel.jsonl");
            if path.is_file() {
                files.push(path);
            }
        }
    }
    let lifecycle = PathBuf::from("/var/lib/harness/otel-lifecycle.jsonl");
    if lifecycle.is_file() {
        files.push(lifecycle);
    }
    let mut spans = Vec::new();
    for path in &files {
        spans.extend(read_jsonl_tail(path, MAX_SPAN_FILE_BYTES));
    }
    Ok(trace_view(
        spans,
        agent.as_deref(),
        session.as_deref(),
        limit,
    ))
}

/// Sort, filter and cap the spans; split out so it can be unit-tested.
fn trace_view(
    spans: Vec<Value>,
    agent: Option<&str>,
    session: Option<&str>,
    limit: usize,
) -> Value {
    let available = spans.len();
    let mut kept: Vec<Value> = spans
        .into_iter()
        .filter(|span| {
            let attrs = &span["attributes"];
            let agent_ok = agent.map_or(true, |want| attrs["harness.agent.id"] == json!(want));
            let session_ok = session.map_or(true, |want| attrs["harness.session"] == json!(want));
            agent_ok && session_ok
        })
        .map(sanitize_span)
        .collect();
    kept.sort_by_key(|span| span["start_unix_nano"].as_u64().unwrap_or(0));
    let dropped = kept.len().saturating_sub(limit);
    if dropped > 0 {
        kept.drain(..dropped);
    }
    json!({
        "spans": kept,
        "available": available,
        "truncated": dropped > 0,
    })
}

/// Keep the trace structure and a narrow allowlist of attributes.
fn sanitize_span(span: Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in [
        "trace_id",
        "span_id",
        "parent_span_id",
        "name",
        "start_unix_nano",
        "end_unix_nano",
        "duration_ns",
    ] {
        if let Some(value) = span.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    let mut attrs = serde_json::Map::new();
    if let Some(object) = span.get("attributes").and_then(Value::as_object) {
        for (key, value) in object {
            // Anything that could carry prompt text, tool arguments or a
            // secret stays inside the OS; only counts and hashes travel.
            let lower = key.to_ascii_lowercase();
            let allowed = lower.starts_with("gen_ai.")
                || lower.starts_with("harness.")
                || lower.starts_with("http.")
                || lower.starts_with("otel.");
            // Counters are named after what they count, not after the content.
            let counter = matches!(
                lower.as_str(),
                "harness.messages" | "harness.tokens_in" | "harness.tokens_out"
            );
            let sensitive = !counter
                && (lower.contains("message")
                    || lower.contains("content")
                    || lower.contains("prompt")
                    || lower.contains("secret")
                    || lower.contains("token")
                    || lower.contains("authorization")
                    || (lower.contains("args") && !lower.contains("hash")));
            if allowed && !sensitive {
                attrs.insert(key.clone(), value.clone());
            }
        }
    }
    out.insert("attributes".to_string(), Value::Object(attrs));
    Value::Object(out)
}

/// Last `max_bytes` of a JSONL file as parsed values. A power loss can leave a
/// torn line; the first one is dropped when the file was read from the middle.
fn read_jsonl_tail(path: &Path, max_bytes: u64) -> Vec<Value> {
    let Ok(mut file) = fs::File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let truncated = len > max_bytes;
    if truncated {
        use std::io::{Seek, SeekFrom};
        if file.seek(SeekFrom::Start(len - max_bytes)).is_err() {
            return Vec::new();
        }
    }
    let mut values = Vec::new();
    let mut skip_partial = truncated;
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        if skip_partial {
            skip_partial = false;
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            values.push(value);
        }
    }
    values
}

/// The local embedding model belongs to `[memory]` and is not a chat/system
/// model: hide it from the UI model list and reject explicit selection.
fn embedding_model_file() -> Option<String> {
    let text = fs::read_to_string("/etc/harness.toml").ok()?;
    let config = harnessos_config::parse(&text).ok()?;
    Path::new(&config.memory.embedding_path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
}

fn is_embedding_model(file: &str) -> bool {
    file.eq_ignore_ascii_case("embedding.gguf")
        || embedding_model_file()
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(file))
}

fn models() -> Result<Value, String> {
    let effective = harnessos_llm_config::load(LLMGW_CONFIG)
        .map_err(|err| format!("load {LLMGW_CONFIG}: {err}"))?;
    let local_model = harnessos_llm_config::local_model_path();
    let active = effective.active_installed(&local_model);
    let mut profiles = Vec::new();
    for (name, profile) in &effective.profiles {
        if !harnessos_llm_config::is_installed(profile, &local_model) {
            continue;
        }
        let protocol = harnessos_llm_config::protocol_of(profile).unwrap_or("?");
        let key_present = if protocol == "local" {
            Value::Null
        } else {
            Value::Bool(
                profile["key_file"]
                    .as_str()
                    .map(|path| Path::new(path).is_file())
                    .unwrap_or(false),
            )
        };
        profiles.push(json!({
            "name": name.clone(),
            "provider": profile["provider"].clone(),
            "kind": protocol,
            "protocol": protocol,
            "type": harnessos_llm_config::profile_type(profile),
            "base_url": profile["base_url"].clone(),
            "url": profile["url"].clone(),
            "model": profile["model"].clone(),
            "data_egress": profile["data_egress"].as_bool().unwrap_or(false),
            "timeout_s": profile["timeout_s"].clone(),
            "retries": profile["retries"].clone(),
            "thinking": profile["thinking"].clone(),
            "revision": harnessos_llm_config::profile_revision(profile),
            "scope": harnessos_llm_config::profile_scope(profile),
            "key_present": key_present
        }));
    }
    let local_config = fs::read_to_string("/etc/harness.toml")
        .ok()
        .and_then(|text| harnessos_config::parse(&text).ok());
    let active_local_file = local_config
        .as_ref()
        .and_then(|config| Path::new(&config.model.path).file_name())
        .and_then(|name| name.to_str())
        .map(ToString::to_string);
    let local_config_name = local_config
        .as_ref()
        .map(|config| config.model.name.clone());
    let mut local_models = Vec::new();
    if let Ok(entries) = fs::read_dir(MODELS_DIR) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".gguf") || is_embedding_model(&name) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let stem = name.strip_suffix(".gguf").unwrap_or(&name);
            let active = active_local_file.as_deref() == Some(name.as_str());
            let display_name = if active {
                local_config_name
                    .clone()
                    .unwrap_or_else(|| stem.to_string())
            } else {
                stem.to_string()
            };
            local_models.push(json!({
                "name": name,
                "display_name": display_name,
                "type": "local",
                "active": active,
                "bytes": meta.len()
            }));
        }
    }
    local_models.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({
        "active": active,
        "thinking": effective.config["thinking"].as_bool().unwrap_or(false),
        "profiles": profiles,
        "local_models": local_models,
        "profiles_error": effective.errors
    }))
}

/// Aggregated read-only view of the five system agents.
///
/// The supervisor's `status` call supplies pid/state per role; each role socket
/// is probed independently with a short timeout so a dead role never fails the
/// whole method, and the last `health.json` is included when present.
fn system_status() -> Result<Value, String> {
    let services = control_params("status", json!({}), std::time::Duration::from_secs(2))
        .ok()
        .and_then(|status| status.get("services").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    Ok(system_status_at(
        Path::new(SYSTEM_SOCKET_DIR),
        Path::new(SYSTEM_STATE_DIR),
        &services,
    ))
}

fn system_status_at(socket_dir: &Path, state_dir: &Path, services: &[Value]) -> Value {
    let roles: Vec<Value> = SYSTEM_ROLES
        .iter()
        .map(|role| system_role_report(role, socket_dir, state_dir, services))
        .collect();
    json!({ "roles": roles })
}

fn system_role_report(
    role: &str,
    socket_dir: &Path,
    state_dir: &Path,
    services: &[Value],
) -> Value {
    let socket = socket_dir.join(format!("{role}.sock"));
    let service_name = format!("system-{role}");
    let service = services
        .iter()
        .find(|entry| entry.get("name").and_then(Value::as_str) == Some(service_name.as_str()))
        .cloned()
        .unwrap_or(Value::Null);
    let health = fs::read_to_string(state_dir.join(role).join("health.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    match system_probe(&socket) {
        Ok(status) => json!({
            "role": role,
            "socket": socket.display().to_string(),
            "available": true,
            "status": status,
            "health": health,
            "service": service,
        }),
        Err(err) => json!({
            "role": role,
            "socket": socket.display().to_string(),
            "available": false,
            "status": Value::Null,
            "health": health,
            "service": service,
            "error": err,
        }),
    }
}

/// One read-only `status` probe against a system-agent socket.
///
/// The broker runs as root, so it is root-exempt on the role socket (no cap
/// token needed). Timeouts are millisecond-scale: the aggregate must stay
/// responsive even when several roles are down.
fn system_probe(socket: &Path) -> Result<Value, String> {
    let stream = UnixStream::connect(socket).map_err(|err| format!("connect: {err}"))?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(1)));
    let request = json!({"jsonrpc":"2.0","id":1,"method":"status","params":{}});
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write: {err}"))?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read: {err}"))?;
    if line.trim().is_empty() {
        return Err("empty status reply".to_string());
    }
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("status error: {error}"));
    }
    Ok(response["result"].clone())
}

fn peer_uid(stream: &UnixStream) -> Option<u32> {
    use std::os::unix::io::AsRawFd;
    let mut cred = PeerCred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<PeerCred>() as libc::socklen_t;
    // SAFETY: getsockopt writes into a correctly sized ucred-shaped struct.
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

fn error(id: Value, code: i64, message: impl Into<String>) -> String {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message.into()}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_scope_is_validated_before_forwarding() {
        // Unknown scope and a negative "session" decision never reach harnessd.
        let digest = "a".repeat(64);
        let request = format!(
            r#"{{"id":1,"method":"approval.decide","params":{{"session":"s-1","allow":true,"state_digest":"{digest}","scope":"forever"}}}}"#
        );
        let response = handle_line(&request);
        let value: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["error"]["code"], -32000);
        assert!(value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("invalid approval scope"));

        let request = format!(
            r#"{{"id":1,"method":"approval.decide","params":{{"session":"s-1","allow":false,"state_digest":"{digest}","scope":"session"}}}}"#
        );
        let response = handle_line(&request);
        let value: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["error"]["code"], -32000);
        assert!(value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("positive decision"));
    }

    #[test]
    fn mcp_catalog_groups_servers_and_tools() {
        let value = json!({"tools": [
            {"name": "fs.read"},
            {"name": "mcp.mcp-demo.echo", "mcp_server": "mcp-demo", "mcp_tool": "echo",
             "description": "Echo", "requires_approval": true},
            {"name": "mcp.mcp-demo.other", "mcp_server": "mcp-demo", "mcp_tool": "other"}
        ]});
        let grouped = group_mcp_catalog(&value);
        let servers = grouped["servers"].as_array().unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0]["name"], "mcp-demo");
        let tools = servers[0]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["name"], "mcp.mcp-demo.echo");
        assert_eq!(tools[0]["requires_approval"], true);
    }

    #[test]
    fn grants_methods_are_on_the_allowlist() {
        for method in ["grants.list", "grants.revoke"] {
            let request = format!(r#"{{"id":1,"method":"{method}"}}"#);
            let response = handle_line(&request);
            let value: Value = serde_json::from_str(&response).unwrap();
            // Whatever the environment answers, it must not be "not allowed".
            assert_ne!(value["error"]["code"], -32601, "{method} must be allowed");
        }
    }

    #[test]
    fn user_answer_is_on_the_allowlist_and_validates() {
        let response = handle_line(
            r#"{"id":1,"method":"user.answer","params":{"session":"../etc","answer":"yes"}}"#,
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        assert!(value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("invalid session id"));

        let response = handle_line(
            r#"{"id":1,"method":"user.answer","params":{"session":"s-1","answer":"   "}}"#,
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        assert!(value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("must not be empty"));

        let response = handle_line(
            r#"{"id":1,"method":"user.answer","params":{"session":"s-1","agent":"../x","answer":"yes"}}"#,
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        assert!(value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("invalid agent id"));

        // A valid request must reach the control plane (and thus not be
        // rejected as an unknown method), even when harnessd is unavailable.
        let response = handle_line(
            r#"{"id":1,"method":"user.answer","params":{"session":"s-1","answer":"yes"}}"#,
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        assert_ne!(value["error"]["code"], -32601);
    }

    #[test]
    fn grants_revoke_rejects_bad_session_and_tool() {
        let response = handle_line(
            r#"{"id":1,"method":"grants.revoke","params":{"session":"../etc","tool":"fs.write"}}"#,
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        assert!(value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("invalid session id"));

        let response = handle_line(
            r#"{"id":1,"method":"grants.revoke","params":{"session":"s-1","tool":"fs write"}}"#,
        );
        let value: Value = serde_json::from_str(&response).unwrap();
        assert!(value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("invalid tool name"));
    }

    #[test]
    fn chat_stream_routes_to_the_requested_agent_socket() {
        assert_eq!(
            agent_chat_socket(None).unwrap(),
            PathBuf::from("/run/harness/agent.sock")
        );
        assert_eq!(
            agent_chat_socket(Some("")).unwrap(),
            PathBuf::from("/run/harness/agent.sock")
        );
        assert_eq!(
            agent_chat_socket(Some("a-worker-1")).unwrap(),
            PathBuf::from("/run/harness/agents/a-worker-1.sock")
        );
        assert!(agent_chat_socket(Some("../etc/passwd")).is_err());
        assert!(agent_chat_socket(Some("a/b")).is_err());
    }

    #[test]
    fn allowlist_rejects_unknown_methods() {
        let response = handle_line(r#"{"id":1,"method":"fs.exec"}"#);
        let value: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["error"]["code"], -32601);
    }

    #[test]
    fn allowlist_has_system_status_but_rejects_mutating_system_methods() {
        // `system.status` is on the allowlist: whatever the environment does,
        // it must never answer "method not allowed".
        let response = handle_line(r#"{"id":1,"method":"system.status"}"#);
        let value: Value = serde_json::from_str(&response).unwrap();
        assert_ne!(value["error"]["code"], -32601);
        // Every mutating system-agent method stays off the allowlist.
        for method in [
            "system.checkpoint",
            "system.restore",
            "system.rotate",
            "security.freeze",
            "update.apply",
            "net.reconnect",
        ] {
            let request = format!(r#"{{"id":1,"method":"{method}"}}"#);
            let response = handle_line(&request);
            let value: Value = serde_json::from_str(&response).unwrap();
            assert_eq!(value["error"]["code"], -32601, "{method} must be denied");
        }
    }

    #[test]
    fn system_status_aggregates_roles_and_health() {
        let dir = std::env::temp_dir().join(format!(
            "harnessui-broker-system-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let sockets = dir.join("run");
        let states = dir.join("state");
        fs::create_dir_all(&sockets).unwrap();
        fs::create_dir_all(states.join("stored")).unwrap();
        fs::write(
            states.join("stored").join("health.json"),
            r#"{"role":"Stored","free_bytes":1,"total_bytes":2,"degraded":false}"#,
        )
        .unwrap();
        let listener = UnixListener::bind(sockets.join("stored.sock")).unwrap();
        let mock = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut line = String::new();
                if let Ok(clone) = stream.try_clone() {
                    let _ = BufReader::new(clone).read_line(&mut line);
                }
                let _ = stream.write_all(
                    b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"role\":\"Stored\",\"pid\":42}}\n",
                );
                let _ = stream.flush();
            }
        });
        let services = vec![json!({"name":"system-stored","state":"running","pid":42})];
        let report = system_status_at(&sockets, &states, &services);
        mock.join().unwrap();
        let roles = report["roles"].as_array().unwrap();
        assert_eq!(roles.len(), 5);
        let stored = roles
            .iter()
            .find(|entry| entry["role"] == "stored")
            .unwrap();
        assert_eq!(stored["available"], true);
        assert_eq!(stored["status"]["pid"], 42);
        assert_eq!(stored["health"]["total_bytes"], 2);
        assert_eq!(stored["service"]["state"], "running");
        // A missing socket is reported as unavailable, never as a hard error.
        for entry in roles.iter().filter(|entry| entry["role"] != "stored") {
            assert_eq!(entry["available"], false);
            assert_eq!(entry["status"], Value::Null);
            assert!(entry.get("error").is_some());
        }
    }

    #[test]
    fn agent_model_set_validates_inputs() {
        assert!(agent_model_set(None)
            .unwrap_err()
            .contains("requires params.id"));
        assert!(
            agent_model_set(Some(&json!({"id": "../etc", "profile": "local"})))
                .unwrap_err()
                .contains("invalid agent id")
        );
        assert!(agent_model_set(Some(&json!({"id": "a-assistant"})))
            .unwrap_err()
            .contains("requires params.profile"));
        assert!(agent_model_set(Some(
            &json!({"id": "a-assistant", "profile": "../etc/passwd"})
        ))
        .unwrap_err()
        .contains("invalid profile name"));
    }

    #[test]
    fn model_use_validates_the_profile_name() {
        // Missing parameter and path-like names are rejected before touching
        // the gateway config on disk.
        assert!(model_use(None)
            .unwrap_err()
            .contains("requires params.profile"));
        assert!(model_use(Some(&json!({"profile": "../etc/passwd"})))
            .unwrap_err()
            .contains("invalid profile name"));
        assert!(model_use(Some(&json!({"profile": ""})))
            .unwrap_err()
            .contains("invalid profile name"));
    }

    #[test]
    fn trace_view_filters_caps_and_sanitizes() {
        let span = |seq: u64, agent: &str, session: &str, name: &str| {
            json!({
                "trace_id": format!("trace-{session}"),
                "span_id": format!("span-{seq}"),
                "parent_span_id": Value::Null,
                "name": name,
                "start_unix_nano": seq,
                "end_unix_nano": seq + 10,
                "duration_ns": 10,
                "attributes": {
                    "harness.agent.id": agent,
                    "harness.session": session,
                    "harness.step": seq,
                    "gen_ai.system": "deepseek",
                    "harness.messages": 12,
                    "gen_ai.request.messages": "You are HarnessOS",
                    "harness.tool.args": "{\"command\":\"id\"}",
                    "harness.tool.args_hash": "abc",
                },
            })
        };
        let spans = vec![
            span(1, "a-assistant", "s-one", "agent.step"),
            span(2, "a-assistant", "s-one", "tool.call"),
            span(3, "a-worker", "s-two", "agent.step"),
        ];

        let view = trace_view(spans.clone(), None, None, 200);
        assert_eq!(view["spans"].as_array().unwrap().len(), 3);
        assert_eq!(view["truncated"], false);
        // The prompt text and raw tool arguments never leave the OS.
        for kept in view["spans"].as_array().unwrap() {
            let attrs = &kept["attributes"];
            assert!(attrs.get("gen_ai.request.messages").is_none());
            assert!(attrs.get("harness.tool.args").is_none());
            assert_eq!(attrs["harness.tool.args_hash"], "abc");
            assert_eq!(attrs["harness.messages"], 12);
            assert_eq!(attrs["gen_ai.system"], "deepseek");
        }

        let filtered = trace_view(spans.clone(), Some("a-worker"), None, 200);
        assert_eq!(filtered["spans"].as_array().unwrap().len(), 1);
        assert_eq!(
            filtered["spans"][0]["attributes"]["harness.session"],
            "s-two"
        );
        let by_session = trace_view(spans.clone(), None, Some("s-one"), 200);
        assert_eq!(by_session["spans"].as_array().unwrap().len(), 2);
        // The cap keeps the newest spans.
        let capped = trace_view(spans, None, None, 2);
        assert_eq!(capped["spans"].as_array().unwrap().len(), 2);
        assert_eq!(capped["spans"][1]["name"], "agent.step");
        assert_eq!(capped["truncated"], true);
    }

    #[test]
    fn jsonl_tail_skips_a_torn_first_line() {
        let dir = std::env::temp_dir().join(format!(
            "harnessui-broker-otel-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("otel.jsonl");
        let mut body = String::new();
        for seq in 1..=40 {
            body.push_str(&format!(
                "{{\"seq\":{seq},\"pad\":\"{}\"}}\n",
                "x".repeat(20)
            ));
        }
        fs::write(&path, &body).unwrap();
        let tail = read_jsonl_tail(&path, 200);
        assert!(!tail.is_empty());
        assert!(tail.len() < 40, "the file was read from the middle");
        // Every parsed record is complete JSON, i.e. the torn line was dropped.
        for value in &tail {
            assert!(value.get("seq").is_some());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_names_are_validated() {
        assert!(valid_log_name("harnessd.log"));
        assert!(valid_log_name("a-assistant.log"));
        assert!(!valid_log_name(""));
        assert!(!valid_log_name(".hidden"));
        assert!(!valid_log_name("../audit.jsonl"));
        assert!(!valid_log_name("etc/shadow"));
        assert!(!valid_log_name(&"a".repeat(65)));
    }

    #[test]
    fn text_tail_keeps_whole_lines() {
        let dir = std::env::temp_dir().join(format!(
            "harnessui-broker-log-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("svc.log");
        let body: String = (1..=200)
            .map(|line| format!("line {line} {}\n", "x".repeat(10)))
            .collect();
        fs::write(&path, &body).unwrap();
        let (tail, truncated) = read_text_tail(&path, 200).unwrap();
        assert!(truncated);
        assert!(!tail.starts_with("line 1 "), "the torn head is dropped");
        assert!(tail.ends_with('\n'));
        for line in tail.lines() {
            assert!(line.starts_with("line "), "no partial line: {line}");
        }
        let (whole, not_truncated) = read_text_tail(&path, 1_000_000).unwrap();
        assert_eq!(whole, body);
        assert!(!not_truncated);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audit_details_drop_credentials() {
        let event = json!({
            "seq": 7,
            "type": "ui.model_use",
            "detail": {
                "profile": "local",
                "api_key": "sk-should-not-leak",
                "nested": {"authorization": "Bearer x", "keep": 1},
                "items": [{"token": "abc"}],
            }
        });
        let clean = strip_secrets(event);
        let text = clean.to_string();
        assert!(!text.contains("sk-should-not-leak"));
        assert!(!text.contains("Bearer x"));
        assert!(!text.contains("abc"));
        assert_eq!(clean["detail"]["profile"], "local");
        assert_eq!(clean["detail"]["nested"]["keep"], 1);
        assert_eq!(clean["detail"]["api_key"], "<redacted>");
    }

    #[test]
    fn package_names_are_validated() {
        assert!(valid_package_name("worker-coder-1.0.0.oci"));
        assert!(valid_package_name("pkg_2.oci"));
        assert!(!valid_package_name(""));
        assert!(!valid_package_name("pkg"));
        assert!(!valid_package_name("../etc/passwd.oci"));
        assert!(!valid_package_name(".hidden.oci"));
        assert!(!valid_package_name("/work/pkg.oci"));
        assert!(catalog_install(Some(&json!({"name": "../x.oci"})))
            .unwrap_err()
            .contains("invalid package name"));
        assert!(catalog_rollback(Some(&json!({"id": "../etc"})))
            .unwrap_err()
            .contains("invalid agent id"));
    }

    #[test]
    fn ping_is_answered() {
        let response = handle_line(r#"{"id":1,"method":"ping"}"#);
        let value: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["result"]["pong"], true);
    }

    #[test]
    fn session_ids_are_validated() {
        assert!(valid_session("s-18eee23d144ecd2e"));
        assert!(valid_session("manual_1"));
        assert!(!valid_session(""));
        assert!(!valid_session("../audit"));
        assert!(!valid_session("s/../etc/passwd"));
        assert!(!valid_session(&"a".repeat(65)));
    }

    #[test]
    fn agent_ids_are_validated() {
        assert!(agent_dir(Some(&json!({"id": "a-assistant"}))).is_ok());
        assert!(agent_dir(None).unwrap_err().contains("agent id required"));
        assert!(agent_dir(Some(&json!({"id": "../escape"})))
            .unwrap_err()
            .contains("invalid agent id"));
    }

    #[test]
    fn session_preview_collapses_whitespace_and_clamps() {
        let long = "a".repeat(300);
        assert_eq!(normalize_preview("  one\n\ttwo   three  "), "one two three");
        assert_eq!(normalize_preview(""), "");
        assert_eq!(normalize_preview(&long).chars().count(), 160);
    }

    #[test]
    fn transcript_tail_keeps_the_last_events_and_skips_torn_lines() {
        let root = std::env::temp_dir().join(format!(
            "harnessui-broker-transcript-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("s-test.jsonl");
        let mut body = String::new();
        for seq in 1..=5 {
            body.push_str(&format!(
                "{{\"seq\":{seq},\"ts\":{seq},\"session\":\"s-test\",\"type\":\"user.message\",\"data\":{{\"content\":\"m{seq}\"}}}}\n"
            ));
        }
        // A power loss can leave a half-written last line.
        body.push_str("{\"seq\":6,\"ts\":6,\"sess");
        fs::write(&path, body).unwrap();

        let (tail, total, truncated) = read_transcript_tail(&path, 3).unwrap();
        assert_eq!(tail.len(), 3);
        assert_eq!(tail[0]["seq"], 3);
        assert_eq!(tail[2]["seq"], 5);
        assert!(truncated, "older events were dropped");
        assert!(total > 0);

        let (all, _, dropped_old) = read_transcript_tail(&path, 100).unwrap();
        assert_eq!(all.len(), 5, "the torn line must be skipped");
        assert!(!dropped_old, "nothing was dropped with a large limit");

        let (preview, events) = transcript_head(&path);
        assert_eq!(preview, "m1");
        assert_eq!(events, 5);
        let _ = fs::remove_dir_all(&root);
    }
}
