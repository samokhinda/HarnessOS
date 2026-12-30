//! P1 read-only HarnessOS UI.
//!
//! Unprivileged loopback HTTP server. It never opens control/agent sockets
//! directly; all system data comes from the fixed-allowlist
//! `harnessui-broker`. The browser receives a short-lived per-boot token.

// Logging must never panic: the daemon is built with `panic = "abort"` and a
// full filesystem turns `println!`/`eprintln!` into ENOSPC -> abort. These
// macros ignore write errors so the UI keeps serving.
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
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod agui;

const DEFAULT_LISTEN: &str = "127.0.0.1:8090";
const DEFAULT_BROKER: &str = "/run/harness/ui-broker.sock";
const DEFAULT_TOKEN: &str = "/run/harness/ui.token";
const MAX_HEADER: usize = 16 * 1024;
const MAX_WRITE_BODY: usize = 4 * 1024;
const LOGIN_ATTEMPT_LIMIT_PER_MINUTE: usize = 10;

fn main() -> ExitCode {
    let mut listen = env::var("HARNESS_UI_LISTEN").unwrap_or_else(|_| DEFAULT_LISTEN.to_string());
    let mut broker = env::var("HARNESS_UI_BROKER").unwrap_or_else(|_| DEFAULT_BROKER.to_string());
    let mut token_file = env::var("HARNESS_UI_TOKEN").unwrap_or_else(|_| DEFAULT_TOKEN.to_string());
    let args: Vec<String> = env::args().skip(1).collect();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--listen" => {
                index += 1;
                listen = args.get(index).cloned().unwrap_or_else(|| listen.clone());
            }
            "--broker" => {
                index += 1;
                broker = args.get(index).cloned().unwrap_or_else(|| broker.clone());
            }
            "--token-file" => {
                index += 1;
                token_file = args
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| token_file.clone());
            }
            "--print-html" => {
                print!("{}", index_html());
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("harnessui [--listen 127.0.0.1:8090] [--broker PATH] [--token-file PATH]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("harnessui: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }
    // harnessd starts broker and UI together; wait briefly for the broker to
    // publish the per-boot token instead of burning a supervisor restart.
    let mut token = None;
    for _ in 0..50 {
        match fs::read_to_string(&token_file) {
            Ok(value) if !value.trim().is_empty() => {
                token = Some(value.trim().to_string());
                break;
            }
            Ok(_) | Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    let Some(token) = token else {
        eprintln!("harnessui: token file {token_file} is not ready");
        return ExitCode::FAILURE;
    };
    let listener = match TcpListener::bind(&listen) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("harnessui: bind {listen}: {err}");
            return ExitCode::FAILURE;
        }
    };
    println!("harnessui: http://{listen}/ (token file: {token_file})");
    let state = Arc::new(UiState::default());
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let token = token.clone();
                let broker = broker.clone();
                let state = Arc::clone(&state);
                std::thread::spawn(move || handle_connection(stream, &token, &broker, &state));
            }
            Err(err) => eprintln!("harnessui: accept: {err}"),
        }
    }
    ExitCode::SUCCESS
}

#[derive(Default)]
struct UiState {
    events: Mutex<std::collections::HashMap<String, Vec<(u64, String)>>>,
    next_run: Mutex<u64>,
    /// Epoch seconds of recent mutating actions (rate limit).
    actions: Mutex<Vec<u64>>,
    /// Separate budget for desktop window lifecycle (spawn/stop/restart):
    /// opening and closing apps is normal OS navigation, not a rare config edit.
    lifecycle_actions: Mutex<Vec<u64>>,
    /// Budget for app-owned UI actions (MCP/A2UI refresh loops and widgets);
    /// dashboards legitimately poll more often than operator config edits.
    app_actions: Mutex<Vec<u64>>,
    /// Rate limit for unauthenticated login attempts.
    login_attempts: Mutex<Vec<u64>>,
}

fn handle_connection(mut stream: TcpStream, token: &str, broker: &str, state: &Arc<UiState>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let mut content_length = 0usize;
    let mut header_token = None;
    let mut cookie_token = None;
    let mut origin = None;
    let mut host_header = None;
    let mut action_header = None;
    let mut headers = 0usize;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).unwrap_or(0);
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        headers += read;
        if headers > MAX_HEADER {
            let _ = respond(&mut stream, 431, "text/plain", "headers too large");
            return;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("x-harnessui-token:") {
            header_token = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("x-harness-ui-action:") {
            action_header = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("origin:") {
            origin = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("host:") {
            host_header = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("cookie:") {
            for part in value.split(';') {
                let part = part.trim();
                if let Some(value) = part.strip_prefix("harnessui_token=") {
                    cookie_token = Some(value.to_string());
                }
            }
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_length.min(64 * 1024)];
    if !body.is_empty() {
        let _ = reader.read_exact(&mut body);
    }

    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query_token = query.split('&').find_map(|item| {
        item.strip_prefix("token=")
            .map(|value| value.replace("%3D", "="))
    });
    let authorized = header_token.as_deref() == Some(token)
        || cookie_token.as_deref() == Some(token)
        || query_token.as_deref() == Some(token);

    if path.starts_with("/api/ui/app/") {
        serve_ui_app(&mut stream, path, query);
        return;
    }
    if let Some(origin) = origin.as_deref() {
        // CSRF guard: the Origin must match the address the browser used.
        // A hardcoded :8090 rejected documented UI_PORT overrides and QEMU
        // hostfwd ports; comparing to Host keeps the check meaningful while
        // working through any forwarded port.
        let same_as_host = host_header.as_deref().is_some_and(|host| {
            origin == format!("http://{host}") || origin == format!("https://{host}")
        });
        if !same_as_host && origin != "http://127.0.0.1:8090" && origin != "http://localhost:8090" {
            let _ = respond(&mut stream, 403, "text/plain", "origin rejected");
            return;
        }
    }
    if method != "GET"
        && !(method == "DELETE" && path == "/api/skills")
        && !(method == "POST"
            && (path == "/api/agui"
                || path == "/api/agui/cancel"
                || path == "/api/login"
                || path == "/api/logout"
                || path == "/api/models/active"
                || path == "/api/models/add"
                || path == "/api/models/profile"
                || path == "/api/models/local"
                || path == "/api/models/thinking"
                || path == "/api/agents/restart"
                || path == "/api/agents/stop"
                || path == "/api/agents/model"
                || path == "/api/sessions/create"
                || path == "/api/sessions/model"
                || path == "/api/sessions/goal"
                || path == "/api/sessions/options"
                || path == "/api/agents/update"
                || path == "/api/agents/network"
                || path == "/api/agents/skills"
                || path == "/api/agents/policy"
                || path == "/api/skills"
                || path == "/api/access"
                || path == "/api/agents/create"
                || path == "/api/agents/ui/action"
                || path == "/api/agents/ui/tool"
                || path == "/api/agents/ui/validate"
                || path == "/api/agents/promote"
                || path == "/api/agents/use"
                || path == "/api/agents/spawn"
                || path == "/api/agents/remove"
                || path == "/api/agents/grants/revoke"
                || path == "/api/approvals"
                || path == "/api/answer"
                || path == "/api/memory/evict"
                || path == "/api/grants/revoke"
                || path == "/api/shell"
                || path == "/api/catalog/install"
                || path == "/api/catalog/rollback"
                || path == "/api/catalog/remove"
                || path == "/api/packages/install"
                || path == "/api/packages/update"
                || path == "/api/packages/remove"
                || path == "/api/packages/rollback"
                || path == "/api/packages/verify"
                || path == "/api/services/start"
                || path == "/api/services/stop"
                || path == "/api/services/restart"
                || path == "/api/schedules/run-now"
                || path == "/api/schedules/create"
                || path == "/api/schedules/toggle"
                || path == "/api/schedules/remove"
                || path == "/api/tool/call"))
    {
        let _ = respond(&mut stream, 405, "text/plain", "method not allowed");
        return;
    }
    if path == "/api/healthz" {
        let _ = respond(&mut stream, 200, "application/json", r#"{"ok":true}"#);
        return;
    }
    // The SPA login view needs the static shell before a cookie exists. Only
    // these fixed assets (and `/`) are public; every API except healthz/login
    // still requires the token.
    if method == "GET" && is_public_static_path(path) {
        // fall through to the static handlers below
    } else if path == "/api/login" && method == "POST" {
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "login body is too large (max 4096 bytes)",
                "send only {\"token\": \"...\"}",
                None,
            );
            return;
        }
        if !allow_login_attempt(state) {
            respond_api_error(
                &mut stream,
                429,
                "rate_limited",
                "too many login attempts",
                "wait a minute and try again",
                None,
            );
            return;
        }
        let (status, payload) = login_response(token, &body);
        if status == 200 {
            let cookie = format!(
                "Set-Cookie: harnessui_token={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age=86400\r\n"
            );
            let _ = respond_with_headers(
                &mut stream,
                status,
                "application/json",
                &payload.to_string(),
                &cookie,
            );
        } else {
            let _ = respond(
                &mut stream,
                status,
                "application/json",
                &payload.to_string(),
            );
        }
        return;
    } else if path == "/api/logout" && method == "POST" {
        let cookie =
            "Set-Cookie: harnessui_token=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0\r\n";
        let _ = respond_with_headers(
            &mut stream,
            200,
            "application/json",
            r#"{"ok":true}"#,
            cookie,
        );
        return;
    } else if !authorized {
        let _ = respond(&mut stream, 401, "text/plain", "unauthorized");
        return;
    }
    if path == "/api/ui/cap" {
        let _ = respond(
            &mut stream,
            200,
            "application/json",
            &json!({"cap": ui_capability()}).to_string(),
        );
        return;
    }
    if path == "/api/a2ui/catalog" {
        let _ = respond(
            &mut stream,
            200,
            "application/json",
            harnessos_agent_ui::catalog_json(),
        );
        return;
    }
    if path == "/api/skills" && method == "GET" {
        let reply = rpc_params(broker, "skills.catalog", json!({}));
        respond_api_rpc(&mut stream, reply, "check the skills catalog and retry");
        return;
    }
    if path == "/api/skills" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "skills.save", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "send {name, description, content}, then retry",
        );
        return;
    }
    if path == "/api/skills" && method == "DELETE" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "skills.delete", request);
        respond_api_rpc(&mut stream, reply, "send {name}, then retry");
        return;
    }
    if path == "/api/agents/policy" && method == "GET" {
        let id = query_value(query, "id").unwrap_or("");
        let reply = rpc_params(broker, "agent.policy.get", json!({"id": id}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and the developer policy encoding, then retry",
        );
        return;
    }
    if path == "/api/agents/policy" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "agent.policy.set", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "send {id, policy} with boolean/list fields, then retry",
        );
        return;
    }
    if path == "/api/agents/skills" && method == "GET" {
        let id = query_value(query, "id").unwrap_or("");
        let reply = rpc_params(broker, "agent.skills.get", json!({"id": id}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and the skill list, then retry",
        );
        return;
    }
    if path == "/api/agents/skills" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "agent.skills.set", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "use an array of skill names, [] for none, or [\"*\"] for all, then retry",
        );
        return;
    }
    if path == "/api/agents/network" && method == "GET" {
        let id = query_value(query, "id").unwrap_or("");
        let reply = rpc_params(broker, "agent.network.get", json!({"id": id}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and the network allowlist, then retry",
        );
        return;
    }
    if path == "/api/agents/network" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "agent.network.set", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "use host:port entries or * for all resources, then retry",
        );
        return;
    }
    if path == "/api/agents/settings" && method == "GET" {
        let id = query_value(query, "id").unwrap_or("");
        let reply = rpc_params(broker, "agent.settings", json!({"id": id}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/agents/update" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        match rpc_params(broker, "agent.update", request) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/agents/ui" && method == "GET" {
        let id = query_value(query, "id").unwrap_or("");
        let reply = rpc_params(broker, "agent.ui", json!({"id": id}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/agents/ui/validate" && method == "POST" {
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "agent.ui.validate", request);
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/agents/ui/tool" && method == "POST" {
        if let Err((status, reason)) = require_app_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "agent.ui.tool", request);
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/agents/ui/action" && method == "POST" {
        if let Err((status, reason)) = require_app_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "agent.ui.action", request);
        respond_rpc(&mut stream, reply);
        return;
    }
    // Static assets ship inside the binary; the token cookie covers them.
    if path == "/logo-spin.gif" {
        let _ = respond_bytes(
            &mut stream,
            "image/gif",
            include_bytes!("../web/logo-spin.gif"),
        );
        return;
    }
    if path == "/logo-spin-frame.png" {
        let _ = respond_bytes(
            &mut stream,
            "image/png",
            include_bytes!("../web/logo-spin-frame.png"),
        );
        return;
    }
    if path == "/favicon.svg" {
        let _ = respond(
            &mut stream,
            200,
            "image/svg+xml",
            include_str!("../web/favicon.svg"),
        );
        return;
    }
    if path == "/styles.css" {
        let _ = respond(
            &mut stream,
            200,
            "text/css; charset=utf-8",
            include_str!("../web/styles.css"),
        );
        return;
    }
    if path == "/i18n.js" {
        let _ = respond(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            include_str!("../web/i18n.js"),
        );
        return;
    }
    if path == "/a2ui.js" {
        let _ = respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            include_str!("../web/a2ui.js"),
        );
        return;
    }
    if path == "/app.js" {
        let _ = respond(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            include_str!("../web/app.js"),
        );
        return;
    }
    if path == "/api/models/active" && method == "POST" {
        // Mutating action: requires the CSRF-style header and a rate limit, on
        // top of the token cookie and the origin allowlist.
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let profile = request
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match rpc_params(broker, "model.use", json!({"profile": profile})) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/models/add" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        match rpc_params(broker, "model.add", request) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/models/profile" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        match rpc_params(broker, "model.update", request) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/models/local" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        match rpc_params(broker, "model.local", request) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/models/thinking" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let enabled = request
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        match rpc_params(broker, "model.thinking", json!({"enabled": enabled})) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/agents/stop" && method == "POST" {
        if let Err((status, reason)) = require_lifecycle_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let id = request
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match rpc_params(broker, "agent.stop", json!({"id": id})) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/agents/restart" && method == "POST" {
        if let Err((status, reason)) = require_lifecycle_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let id = request
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match rpc_params(broker, "agent.restart", json!({"id": id})) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/agents/tools" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "agent.tools"));
        return;
    }
    if path == "/api/agents/mcp" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "tools.mcp"));
        return;
    }
    if path == "/api/agents/template" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "agent.template"));
        return;
    }
    if path == "/api/agents/grants" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "agent.grants.spawn"));
        return;
    }
    if path == "/api/agents/create" && method == "POST" {
        // Draft or manifest body is passed through verbatim; harnessd
        // compiles, signs and installs after its own validation.
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        match rpc_params(broker, "agent.create", request) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    for (path_name, method_name) in [
        ("/api/agents/promote", "agent.promote"),
        ("/api/agents/use", "agent.use"),
        ("/api/agents/spawn", "agent.spawn"),
        ("/api/agents/remove", "agent.remove"),
        ("/api/agents/grants/revoke", "agent.grants.spawn.revoke"),
    ] {
        if path == path_name && method == "POST" {
            let guard = if path_name == "/api/agents/spawn" {
                require_lifecycle_action
            } else {
                require_action
            };
            if let Err((status, reason)) = guard(&action_header, state) {
                let _ = respond(&mut stream, status, "application/json", reason);
                return;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
            match rpc_params(broker, method_name, request) {
                Ok(value) => {
                    let _ = respond(&mut stream, 200, "application/json", &value.to_string());
                }
                Err(err) => {
                    let _ = respond(
                        &mut stream,
                        400,
                        "application/json",
                        &json!({"error": err}).to_string(),
                    );
                }
            }
            return;
        }
    }
    if path == "/api/access" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let session = request.get("session").and_then(Value::as_str).unwrap_or("");
        let access = request.get("access").and_then(Value::as_str).unwrap_or("");
        let acknowledge = request
            .get("acknowledge")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if access == "full" && !acknowledge {
            respond_api_error(
                &mut stream,
                400,
                "ack_required",
                "full access requires explicit acknowledgement",
                "confirm the risk dialog and resend with acknowledge:true",
                None,
            );
            return;
        }
        let mut params = json!({"session": session, "access": access});
        if let Some(agent) = request.get("agent").and_then(Value::as_str) {
            params["agent"] = json!(agent);
        }
        if acknowledge {
            params["acknowledge"] = json!(true);
        }
        let reply = rpc_params(broker, "agent.access", params);
        respond_api_rpc(
            &mut stream,
            reply,
            "check the session id and the selected agent, then retry",
        );
        return;
    }
    if path == "/api/agents/model" && method == "POST" {
        // Personal model profile of one agent; empty profile clears it.
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let id = request
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let profile = request
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match rpc_params(
            broker,
            "agent.model.set",
            json!({"id": id, "profile": profile}),
        ) {
            Ok(value) => {
                let _ = respond(&mut stream, 200, "application/json", &value.to_string());
            }
            Err(err) => {
                let _ = respond(
                    &mut stream,
                    400,
                    "application/json",
                    &json!({"error": err}).to_string(),
                );
            }
        }
        return;
    }
    if path == "/api/catalog" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "catalog.list"));
        return;
    }
    if path == "/api/catalog/install" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let name = request.get("name").and_then(Value::as_str).unwrap_or("");
        let mode = request
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("install");
        let reply = rpc_params(
            broker,
            "catalog.install",
            json!({"name": name, "mode": mode}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/catalog/rollback" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let id = request.get("id").and_then(Value::as_str).unwrap_or("");
        let reply = rpc_params(broker, "catalog.rollback", json!({"id": id}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/catalog/remove" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let id = request.get("id").and_then(Value::as_str).unwrap_or("");
        let reply = rpc_params(broker, "catalog.remove", json!({"id": id}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/approvals/pending" && method == "GET" {
        let agent = query_value(query, "agent").unwrap_or("");
        let session = query_value(query, "session").unwrap_or("");
        let mut params = json!({"session": session});
        if !agent.is_empty() {
            params["id"] = json!(agent);
        }
        let reply = rpc_params(broker, "approvals.pending", params);
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/approvals" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let session = request.get("session").and_then(Value::as_str).unwrap_or("");
        let state_digest = request
            .get("state_digest")
            .and_then(Value::as_str)
            .unwrap_or("");
        let allow = request
            .get("allow")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let scope = request
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("once");
        let agent = request.get("agent").and_then(Value::as_str);
        let mut params = json!({
            "session": session,
            "allow": allow,
            "state_digest": state_digest,
            "scope": scope,
        });
        if let Some(agent) = agent {
            params["agent"] = json!(agent);
        }
        // The decision resumes the agent's ReAct loop until the next pause or
        // final answer. There is intentionally no read timeout while waiting
        // for the operator's approval to finish.
        let reply = rpc_params_indefinite(broker, "approval.decide", params);
        respond_rpc(&mut stream, reply);
        return;
    }
    // Answer to an agent's `ask_user` question. The agent blocks its own
    // stream while waiting; this is the separate authenticated channel that
    // releases it (the browser cannot use the busy chat composer).
    if path == "/api/answer" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let session = request.get("session").and_then(Value::as_str).unwrap_or("");
        let answer = request.get("answer").and_then(Value::as_str).unwrap_or("");
        let agent = request.get("agent").and_then(Value::as_str);
        let mut params = json!({"session": session, "answer": answer});
        if let Some(agent) = agent {
            params["agent"] = json!(agent);
        }
        let reply = rpc_params(broker, "user.answer", params);
        respond_rpc(&mut stream, reply);
        return;
    }
    // Session grants: the chat header shows active grants and offers revoke.
    if path == "/api/grants" && method == "GET" {
        let session = query_value(query, "session");
        let mut params = json!({});
        if let Some(session) = session {
            params["session"] = json!(session);
        }
        let reply = rpc_params(broker, "grants.list", params);
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/grants/revoke" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let session = request.get("session").and_then(Value::as_str).unwrap_or("");
        let tool = request.get("tool").and_then(Value::as_str);
        let mut params = json!({ "session": session });
        if let Some(tool) = tool {
            params["tool"] = json!(tool);
        }
        let reply = rpc_params(broker, "grants.revoke", params);
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/shell" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let command = request.get("command").and_then(Value::as_str).unwrap_or("");
        let reply = rpc_params_timeout(
            broker,
            "shell.exec",
            json!({"command": command}),
            Duration::from_secs(40),
        );
        if let Err(err) = &reply {
            eprintln!("harnessui: /api/shell: {err}");
        }
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/tool/call" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let session = request.get("session").and_then(Value::as_str).unwrap_or("");
        let tool = request.get("tool").and_then(Value::as_str).unwrap_or("");
        let arguments = request
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let reply = rpc_params(
            broker,
            "tool.call",
            json!({"session": session, "tool": tool, "arguments": arguments}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/events" {
        serve_events(&mut stream, broker);
        return;
    }
    // Read-only chat history: the broker reads the agent's transcript files.
    if path == "/api/sessions" && method == "GET" {
        let agent = query_value(query, "id").unwrap_or("a-assistant");
        let reply = rpc_params(broker, "agent.sessions", json!({"id": agent}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/sessions/model" && method == "GET" {
        let agent = query_value(query, "id").unwrap_or("a-assistant");
        let session = query_value(query, "session").unwrap_or("");
        let reply = rpc_params(
            broker,
            "session.model.get",
            json!({"agent": agent, "session": session}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/sessions/create" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let agent = request.get("agent").and_then(Value::as_str).unwrap_or("");
        let reply = rpc_params(broker, "session.create", json!({"agent": agent}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/sessions/model" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let agent = request.get("agent").and_then(Value::as_str).unwrap_or("");
        let session = request.get("session").and_then(Value::as_str).unwrap_or("");
        let profile = request.get("profile").and_then(Value::as_str).unwrap_or("");
        let reply = rpc_params(
            broker,
            "session.model.set",
            json!({"agent": agent, "session": session, "profile": profile}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/sessions/stats" && method == "GET" {
        let agent = query_value(query, "id")
            .or_else(|| query_value(query, "agent"))
            .unwrap_or("a-assistant");
        let session = query_value(query, "session").unwrap_or("");
        let reply = rpc_params(
            broker,
            "session.stats",
            json!({"agent": agent, "session": session}),
        );
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and session id, then retry",
        );
        return;
    }
    if path == "/api/sessions/goal" && method == "GET" {
        let agent = query_value(query, "id")
            .or_else(|| query_value(query, "agent"))
            .unwrap_or("a-assistant");
        let session = query_value(query, "session").unwrap_or("");
        let reply = rpc_params(
            broker,
            "session.goal.get",
            json!({"agent": agent, "session": session}),
        );
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and session id, then retry",
        );
        return;
    }
    if path == "/api/sessions/goal" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "session.goal.set", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "check the objective/action and the session id, then retry",
        );
        return;
    }
    if path == "/api/sessions/options" && method == "GET" {
        let agent = query_value(query, "id")
            .or_else(|| query_value(query, "agent"))
            .unwrap_or("a-assistant");
        let session = query_value(query, "session").unwrap_or("");
        let reply = rpc_params(
            broker,
            "session.options.get",
            json!({"agent": agent, "session": session}),
        );
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and session id, then retry",
        );
        return;
    }
    if path == "/api/sessions/options" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "session.options.set", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "check the selected profile, effort level and session id, then retry",
        );
        return;
    }
    if path == "/api/agui/cancel" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "agui.cancel", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and session id, then retry",
        );
        return;
    }
    if path == "/api/memory/list" && method == "GET" {
        let agent = query_value(query, "agent").unwrap_or("a-assistant");
        let scope = query_value(query, "scope");
        let q = query_value(query, "q");
        let limit = query_value(query, "limit")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(50);
        let reply = rpc_params(
            broker,
            "memory.list",
            json!({"agent": agent, "scope": scope, "q": q, "limit": limit}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/memory/evict" && method == "POST" {
        if let Err((status, reason)) = require_action(&action_header, state) {
            let _ = respond(&mut stream, status, "application/json", reason);
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let agent = request
            .get("agent")
            .and_then(Value::as_str)
            .unwrap_or("a-assistant");
        let scope = request
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("session");
        let keep = request.get("keep").and_then(Value::as_u64).unwrap_or(50);
        let reply = rpc_params(
            broker,
            "memory.evict",
            json!({"agent": agent, "scope": scope, "keep": keep}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/memory/show" && method == "GET" {
        let agent = query_value(query, "agent").unwrap_or("a-assistant");
        let id = query_value(query, "id").unwrap_or("");
        let reply = rpc_params(broker, "memory.show", json!({"agent": agent, "id": id}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/memory/stats" && method == "GET" {
        let agent = query_value(query, "agent").unwrap_or("a-assistant");
        let reply = rpc_params(broker, "memory.stats", json!({"agent": agent}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/sessions/active" && method == "GET" {
        let agent = query_value(query, "id").unwrap_or("a-assistant");
        let session = query_value(query, "session").unwrap_or("");
        let reply = rpc_params(
            broker,
            "session.active",
            json!({"agent": agent, "session": session}),
        );
        respond_api_rpc(
            &mut stream,
            reply,
            "check the agent id and session id, then retry",
        );
        return;
    }
    if path == "/api/sessions/events" && method == "GET" {
        let agent = query_value(query, "id").unwrap_or("a-assistant");
        let session = query_value(query, "session").unwrap_or("");
        let limit = query_value(query, "limit")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(200);
        let reply = rpc_params(
            broker,
            "agent.transcript",
            json!({"id": agent, "session": session, "limit": limit}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/agui" && method == "POST" {
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let message = request.get("message").and_then(Value::as_str).unwrap_or("");
        let session = request.get("session").and_then(Value::as_str);
        let agent = request.get("agent").and_then(Value::as_str);
        let access = request.get("access").and_then(Value::as_str);
        serve_agui(&mut stream, broker, message, session, agent, access, state);
        return;
    }
    if path == "/api/agui/events" && method == "GET" {
        let run = query.split('&').find_map(|item| item.strip_prefix("run="));
        let last = query
            .split('&')
            .find_map(|item| item.strip_prefix("last_event_id="))
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        serve_agui_replay(&mut stream, run.unwrap_or(""), last, state);
        return;
    }
    if path == "/" {
        if query_token.as_deref() == Some(token)
            || (cookie_token.is_none() && header_token.as_deref() == Some(token))
        {
            let cookie = format!(
                "Set-Cookie: harnessui_token={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age=86400\r\n"
            );
            let _ = respond_with_headers(
                &mut stream,
                303,
                "text/plain; charset=utf-8",
                "",
                &(cookie + "Location: /\r\n"),
            );
            return;
        }
        let _ = respond(&mut stream, 200, "text/html; charset=utf-8", index_html());
        return;
    }
    if path == "/api/status" {
        let value = status(broker);
        let _ = respond(&mut stream, 200, "application/json", &value.to_string());
        return;
    }
    if path == "/api/trace" {
        let agent = query_value(query, "agent").unwrap_or("");
        let session = query_value(query, "session").unwrap_or("");
        let limit = query_value(query, "limit")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(200);
        let reply = rpc_params(
            broker,
            "trace.recent",
            json!({"agent": agent, "session": session, "limit": limit}),
        );
        respond_rpc(&mut stream, reply);
        return;
    }
    // Read-only administration: service logs, the audit chain, harness.toml.
    if path == "/api/logs" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "logs.list"));
        return;
    }
    if path == "/api/logs/tail" && method == "GET" {
        let name = query_value(query, "name").unwrap_or("");
        let lines = query_value(query, "lines")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(200);
        let reply = rpc_params(broker, "logs.tail", json!({"name": name, "lines": lines}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/audit" && method == "GET" {
        let lines = query_value(query, "lines")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(50);
        let reply = rpc_params(broker, "audit.tail", json!({"lines": lines}));
        respond_rpc(&mut stream, reply);
        return;
    }
    if path == "/api/audit/verify" && method == "GET" {
        let reply = rpc_params(broker, "audit.verify", json!({}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check the audit log/service state, then retry",
        );
        return;
    }
    if path == "/api/ssh" && method == "GET" {
        let reply = rpc_params(broker, "ssh.status", json!({}));
        respond_api_rpc(&mut stream, reply, "check sshd/service state, then retry");
        return;
    }
    if path == "/api/trust/status" && method == "GET" {
        let reply = rpc_params(broker, "trust.status", json!({}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check harnessd trust store state, then retry",
        );
        return;
    }
    if path == "/api/trust" && method == "GET" {
        let reply = rpc_params(broker, "trust.list", json!({}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check harnessd trust store state, then retry",
        );
        return;
    }
    if path == "/api/packages" && method == "GET" {
        let reply = rpc_params(broker, "packages.list", json!({}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check harnessd package state, then retry",
        );
        return;
    }
    if path == "/api/packages/verify" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "packages.verify", request);
        respond_api_rpc(
            &mut stream,
            reply,
            "check the package kind and name/path, then retry",
        );
        return;
    }
    for (path_name, method_name) in [
        ("/api/packages/install", "packages.install"),
        ("/api/packages/update", "packages.update"),
        ("/api/packages/remove", "packages.remove"),
        ("/api/packages/rollback", "packages.rollback"),
        ("/api/schedules/create", "schedule.create"),
        ("/api/schedules/toggle", "schedule.toggle"),
        ("/api/schedules/remove", "schedule.remove"),
        ("/api/services/start", "service.start"),
        ("/api/services/stop", "service.stop"),
        ("/api/services/restart", "service.restart"),
    ] {
        if path == path_name && method == "POST" {
            if !require_api_action(&mut stream, &action_header, state) {
                return;
            }
            if content_length > MAX_WRITE_BODY {
                respond_api_error(
                    &mut stream,
                    413,
                    "body_too_large",
                    "request body is too large (max 4096 bytes)",
                    "send a compact JSON body",
                    None,
                );
                return;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
            let reply = rpc_params(broker, method_name, request);
            respond_api_rpc(
                &mut stream,
                reply,
                "check the request fields and package/schedule state, then retry",
            );
            return;
        }
    }
    if path == "/api/schedules" && method == "GET" {
        let reply = rpc_params(broker, "schedule.list", json!({}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check harnessd schedule state, then retry",
        );
        return;
    }
    if path == "/api/schedules/run-now" && method == "POST" {
        if !require_api_action(&mut stream, &action_header, state) {
            return;
        }
        if content_length > MAX_WRITE_BODY {
            respond_api_error(
                &mut stream,
                413,
                "body_too_large",
                "request body is too large (max 4096 bytes)",
                "send a compact JSON body",
                None,
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
        let reply = rpc_params(broker, "schedule.run-now", request);
        respond_api_rpc(&mut stream, reply, "provide a non-empty prompt and retry");
        return;
    }
    if path == "/api/services" && method == "GET" {
        let reply = rpc_params(broker, "services.list", json!({}));
        respond_api_rpc(
            &mut stream,
            reply,
            "check harnessd service state, then retry",
        );
        return;
    }
    if path == "/api/services/logs" && method == "GET" {
        let name = query_value(query, "name").unwrap_or("");
        if name.is_empty() {
            respond_api_error(
                &mut stream,
                400,
                "invalid_name",
                "log name is required",
                "use a log name from /api/logs, for example harnessd.log, or agent+name for an app service",
                None,
            );
            return;
        }
        let lines = query_value(query, "lines")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(200);
        let agent = query_value(query, "agent").unwrap_or("");
        let reply = rpc_params(
            broker,
            "services.log",
            json!({"agent": agent, "name": name, "lines": lines}),
        );
        respond_api_rpc(
            &mut stream,
            reply,
            "check the log name/agent against /api/services and /api/logs, then retry",
        );
        return;
    }
    if path == "/api/config" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "config.snapshot"));
        return;
    }
    // Read-only system agents panel: the broker owns the socket probing and
    // harnessd supervisor merge; the UI never opens a role socket itself.
    if path == "/api/system/status" && method == "GET" {
        respond_rpc(&mut stream, rpc(broker, "system.status"));
        return;
    }
    let _ = respond(&mut stream, 404, "text/plain", "not found");
}

fn serve_agui(
    stream: &mut TcpStream,
    broker: &str,
    message: &str,
    session: Option<&str>,
    agent: Option<&str>,
    access: Option<&str>,
    state: &Arc<UiState>,
) {
    if message.trim().is_empty() {
        let _ = respond(
            stream,
            400,
            "application/json",
            r#"{"error":"message required"}"#,
        );
        return;
    }
    let run_id = {
        let mut next = state
            .next_run
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *next += 1;
        format!("run-{}-{}", std::process::id(), *next)
    };
    let mut thread_id = session.unwrap_or("new").to_string();
    let message_id = format!("msg-{run_id}");
    let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\nX-Content-Type-Options: nosniff\r\n\r\n";
    if stream.write_all(headers.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }
    let mut params = json!({"message": message});
    if let Some(session) = session {
        params["session"] = json!(session);
    }
    if let Some(agent) = agent {
        params["agent"] = json!(agent);
    }
    if let Some(access) = access {
        params["access"] = json!(access);
    }
    let request = json!({"jsonrpc":"2.0","id":1,"method":"agent.stream","params":params});
    let Ok(upstream) = UnixStream::connect(broker) else {
        emit_agui_error(stream, &run_id, &thread_id, "broker unavailable");
        return;
    };
    let _ = upstream.set_read_timeout(Some(Duration::from_secs(3600)));
    let Ok(mut writer) = upstream.try_clone() else {
        return;
    };
    if writer.write_all(format!("{request}\n").as_bytes()).is_err() {
        emit_agui_error(stream, &run_id, &thread_id, "broker write failed");
        return;
    }
    let _ = writer.flush();
    let mut reader = BufReader::new(upstream);
    let mut seq = 0u64;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err) => {
                emit_agui_error(stream, &run_id, &thread_id, &format!("agent stream: {err}"));
                break;
            }
        }
        let Ok(internal) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let mut mapper = agui::Mapper {
            run_id: &run_id,
            thread_id: thread_id.clone(),
            message_id: &message_id,
        };
        // The first stream event carries the session agentd actually uses
        // (a new one when the UI had none); report that back to the client.
        mapper.adopt_session(&internal);
        thread_id = mapper.thread_id.clone();
        for event in mapper.map(&internal) {
            seq += 1;
            let payload = event.to_string();
            let frame = format!("id: {seq}\nevent: agui\ndata: {payload}\n\n");
            if stream.write_all(frame.as_bytes()).is_err() || stream.flush().is_err() {
                return;
            }
            if let Ok(mut events) = state.events.lock() {
                let buffer = events.entry(run_id.clone()).or_default();
                buffer.push((seq, payload));
                if buffer.len() > 5000 {
                    buffer.remove(0);
                }
            }
        }
    }
}

fn serve_agui_replay(stream: &mut TcpStream, run: &str, last: u64, state: &Arc<UiState>) {
    let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\nX-Content-Type-Options: nosniff\r\n\r\n";
    let _ = stream.write_all(headers.as_bytes());
    let events = state
        .events
        .lock()
        .ok()
        .and_then(|events| events.get(run).cloned())
        .unwrap_or_default();
    for (id, data) in events {
        if id <= last {
            continue;
        }
        let frame = format!("id: {id}\nevent: agui\ndata: {data}\n\n");
        if stream.write_all(frame.as_bytes()).is_err() {
            return;
        }
    }
    let _ = stream.write_all(b": replay-end\n\n");
    let _ = stream.flush();
}

fn emit_agui_error(stream: &mut TcpStream, run_id: &str, thread_id: &str, message: &str) {
    let payload = json!({
        "type": "RUN_ERROR",
        "threadId": thread_id,
        "runId": run_id,
        "message": message
    });
    let _ = stream.write_all(format!("id: 1\nevent: agui\ndata: {payload}\n\n").as_bytes());
    let _ = stream.flush();
}

fn serve_events(stream: &mut TcpStream, broker: &str) {
    let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\nX-Content-Type-Options: nosniff\r\n\r\n";
    if stream.write_all(headers.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }
    let mut seq = 0u64;
    loop {
        let value = status(broker);
        seq = seq.saturating_add(1);
        let event = format!("id: {seq}\nevent: status\ndata: {}\n\n", value);
        if stream.write_all(event.as_bytes()).is_err() || stream.flush().is_err() {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn status(broker: &str) -> Value {
    // Read the four status slices in parallel with a short deadline. A single
    // starting service must not hold the boot screen for tens of seconds:
    // the UI can show the pending step and retry while harnessd comes up.
    let call = |method: &'static str| {
        let socket = broker.to_string();
        std::thread::spawn(move || {
            rpc_params_timeout(&socket, method, json!({}), Duration::from_secs(2))
        })
    };
    let harness_call = call("harness.status");
    let default_call = call("agent.default");
    let catalog_call = call("agent.catalog");
    let models_call = call("models.list");
    let finish = |call: std::thread::JoinHandle<Result<Value, String>>| match call.join() {
        Ok(Ok(value)) => value,
        Ok(Err(err)) => json!({"error": err}),
        Err(_) => json!({"error": "status worker panicked"}),
    };
    let harness = finish(harness_call);
    let default_agent = finish(default_call);
    let catalog = finish(catalog_call);
    let models = finish(models_call);
    let effective = effective_model(&harness, &default_agent, &models);
    json!({
        "harness": harness,
        "default_agent": default_agent,
        "catalog": catalog,
        "models": models,
        "effective_model": effective
    })
}

fn effective_model(harness: &Value, default_agent: &Value, models: &Value) -> Value {
    let default_id = default_agent
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let acb = harness
        .get("agents")
        .and_then(Value::as_array)
        .and_then(|agents| {
            agents.iter().find(|record| {
                record
                    .get("acb")
                    .and_then(|acb| acb.get("id"))
                    .and_then(Value::as_str)
                    == Some(default_id)
            })
        })
        .and_then(|record| record.get("acb"));
    let max_tokens = acb
        .and_then(|acb| acb.get("model"))
        .and_then(|model| model.get("max_tokens"))
        .cloned();
    // harnessd resolved the profile it actually launches the agent with
    // (per-agent setting -> system active profile -> manifest pin). Trust it
    // instead of guessing from the ACB, which only carries the manifest pin.
    if let Some(resolved) = harness
        .get("model_resolution")
        .filter(|value| !value.is_null())
    {
        return json!({
            "agent": resolved.get("agent").cloned().unwrap_or_else(|| json!(default_id)),
            "requested": resolved.get("manifest_profile").cloned().unwrap_or(Value::Null),
            "selected": resolved.get("profile").cloned().unwrap_or(Value::Null),
            "source": resolved.get("source").cloned().unwrap_or(Value::Null),
            "kind": resolved.get("kind").cloned().unwrap_or(Value::Null),
            "model": resolved.get("model").cloned().unwrap_or(Value::Null),
            "data_egress": resolved.get("data_egress").cloned().unwrap_or(Value::Null),
            "thinking": resolved.get("thinking").cloned().unwrap_or(Value::Null),
            "max_tokens": max_tokens,
        });
    }
    let requested = acb
        .and_then(|acb| acb.get("model"))
        .and_then(|model| model.get("profile"))
        .and_then(Value::as_str);
    let active = models.get("active").and_then(Value::as_str);
    let profiles = models
        .get("profiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let requested_profile = requested.and_then(|name| {
        profiles
            .iter()
            .find(|profile| profile.get("name").and_then(Value::as_str) == Some(name))
    });
    let selected = requested_profile.or_else(|| {
        active.and_then(|name| {
            profiles
                .iter()
                .find(|profile| profile.get("name").and_then(Value::as_str) == Some(name))
        })
    });
    json!({
        "agent": default_id,
        "requested": requested,
        "selected": selected.and_then(|p| p.get("name")).cloned().or_else(|| active.map(|v| json!(v))),
        "source": if requested_profile.is_some() { "per-agent" } else { "active-fallback" },
        "kind": selected.and_then(|p| p.get("kind")).cloned(),
        "data_egress": selected.and_then(|p| p.get("data_egress")).cloned(),
        "thinking": selected.and_then(|p| p.get("thinking")).cloned(),
        "supports_effort": selected.and_then(|p| p.get("supports_effort")).cloned(),
        "context_window": selected.and_then(|p| p.get("context_window")).cloned(),
        "options": selected.and_then(|p| p.get("options")).cloned(),
        "max_tokens": max_tokens
    })
}

fn rpc(socket: &str, method: &str) -> Result<Value, String> {
    rpc_params(socket, method, json!({}))
}

/// Static shell assets that the browser may load before login. The SPA itself
/// shows the login view when API calls return 401; the token never appears in
/// these files.
fn is_public_static_path(path: &str) -> bool {
    matches!(
        path,
        "/" | "/styles.css"
            | "/app.js"
            | "/i18n.js"
            | "/a2ui.js"
            | "/favicon.svg"
            | "/logo-spin.gif"
            | "/logo-spin-frame.png"
    )
}

fn allow_login_attempt(state: &Arc<UiState>) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let Ok(mut attempts) = state.login_attempts.lock() else {
        return false;
    };
    attempts.retain(|stamp| now.saturating_sub(*stamp) < 60);
    if attempts.len() >= LOGIN_ATTEMPT_LIMIT_PER_MINUTE {
        return false;
    }
    attempts.push(now);
    true
}

fn constant_time_eq(expected: &str, supplied: &str) -> bool {
    let left = expected.as_bytes();
    let right = supplied.as_bytes();
    let mut diff = left.len() ^ right.len();
    let length = left.len().max(right.len());
    for index in 0..length {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        diff |= usize::from(a ^ b);
    }
    diff == 0
}

/// Validate the JSON login body against the per-boot token. Kept pure so the
/// accept/reject path is unit-tested without a socket.
fn login_response(expected_token: &str, body: &[u8]) -> (u16, Value) {
    let request: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(_) => {
            return (
                400,
                json!({
                    "code": "invalid_request",
                    "message": "login body is not valid JSON",
                    "hint": "send {\"token\": \"...\"}",
                }),
            )
        }
    };
    let supplied = request.get("token").and_then(Value::as_str).unwrap_or("");
    if !supplied.is_empty() && constant_time_eq(expected_token, supplied) {
        (200, json!({"ok": true}))
    } else {
        (
            401,
            json!({
                "code": "invalid_token",
                "message": "токен неверный или устарел",
                "hint": "возьмите токен в гостевой консоли: cat /run/harness/ui.token",
            }),
        )
    }
}

fn api_error_json(
    code: &str,
    message: impl Into<String>,
    hint: impl Into<String>,
    details: Option<Value>,
) -> Value {
    let mut value = json!({
        "code": code,
        "message": message.into(),
        "hint": hint.into(),
    });
    if let Some(details) = details {
        value["details"] = details;
    }
    value
}

fn respond_api_error(
    stream: &mut TcpStream,
    status: u16,
    code: &str,
    message: impl Into<String>,
    hint: impl Into<String>,
    details: Option<Value>,
) {
    let body = api_error_json(code, message, hint, details).to_string();
    let _ = respond(stream, status, "application/json", &body);
}

fn with_api_version(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.insert("api_version".to_string(), json!(1));
    }
    value
}

/// Map a broker error string onto the unified browser-facing error contract
/// while keeping a sensible HTTP status for each failure class.
fn classify_api_error(err: &str) -> (u16, &'static str) {
    let lower = err.to_ascii_lowercase();
    if lower.contains("ack_required") {
        return (400, "ack_required");
    }
    for code in [
        "missing_signature",
        "unknown_key",
        "revoked_key",
        "digest_mismatch",
        "bad_signature",
        "wrong_kind",
        "unsupported_version",
    ] {
        if lower.contains(code) {
            return (400, code);
        }
    }
    if err.contains("invalid agent id") {
        return (400, "invalid_agent");
    }
    if err.contains("invalid session id") {
        return (400, "invalid_session");
    }
    if lower.contains("invalid profile")
        || lower.contains("unknown profile")
        || lower.contains("unknown model")
        || lower.contains("invalid model")
        || lower.contains("invalid effort")
        || lower.contains("effort is not supported")
        || lower.contains("invalid package kind")
        || lower.contains("invalid package name")
        || lower.contains("invalid package path")
    {
        return (400, "invalid_request");
    }
    if lower.contains("unavailable")
        || lower.contains("cannot connect")
        || lower.contains("read control")
        || lower.contains("write control")
        || lower.contains("connect to")
        || lower.contains("broker")
    {
        return (502, "upstream_unavailable");
    }
    if lower.contains("not found")
        || lower.contains("unknown session")
        || lower.contains("no goal")
        || lower.contains("unknown schedule")
    {
        return (404, "not_found");
    }
    (400, "request_failed")
}

fn respond_api_rpc(stream: &mut TcpStream, reply: Result<Value, String>, hint: &str) {
    match reply {
        Ok(value) => {
            let body = with_api_version(value).to_string();
            let _ = respond(stream, 200, "application/json", &body);
        }
        Err(err) => {
            let (status, code) = classify_api_error(&err);
            respond_api_error(stream, status, code, err, hint, None);
        }
    }
}

const ACTION_LIMIT_PER_MINUTE: usize = 10;
const LIFECYCLE_ACTION_LIMIT_PER_MINUTE: usize = 120;
const APP_ACTION_LIMIT_PER_MINUTE: usize = 120;

/// Mutating action guard: CSRF-style header + rate limit.
fn require_action(
    header: &Option<String>,
    state: &Arc<UiState>,
) -> Result<(), (u16, &'static str)> {
    require_action_with(header, state, ActionKind::General)
}

/// App-owned UI actions (MCP/A2UI tool calls, refresh loops). They are still
/// CSRF-protected and bounded, but use a dashboard-sized budget.
/// CSRF/rate-limit guard for the Stage 4 write endpoints: the refusal itself
/// uses the unified JSON error shape instead of the legacy `{"error":...}`.
fn require_api_action(
    stream: &mut TcpStream,
    header: &Option<String>,
    state: &Arc<UiState>,
) -> bool {
    match require_action(header, state) {
        Ok(()) => true,
        Err((status, _)) => {
            let (code, message, hint) = if status == 429 {
                (
                    "rate_limited",
                    "too many actions, retry later",
                    "wait a minute and try again",
                )
            } else {
                (
                    "csrf_required",
                    "X-Harness-UI-Action: 1 required",
                    "send the X-Harness-UI-Action: 1 header with state-changing requests",
                )
            };
            respond_api_error(stream, status, code, message, hint, None);
            false
        }
    }
}

fn require_app_action(
    header: &Option<String>,
    state: &Arc<UiState>,
) -> Result<(), (u16, &'static str)> {
    require_action_with(header, state, ActionKind::App)
}

/// Window lifecycle guard (open/close/restart). It keeps CSRF protection but
/// uses the dedicated lifecycle budget so ordinary desktop use does not trip
/// the stricter configuration-action limit after five open/close cycles.
fn require_lifecycle_action(
    header: &Option<String>,
    state: &Arc<UiState>,
) -> Result<(), (u16, &'static str)> {
    require_action_with(header, state, ActionKind::Lifecycle)
}

#[derive(Clone, Copy)]
enum ActionKind {
    General,
    Lifecycle,
    App,
}

fn require_action_with(
    header: &Option<String>,
    state: &Arc<UiState>,
    kind: ActionKind,
) -> Result<(), (u16, &'static str)> {
    if header.as_deref() != Some("1") {
        return Err((400, r#"{"error":"X-Harness-UI-Action: 1 required"}"#));
    }
    if !allow_action_kind(state, kind) {
        return Err((429, r#"{"error":"too many actions, retry later"}"#));
    }
    Ok(())
}

fn allow_action_kind(state: &Arc<UiState>, kind: ActionKind) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let (slot, limit) = match kind {
        ActionKind::General => (&state.actions, ACTION_LIMIT_PER_MINUTE),
        ActionKind::Lifecycle => (&state.lifecycle_actions, LIFECYCLE_ACTION_LIMIT_PER_MINUTE),
        ActionKind::App => (&state.app_actions, APP_ACTION_LIMIT_PER_MINUTE),
    };
    let Ok(mut actions) = slot.lock() else {
        return false;
    };
    actions.retain(|stamp| now.saturating_sub(*stamp) < 60);
    if actions.len() >= limit {
        return false;
    }
    actions.push(now);
    true
}

fn rpc_params(socket: &str, method: &str, params: Value) -> Result<Value, String> {
    rpc_params_timeout(socket, method, params, Duration::from_secs(15))
}

fn rpc_params_indefinite(socket: &str, method: &str, params: Value) -> Result<Value, String> {
    rpc_params_with_timeout(socket, method, params, None)
}

fn rpc_params_timeout(
    socket: &str,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    rpc_params_with_timeout(socket, method, params, Some(timeout))
}

fn rpc_params_with_timeout(
    socket: &str,
    method: &str,
    params: Value,
    timeout: Option<Duration>,
) -> Result<Value, String> {
    let stream = UnixStream::connect(socket).map_err(|err| format!("broker {socket}: {err}"))?;
    if let Some(timeout) = timeout {
        let _ = stream.set_read_timeout(Some(timeout));
    }
    let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| err.to_string())?;
    writer.flush().ok();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|err| err.to_string())?;
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("broker json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("broker error: {error}"));
    }
    Ok(response["result"].clone())
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    respond_with_headers(stream, status, content_type, body, "")
}

/// First value of a `key=value` pair in the raw query string.
fn query_value<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|item| {
        let (key, value) = item.split_once('=')?;
        (key == name).then_some(value)
    })
}

/// Forward a broker call to the browser: 200 with the payload, 502 on failure
/// (the broker is unreachable or refused the call).
fn respond_rpc(stream: &mut TcpStream, reply: Result<Value, String>) {
    match reply {
        Ok(value) => {
            let _ = respond(stream, 200, "application/json", &value.to_string());
        }
        Err(err) => {
            let body = json!({"error": err}).to_string();
            let _ = respond(stream, 502, "application/json", &body);
        }
    }
}

fn ui_capability() -> &'static str {
    static CAP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CAP.get_or_init(|| {
        use std::io::Read;
        let mut bytes = [0u8; 16];
        if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
            if file.read_exact(&mut bytes).is_ok() {
                return bytes.iter().map(|b| format!("{b:02x}")).collect();
            }
        }
        // Fallback is still per-process random enough for loopback UI.
        format!(
            "{:x}{:x}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        )
    })
}

fn content_type_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// Serve a signed MCP App asset from the immutable store. This intentionally
/// bypasses the cookie check: sandboxed iframes have an opaque origin and do
/// not send cookies. A per-process capability query gates the bytes.
fn serve_ui_app(stream: &mut TcpStream, path: &str, query: &str) {
    let cap = query_value(query, "cap").unwrap_or("");
    if cap != ui_capability() {
        let _ = respond(stream, 403, "text/plain", "invalid app capability");
        return;
    }
    let rest = path.trim_start_matches("/api/ui/app/");
    let Some((digest, relative)) = rest.split_once('/') else {
        let _ = respond(stream, 404, "text/plain", "not found");
        return;
    };
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        let _ = respond(stream, 404, "text/plain", "not found");
        return;
    }
    if relative.is_empty()
        || relative.contains("..")
        || relative.contains('\\')
        || relative.starts_with('/')
    {
        let _ = respond(stream, 404, "text/plain", "not found");
        return;
    }
    let file = std::path::PathBuf::from("/var/lib/harness/ui")
        .join(digest)
        .join(relative);
    let Ok(bytes) = std::fs::read(&file) else {
        let _ = respond(stream, 404, "text/plain", "not found");
        return;
    };
    if bytes.len() > 1024 * 1024 {
        let _ = respond(stream, 413, "text/plain", "asset too large");
        return;
    }
    let body = String::from_utf8_lossy(&bytes);
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; connect-src 'none'; frame-ancestors 'self'\r\nX-Frame-Options: SAMEORIGIN\r\nConnection: close\r\n\r\n",
        content_type_for(relative),
        bytes.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Binary static asset (brand GIF). Shares the headers of `respond_with_headers`
/// but writes raw bytes: the GIF is not valid UTF-8.
fn respond_bytes(stream: &mut TcpStream, content_type: &str, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: public, max-age=86400\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn respond_with_headers(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
    extra: &str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        504 => "Gateway Timeout",
        _ => "Error",
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\nX-Frame-Options: DENY\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

fn index_html() -> &'static str {
    include_str!("../web/index.html")
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_mutating_actions_keep_ten_per_minute_budget() {
        let state = Arc::new(UiState::default());
        for _ in 0..ACTION_LIMIT_PER_MINUTE {
            assert!(allow_action_kind(&state, ActionKind::General));
        }
        assert!(!allow_action_kind(&state, ActionKind::General));
    }

    #[test]
    fn app_actions_have_a_dashboard_budget() {
        let state = Arc::new(UiState::default());
        for _ in 0..APP_ACTION_LIMIT_PER_MINUTE {
            assert!(allow_action_kind(&state, ActionKind::App));
        }
        assert!(!allow_action_kind(&state, ActionKind::App));
        // App polling must not exhaust the operator configuration budget.
        assert!(allow_action_kind(&state, ActionKind::General));
        assert!(allow_action_kind(&state, ActionKind::Lifecycle));
    }

    #[test]
    fn window_lifecycle_has_a_separate_budget() {
        let state = Arc::new(UiState::default());
        for _ in 0..20 {
            assert!(allow_action_kind(&state, ActionKind::Lifecycle));
        }
        // Opening/closing windows must not consume the configuration budget.
        assert!(allow_action_kind(&state, ActionKind::General));
        for _ in 20..LIFECYCLE_ACTION_LIMIT_PER_MINUTE {
            assert!(allow_action_kind(&state, ActionKind::Lifecycle));
        }
        assert!(!allow_action_kind(&state, ActionKind::Lifecycle));
        assert!(allow_action_kind(&state, ActionKind::General));
    }
    #[test]
    fn login_accepts_the_current_token_and_rejects_others() {
        let (status, payload) = login_response("secret-token", br#"{"token":"secret-token"}"#);
        assert_eq!(status, 200);
        assert_eq!(payload["ok"], true);

        let (status, payload) = login_response("secret-token", br#"{"token":"wrong"}"#);
        assert_eq!(status, 401);
        assert_eq!(payload["code"], "invalid_token");
        assert_eq!(payload["message"], "токен неверный или устарел");
        assert!(payload["hint"]
            .as_str()
            .unwrap_or("")
            .contains("cat /run/harness/ui.token"));

        let (status, payload) = login_response("secret-token", br#"{"token":""}"#);
        assert_eq!(status, 401);
        assert_eq!(payload["code"], "invalid_token");

        let (status, payload) = login_response("secret-token", b"not json");
        assert_eq!(status, 400);
        assert_eq!(payload["code"], "invalid_request");
    }

    #[test]
    fn login_comparison_is_constant_time_helper_and_rate_limited() {
        assert!(constant_time_eq("abc", "abc"));
        assert!(!constant_time_eq("abc", "abd"));
        assert!(!constant_time_eq("abc", "ab"));
        assert!(!constant_time_eq("", "x"));
        // A NUL-padded suffix whose length differs by a multiple of 256 must
        // still be rejected.
        let padded = format!("{}{}", "abc", "\u{0}".repeat(256));
        assert!(!constant_time_eq("abc", &padded));
        let state = Arc::new(UiState::default());
        for _ in 0..LOGIN_ATTEMPT_LIMIT_PER_MINUTE {
            assert!(allow_login_attempt(&state));
        }
        assert!(!allow_login_attempt(&state));
    }

    #[test]
    fn static_shell_is_public_but_api_is_not() {
        for path in [
            "/",
            "/styles.css",
            "/app.js",
            "/i18n.js",
            "/a2ui.js",
            "/favicon.svg",
            "/logo-spin.gif",
            "/logo-spin-frame.png",
        ] {
            assert!(is_public_static_path(path), "{path} must be public");
        }
        for path in ["/api/status", "/api/ssh", "/api/sessions", "/index.html"] {
            assert!(!is_public_static_path(path), "{path} must stay gated");
        }
    }

    #[test]
    fn unified_api_error_shape_and_version_marker() {
        let error = api_error_json(
            "ack_required",
            "full access requires explicit acknowledgement",
            "confirm the risk dialog and resend with acknowledge:true",
            Some(json!({"field":"acknowledge"})),
        );
        assert_eq!(error["code"], "ack_required");
        assert!(error["message"].as_str().is_some());
        assert!(error["hint"].as_str().is_some());
        assert_eq!(error["details"]["field"], "acknowledge");
        let no_details = api_error_json("invalid_request", "bad", "fix it", None);
        assert!(no_details.get("details").is_none());

        let versioned = with_api_version(json!({"goal": null}));
        assert_eq!(versioned["api_version"], 1);
        assert_eq!(
            classify_api_error("ack_required: full access").1,
            "ack_required"
        );
        assert_eq!(
            classify_api_error("invalid session id '../x'").1,
            "invalid_session"
        );
        assert_eq!(
            classify_api_error("invalid agent id '../x'").1,
            "invalid_agent"
        );
        assert_eq!(
            classify_api_error("effort is not supported by profile 'local'").1,
            "invalid_request"
        );
        assert_eq!(
            classify_api_error("package verify [missing_signature]: nope").1,
            "missing_signature"
        );
        assert_eq!(
            classify_api_error("control unavailable: x").1,
            "upstream_unavailable"
        );
    }
}
