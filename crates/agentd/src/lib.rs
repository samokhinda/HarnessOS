//! agentd — HarnessOS agent runtime.
//!
//! Stage 3: a single-process ReAct agent with SQLite sessions, budgets and
//! approval gates. The JSON-RPC socket is consumed by `harnessctl ask/chat`.
//!
//! Environment overrides (tests, CI):
//!   HARNESSOS_CONFIG         /etc/harness.toml
//!   HARNESSOS_STATE_DIR      /var/lib/harness
//!   HARNESSOS_AGENT_SOCKET   /run/harness/agent.sock
//!   HARNESSOS_LLM_ADDR       127.0.0.1:8080
//!   HARNESSOS_TOOLD_SOCKET   /run/harness/tools.sock
//!   HARNESSOS_AUDIT_LOG      "ipc" -> harnessd hash-chain; path -> local file; empty -> off

// Logging must never panic. The runtime is built with `panic = "abort"`, and a
// full root filesystem makes the first `println!` fail with ENOSPC, which used
// to kill the whole agent with SIGABRT. These macros route every print in this
// crate through fallible writers that ignore write errors.
macro_rules! println {
    () => {{
        $crate::say(format_args!(""))
    }};
    ($($arg:tt)*) => {{
        $crate::say(format_args!($($arg)*))
    }};
}

macro_rules! eprintln {
    () => {{
        $crate::say_err(format_args!(""))
    }};
    ($($arg:tt)*) => {{
        $crate::say_err(format_args!($($arg)*))
    }};
}

pub mod agent;
pub mod dsml;
pub mod landlock;
pub mod session;
pub mod tool_batch;
pub mod tool_pipeline;
pub mod tools;

/// Best-effort stdout line: a failing write (ENOSPC, closed pipe) is ignored.
pub fn say(args: std::fmt::Arguments<'_>) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(args);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// Best-effort stderr line.
pub fn say_err(args: std::fmt::Arguments<'_>) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_fmt(args);
    let _ = err.write_all(b"\n");
    let _ = err.flush();
}

use harnessos_config::Config;
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use agent::{Agent, AuditConfig};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_CONFIG: &str = "/etc/harness.toml";
const DEFAULT_STATE_DIR: &str = "/var/lib/harness";
const DEFAULT_SOCKET: &str = "/run/harness/agent.sock";
const DEFAULT_LLM: &str = "127.0.0.1:8080";
const DEFAULT_TOOLD: &str = "/run/harness/tools.sock";

pub fn main_entry() -> ExitCode {
    // Runtime never gains privileges through setuid/setgid or file caps.
    // SAFETY: prctl(PR_SET_NO_NEW_PRIVS) takes integer arguments only.
    let rc = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
    if rc != 0 {
        eprintln!(
            "agentd: cannot set no_new_privs: {}",
            std::io::Error::last_os_error()
        );
        return ExitCode::FAILURE;
    }
    let mut config_path =
        env::var("HARNESSOS_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.to_string());
    let mut state_dir =
        env::var("HARNESSOS_STATE_DIR").unwrap_or_else(|_| DEFAULT_STATE_DIR.to_string());
    let mut socket_path =
        env::var("HARNESSOS_AGENT_SOCKET").unwrap_or_else(|_| DEFAULT_SOCKET.to_string());
    let mut llm_addr = env::var("HARNESSOS_LLM_ADDR").unwrap_or_else(|_| DEFAULT_LLM.to_string());
    let mut toold_socket =
        env::var("HARNESSOS_TOOLD_SOCKET").unwrap_or_else(|_| DEFAULT_TOOLD.to_string());
    let mut agent_id = env::var("HARNESS_AGENT_ID").ok();
    let mut role = env::var("HARNESS_AGENT_ROLE").ok();
    let mut allowed_tools: Option<Vec<String>> = None;
    let mut check_only = false;

    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--version" | "-V" => {
                println!("agentd {VERSION}");
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                usage();
                return ExitCode::SUCCESS;
            }
            "--check" => check_only = true,
            "--config" => {
                index += 1;
                match args.get(index) {
                    Some(value) => config_path = value.clone(),
                    None => return usage_error("--config requires a path"),
                }
            }
            "--state-dir" => {
                index += 1;
                match args.get(index) {
                    Some(value) => state_dir = value.clone(),
                    None => return usage_error("--state-dir requires a path"),
                }
            }
            "--socket" => {
                index += 1;
                match args.get(index) {
                    Some(value) => socket_path = value.clone(),
                    None => return usage_error("--socket requires a path"),
                }
            }
            "--llm" => {
                index += 1;
                match args.get(index) {
                    Some(value) => llm_addr = value.clone(),
                    None => return usage_error("--llm requires an address"),
                }
            }
            "--toold" => {
                index += 1;
                match args.get(index) {
                    Some(value) => toold_socket = value.clone(),
                    None => return usage_error("--toold requires a path"),
                }
            }
            "--agent-id" => {
                index += 1;
                match args.get(index) {
                    Some(value) => agent_id = Some(value.clone()),
                    None => return usage_error("--agent-id requires a value"),
                }
            }
            "--role" => {
                index += 1;
                match args.get(index) {
                    Some(value) => role = Some(value.clone()),
                    None => return usage_error("--role requires a value"),
                }
            }
            "--allowed-tools" => {
                index += 1;
                match args.get(index) {
                    Some(value) => {
                        allowed_tools = Some(
                            value
                                .split(',')
                                .map(str::trim)
                                .filter(|tool| !tool.is_empty())
                                .map(ToString::to_string)
                                .collect(),
                        )
                    }
                    None => return usage_error("--allowed-tools requires a comma-separated list"),
                }
            }
            other => {
                eprintln!("agentd: unknown argument '{other}' (try --help)");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    let mut config = match load_config(Path::new(&config_path)) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("agentd: {err}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(allowed) = allowed_tools.as_ref() {
        apply_allowed_tools(&mut config, allowed);
    }
    if role.as_deref() == Some("worker") {
        // P2.0 worker runs without an interactive approver. Its caps are the
        // boundary; routine approvals stay disabled, but irreversible/admin
        // tools are removed from the allowlist entirely (fail-closed).
        config
            .tools_enabled
            .retain(|tool| !crate::agent::is_irreversible(tool));
        config.require_approval.clear();
    }

    if let Some(agent_id) = agent_id.as_deref() {
        println!(
            "agentd: agent identity {agent_id} role={}",
            role.as_deref().unwrap_or("assistant")
        );
    }
    if let Ok(cgroup) = env::var("HARNESS_AGENT_CGROUP") {
        println!("agentd: cgroup {cgroup}");
    }

    let db_path = PathBuf::from(&state_dir).join("sessions.db");
    let (audit, audit_label) = if check_only {
        (AuditConfig::None, None)
    } else {
        match env::var("HARNESSOS_AUDIT_LOG") {
            Ok(value) if value.is_empty() => (AuditConfig::None, None),
            Ok(value) if value.eq_ignore_ascii_case("ipc") => {
                (AuditConfig::Ipc, Some("ipc -> harnessd".to_string()))
            }
            Ok(value) => (AuditConfig::File(PathBuf::from(&value)), Some(value)),
            Err(_) => (
                AuditConfig::File(PathBuf::from("/var/lib/harness/audit.jsonl")),
                Some("/var/lib/harness/audit.jsonl".to_string()),
            ),
        }
    };
    let agent = match Agent::new(
        config,
        llm_addr.clone(),
        PathBuf::from(&toold_socket),
        db_path.clone(),
        audit,
    ) {
        Ok(agent) => agent,
        Err(err) => {
            eprintln!("agentd: {err}");
            return ExitCode::FAILURE;
        }
    };

    if check_only {
        println!(
            "agentd: config OK ({}): model={} sessions={} db={}",
            config_path,
            agent.config.model.name,
            agent.sessions(),
            db_path.display()
        );
        return ExitCode::SUCCESS;
    }

    match landlock::apply(Path::new(&state_dir)) {
        Ok(()) => println!("agentd: Landlock active (filesystem confinement)"),
        Err(err) => eprintln!("agentd: Landlock unavailable: {err}"),
    }

    run(
        agent,
        Path::new(&socket_path),
        &llm_addr,
        &toold_socket,
        &db_path,
        &audit_label,
    )
}

fn apply_allowed_tools(config: &mut harnessos_config::Config, allowed: &[String]) {
    // `tools.enabled = ["*"]` is the global catalog switch; expand it before
    // intersecting with the per-agent allowlist passed by harnessd. Without
    // this, `"*"` never matches a concrete tool name and all built-ins vanish
    // while external MCP tools remain.
    let global_wildcard = config.tools_enabled.iter().any(|tool| tool == "*");
    if global_wildcard {
        config.tools_enabled = harnessos_toolhub::names()
            .into_iter()
            .map(ToString::to_string)
            .collect();
    }
    if allowed.iter().any(|tool| tool == "*") {
        if global_wildcard {
            config.tools_enabled.push("*".to_string());
        }
        return;
    }
    config.tools_enabled.retain(|tool| {
        allowed
            .iter()
            .any(|entry| harnessos_toolhub::tool_grant_matches(entry, tool))
    });
    // MCP grants are per-agent operator decisions. The global wildcard enables
    // the namespace, but only an explicit entry in `allowed` makes it available.
    if global_wildcard {
        for entry in allowed {
            let entry = harnessos_toolhub::canonicalize_grant(entry);
            if entry.starts_with("mcp.")
                && harnessos_toolhub::valid_tool_grant(&entry)
                && !config.tools_enabled.iter().any(|tool| tool == &entry)
            {
                config.tools_enabled.push(entry);
            }
        }
    }
}

fn usage() {
    println!("agentd {VERSION} — HarnessOS agent runtime");
    println!("usage: agentd [--config PATH] [--state-dir DIR] [--socket PATH]");
    println!("              [--llm ADDR] [--toold PATH] [--check] [--version]");
    println!();
    println!("RPC methods on the agent socket: chat, chat_stream, approve, session.cancel, eval, status, ping");
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("agentd: {message}");
    ExitCode::from(2)
}

fn load_config(path: &Path) -> Result<Config, String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            harnessos_config::parse(&text).map_err(|err| format!("{}: {err}", path.display()))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!(
                "agentd: config {} not found, using compiled defaults",
                path.display()
            );
            Ok(Config::default())
        }
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

fn run(
    agent: Agent,
    socket_path: &Path,
    llm_addr: &str,
    toold_socket: &str,
    db_path: &Path,
    audit_label: &Option<String>,
) -> ExitCode {
    if let Some(parent) = socket_path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            eprintln!("agentd: cannot create {}: {err}", parent.display());
            return ExitCode::FAILURE;
        }
    }
    let _ = fs::remove_file(socket_path);
    let listener = match UnixListener::bind(socket_path) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("agentd: cannot bind {}: {err}", socket_path.display());
            return ExitCode::FAILURE;
        }
    };
    let _ = fs::set_permissions(socket_path, fs::Permissions::from_mode(0o600));

    println!("agentd {VERSION} (pid {})", std::process::id());
    println!(
        "agentd: model {} (llm {llm_addr}), sessions {db_path:?}",
        agent.config.model.name
    );
    println!(
        "agentd: toold {toold_socket}, socket {}",
        socket_path.display()
    );
    if let Some(label) = audit_label {
        println!("agentd: audit {label}");
    }
    println!("agentd: ready");

    let agent = Arc::new(agent);
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let agent = Arc::clone(&agent);
                thread::spawn(move || handle_client(stream, &agent));
            }
            Err(err) => eprintln!("agentd: accept error: {err}"),
        }
    }
    ExitCode::SUCCESS
}

#[repr(C)]
struct PeerCred {
    pid: libc::pid_t,
    uid: libc::uid_t,
    gid: libc::gid_t,
}

const SO_PEERCRED: libc::c_int = 17;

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
    if rc == 0 && len as usize == std::mem::size_of::<PeerCred>() {
        Some(cred.uid)
    } else {
        None
    }
}

fn handle_client(stream: UnixStream, agent: &Agent) {
    let peer_uid = peer_uid(&stream);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }

    let request: Value = match serde_json::from_str(line.trim()) {
        Ok(value) => value,
        Err(err) => {
            let mut writer = stream;
            let response = error(Value::Null, -32700, format!("parse error: {err}"));
            let _ = writer.write_all(response.as_bytes());
            let _ = writer.write_all(b"\n");
            let _ = writer.flush();
            return;
        }
    };
    if request.get("method").and_then(Value::as_str) == Some("chat_stream") {
        let mut writer = stream;
        stream_chat(agent, &request, &mut writer);
        return;
    }

    let response = handle_line(&request.to_string(), agent, peer_uid);

    let mut writer = stream;
    let _ = writer.write_all(response.as_bytes());
    let _ = writer.write_all(b"\n");
    let _ = writer.flush();
}

/// Streaming chat: one JSON object per line, ending with a `final`,
/// `approval_required` or `error` event.
fn stream_chat(agent: &Agent, request: &Value, stream: &mut UnixStream) {
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let writer = Mutex::new(stream);
    let emit = |event: Value| {
        if let Ok(mut writer) = writer.lock() {
            let _ = writer.write_all(format!("{event}\n").as_bytes());
            let _ = writer.flush();
        }
    };

    let Some(message) = params.get("message").and_then(Value::as_str) else {
        emit(json!({ "event": "error", "message": "chat_stream requires params.message" }));
        return;
    };
    let session = params
        .get("session")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let access = params.get("access").and_then(Value::as_str);
    let traceparent = params.get("traceparent").and_then(Value::as_str);
    let model = params.get("model").and_then(Value::as_str);
    let model_source = params.get("model_source").and_then(Value::as_str);
    let outcome = agent.chat_stream_with_trace_access_model(
        session,
        message,
        &|event| emit(event),
        access,
        traceparent,
        model,
        model_source,
    );
    let final_event = match outcome {
        agent::Outcome::Final {
            session,
            answer,
            steps,
            tokens_in,
            tokens_out,
        } => json!({
            "event": "final",
            "session": session,
            "answer": answer,
            "steps": steps,
            "tokens_in": tokens_in,
            "tokens_out": tokens_out,
        }),
        agent::Outcome::NeedApproval {
            session,
            tool,
            arguments,
            question,
            state_digest,
        } => json!({
            "event": "approval_required",
            "session": session,
            "tool": tool,
            "arguments": arguments,
            "question": question,
            "state_digest": state_digest,
        }),
        agent::Outcome::UserQuestion {
            session,
            question,
            options,
        } => json!({
            "event": "user_question",
            "session": session,
            "question": question,
            "options": options,
        }),
        agent::Outcome::Error { session, message } => json!({
            "event": "error",
            "session": session,
            "message": message,
        }),
        agent::Outcome::ActionResult {
            session,
            action,
            result,
        } => json!({
            "event": "action_result",
            "session": session,
            "action": action,
            "result": result,
        }),
        agent::Outcome::Cancelled { session } => json!({
            "event": "cancelled",
            "session": session,
        }),
    };
    emit(final_event);
}

fn handle_line(line: &str, agent: &Agent, peer_uid: Option<u32>) -> String {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => return error(Value::Null, -32700, format!("parse error: {err}")),
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "chat" => {
            let Some(message) = params.get("message").and_then(Value::as_str) else {
                return error(id, -32602, "chat requires params.message".to_string());
            };
            let session = params
                .get("session")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let access = params.get("access").and_then(Value::as_str);
            let traceparent = params.get("traceparent").and_then(Value::as_str);
            let model = params.get("model").and_then(Value::as_str);
            let model_source = params.get("model_source").and_then(Value::as_str);
            ok(
                id,
                agent
                    .chat_with_trace_access_model(
                        session,
                        message,
                        access,
                        traceparent,
                        model,
                        model_source,
                    )
                    .as_json(),
            )
        }
        "approve" => {
            if peer_uid != Some(0) {
                return error(
                    id,
                    -32003,
                    "approval requires the console/root principal".to_string(),
                );
            }
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return error(id, -32602, "approve requires params.session".to_string());
            };
            let allow = params
                .get("allow")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let state_digest = params.get("state_digest").and_then(Value::as_str);
            let scope = params.get("scope").and_then(Value::as_str);
            ok(
                id,
                agent
                    .approve_with_scope(session, allow, state_digest, scope)
                    .as_json(),
            )
        }
        "answer" => {
            // The answer resumes a blocked `ask_user`. Like approvals it is a
            // console/UI decision, not something an agent may forge for itself.
            if peer_uid != Some(0) {
                return error(
                    id,
                    -32003,
                    "answer requires the console/root principal".to_string(),
                );
            }
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return error(id, -32602, "answer requires params.session".to_string());
            };
            let Some(answer) = params.get("answer").and_then(Value::as_str) else {
                return error(id, -32602, "answer requires params.answer".to_string());
            };
            match agent::answer_question(session, answer) {
                Ok(value) => ok(id, value),
                Err(err) => error(id, -32000, err),
            }
        }
        "pending" => {
            let session = params.get("session").and_then(Value::as_str);
            ok(id, agent.pending_json(session))
        }
        "ui_action" => {
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return error(id, -32602, "ui_action requires params.session".to_string());
            };
            let Some(action) = params.get("action").and_then(Value::as_str) else {
                return error(id, -32602, "ui_action requires params.action".to_string());
            };
            let target = params
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("tool");
            if target != "tool" && target != "source" {
                return error(
                    id,
                    -32602,
                    "ui_action target must be tool or source".to_string(),
                );
            }
            let tool = params.get("tool").and_then(Value::as_str).unwrap_or(action);
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let context = params.get("context").cloned().unwrap_or_else(|| json!({}));
            if !context.is_object() {
                return error(
                    id,
                    -32602,
                    "ui_action context must be an object".to_string(),
                );
            }
            let explicit = params
                .get("requires_approval")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let source = params.get("source").cloned();
            ok(
                id,
                agent.ui_action(
                    session,
                    action,
                    target,
                    tool,
                    &arguments,
                    &context,
                    source.as_ref(),
                    explicit,
                ),
            )
        }
        "source_call" => {
            let session = params
                .get("session")
                .and_then(Value::as_str)
                .unwrap_or("ui-source");
            let source = params.get("source").cloned().unwrap_or_else(|| json!({}));
            let context = params.get("context").cloned().unwrap_or_else(|| json!({}));
            ok(id, agent.source_call(session, &source, &context))
        }
        "set_access" => {
            let session = params.get("session").and_then(Value::as_str);
            let Some(access) = params.get("access").and_then(Value::as_str) else {
                return error(id, -32602, "set_access requires params.access".to_string());
            };
            match agent.set_access(session, access) {
                Ok(mode) => ok(id, json!({"access": mode.as_str()})),
                Err(err) => error(id, -32602, err),
            }
        }
        "grants" => {
            let session = params.get("session").and_then(Value::as_str);
            ok(id, agent.grants_json(session))
        }
        "grants.revoke" => {
            if peer_uid != Some(0) {
                return error(
                    id,
                    -32003,
                    "grant revocation requires the console/root principal".to_string(),
                );
            }
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return error(
                    id,
                    -32602,
                    "grants.revoke requires params.session".to_string(),
                );
            };
            let tool = params.get("tool").and_then(Value::as_str);
            ok(id, agent.revoke_grant(session, tool))
        }
        "session.active" | "session.running" => {
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return error(
                    id,
                    -32602,
                    "session.active requires params.session".to_string(),
                );
            };
            if let Err(err) = harnessos_llm_config::validate_session_id(session) {
                return error(id, -32602, err);
            }
            let active = agent.session_active(session);
            ok(
                id,
                json!({
                    "active": active,
                    "session": session,
                    "api_version": 1,
                }),
            )
        }
        "session.cancel" | "cancel" => {
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return error(
                    id,
                    -32602,
                    "session.cancel requires params.session".to_string(),
                );
            };
            if let Err(err) = harnessos_llm_config::validate_session_id(session) {
                return error(id, -32602, err);
            }
            let cancelled = agent.cancel_session(session);
            ok(
                id,
                json!({
                    "cancelled": cancelled,
                    "session": session,
                    "api_version": 1,
                }),
            )
        }
        "status" => ok(
            id,
            json!({
                "pid": std::process::id(),
                "model": agent.config.model.name,
                "llm": agent.llm_addr,
                "tools": agent.config.tools_enabled,
                "sessions": agent.sessions(),
                "pending": agent.pending(),
                "grants": agent.grants_total(),
                "autonomy": agent.config.autonomy,
            }),
        ),
        // Direct, single tool call from an operator surface (the UI). Tools in
        // `require_approval` are refused: only the console/root principal can
        // approve them, and this call has no approver.
        "call_tool" => {
            let session = params.get("session").and_then(Value::as_str);
            let tool = params.get("tool").and_then(Value::as_str);
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match (session, tool) {
                (Some(session), Some(tool)) => {
                    ok(id, agent.call_tool_direct(session, tool, &arguments))
                }
                _ => error(
                    id,
                    -32602,
                    "call_tool requires params.session and params.tool".to_string(),
                ),
            }
        }
        "eval" => {
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
            ok(id, agent.eval(limit))
        }
        "scope" => {
            let session = params.get("session").and_then(Value::as_str);
            match agent.visible_tools(session) {
                Ok(tools) => ok(id, json!({ "tools": tools })),
                Err(err) => error(id, -32000, err),
            }
        }
        "ping" => ok(id, json!({ "pong": true })),
        "" => error(id, -32600, "missing method".to_string()),
        other => error(id, -32601, format!("method not found: {other}")),
    }
}

fn ok(id: Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn error(id: Value, code: i64, message: String) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_enabled_expands_before_allowed_tools_intersection() {
        let mut config = harnessos_config::Config {
            tools_enabled: vec!["*".to_string()],
            ..Default::default()
        };
        let allowed = vec![
            "fs.read".to_string(),
            "app.verify".to_string(),
            "agent.define".to_string(),
            "mcp.*".to_string(),
        ];
        apply_allowed_tools(&mut config, &allowed);
        assert!(config.tools_enabled.iter().any(|tool| tool == "fs.read"));
        assert!(config.tools_enabled.iter().any(|tool| tool == "app.verify"));
        assert!(config
            .tools_enabled
            .iter()
            .any(|tool| tool == "agent.define"));
        assert!(!config.tools_enabled.iter().any(|tool| tool == "bash"));
        assert!(!config.tools_enabled.iter().any(|tool| tool == "*"));
        assert!(config.tools_enabled.iter().any(|tool| tool == "mcp.*"));
    }
}
