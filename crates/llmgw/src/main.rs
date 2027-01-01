//! HarnessOS local OpenAI-compatible LLM gateway.
//!
//! `agentd` always talks to 127.0.0.1:8080. This gateway routes each request to
//! the active profile from `/etc/llmgw.json`:
//!   - `local`: plain HTTP proxy to llama-server (127.0.0.1:8081);
//!   - `openai`: HTTPS request to a cloud OpenAI-compatible endpoint with a
//!     Bearer key from a 0600 file.
//!
//! Profile selection is read from `/var/lib/harness/llm-active` on every
//! request, so `harnessctl llm use <profile>` takes effect immediately.

// Logging must never panic: the daemon is built with `panic = "abort"` and a
// full filesystem turns `println!`/`eprintln!` into ENOSPC -> abort. These
// macros ignore write errors so the gateway keeps routing.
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

use harnessos_audit::AuditLog;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEFAULT_CONFIG: &str = "/etc/llmgw.json";
const DEFAULT_ACTIVE: &str = "/var/lib/harness/llm-active";
const DEFAULT_AUDIT: &str = "/var/lib/harness/audit.jsonl";
// Agent histories are not truncated: long sessions, tool outputs and DeepSeek
// reasoning_content can legitimately exceed several megabytes. Keep a generous
// ceiling to bound memory while allowing a full cloud context to pass through.
const MAX_BODY: usize = 64 * 1024 * 1024;
// Local upstream budget for both the streaming and the non-streaming paths.
// It must cover the slowest client budget (llm-client chat: DEFAULT_CHAT_TIMEOUT
// = 3600s): a CI guest without KVM (pure TCG) needs many minutes to prefill a
// tool-call prompt before the first token, and cutting the upstream socket
// early leaves the client with a 0-byte response.
const LOCAL_READ_TIMEOUT: Duration = Duration::from_secs(3600);
static LOCAL_THINKING: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
struct Profile {
    name: String,
    provider: Option<String>,
    kind: String,
    local_url: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
    key_file: Option<PathBuf>,
    allow_host: Option<String>,
    ca_file: Option<PathBuf>,
    data_egress: bool,
    timeout: Duration,
    input_cost: f64,
    output_cost: f64,
    retries: u32,
    backoff_ms: u64,
    rate_limit_rpm: Option<u32>,
    thinking: Option<String>,
    options: Option<Value>,
}

#[derive(Default, Clone)]
struct Usage {
    requests: u64,
    input_tokens: u64,
    output_tokens: u64,
    cost: f64,
}

struct Gateway {
    config: Value,
    profiles: Vec<Profile>,
    active_file: PathBuf,
    audit: Option<AuditLog>,
    usage: Mutex<HashMap<String, Usage>>,
    rate: Mutex<HashMap<String, Vec<std::time::Instant>>>,
}

fn main() {
    let config_path =
        std::env::var("HARNESSOS_LLMGW_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.to_string());
    let effective = match harnessos_llm_config::load(&config_path) {
        Ok(effective) => effective,
        Err(err) => {
            eprintln!("llmgw: {err}");
            std::process::exit(1);
        }
    };
    for err in &effective.errors {
        eprintln!("llmgw: {err}");
    }
    let config: Value = effective.config.clone();
    let listen = config["listen"]
        .as_str()
        .unwrap_or("127.0.0.1:8080")
        .to_string();
    let mut profiles = match parse_profiles(&config) {
        Ok(profiles) => profiles,
        Err(err) => {
            eprintln!("llmgw: {err}");
            std::process::exit(1);
        }
    };
    apply_harness_local_url(&mut profiles);
    LOCAL_THINKING.store(
        config["thinking"].as_bool().unwrap_or(false),
        Ordering::SeqCst,
    );
    let active_file = PathBuf::from(config["active_file"].as_str().unwrap_or(DEFAULT_ACTIVE));
    let audit_path = std::env::var("HARNESSOS_AUDIT_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_AUDIT));
    let audit = AuditLog::open(&audit_path).ok();
    if audit.is_none() {
        eprintln!("llmgw: audit disabled: {}", audit_path.display());
    }
    let gateway = Arc::new(Gateway {
        config,
        profiles,
        active_file,
        audit,
        usage: Mutex::new(HashMap::new()),
        rate: Mutex::new(HashMap::new()),
    });

    let listener = match TcpListener::bind(&listen) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("llmgw: cannot bind {listen}: {err}");
            std::process::exit(1);
        }
    };
    println!("llmgw: listening on {listen}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let gateway = Arc::clone(&gateway);
                std::thread::spawn(move || {
                    if let Err(err) = handle_connection(gateway, stream) {
                        eprintln!("llmgw: request failed: {err}");
                    }
                });
            }
            Err(err) => eprintln!("llmgw: accept error: {err}"),
        }
    }
}

/// The local profile URL is operator configuration in harness.toml so the
/// local-model UI/CLI has one source of truth. /etc/llmgw.json keeps the
/// default for standalone gateway tests.
fn apply_harness_local_url(profiles: &mut [Profile]) {
    let path =
        std::env::var("HARNESSOS_CONFIG").unwrap_or_else(|_| "/etc/harness.toml".to_string());
    apply_harness_local_url_from(profiles, &path);
}

fn apply_harness_local_url_from(profiles: &mut [Profile], path: &str) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Ok(config) = harnessos_config::parse(&text) else {
        return;
    };
    if let Some(profile) = profiles
        .iter_mut()
        .find(|profile| profile.name == "local" && profile.kind == "local")
    {
        profile.local_url = Some(config.model.local_url);
    }
}

fn parse_profiles(config: &Value) -> Result<Vec<Profile>, String> {
    let Some(map) = config["profiles"].as_object() else {
        return Err("config has no profiles object".to_string());
    };
    let global_thinking = config["thinking"].as_bool();
    let mut profiles = Vec::new();
    for (name, value) in map {
        let kind = value["protocol"]
            .as_str()
            .or_else(|| value["kind"].as_str())
            .unwrap_or("")
            .to_string();
        if !["local", "dmr", "openai", "anthropic", "gemini"].contains(&kind.as_str()) {
            return Err(format!("profile '{name}': unknown kind '{kind}'"));
        }
        profiles.push(Profile {
            name: name.clone(),
            provider: value["provider"].as_str().map(ToString::to_string),
            kind,
            local_url: value["url"].as_str().map(ToString::to_string),
            base_url: value["base_url"].as_str().map(ToString::to_string),
            model: value["model"].as_str().map(ToString::to_string),
            key_file: value["key_file"].as_str().map(PathBuf::from),
            allow_host: value["allow_host"].as_str().map(ToString::to_string),
            ca_file: value["ca_file"].as_str().map(PathBuf::from),
            data_egress: value["data_egress"].as_bool().unwrap_or(false),
            timeout: Duration::from_secs(value["timeout_s"].as_u64().unwrap_or(120)),
            input_cost: value["input_cost_per_mtok"].as_f64().unwrap_or(0.0),
            output_cost: value["output_cost_per_mtok"].as_f64().unwrap_or(0.0),
            retries: value["retries"].as_u64().unwrap_or(2) as u32,
            backoff_ms: value["retry_backoff_ms"].as_u64().unwrap_or(300),
            rate_limit_rpm: value["rate_limit_rpm"].as_u64().map(|v| v as u32),
            thinking: match value["thinking"].as_str() {
                Some("default") | None => global_thinking
                    .map(|enabled| if enabled { "enabled" } else { "disabled" }.to_string()),
                Some(explicit) => Some(explicit.to_string()),
            },
            options: value
                .get("options")
                .filter(|value| value.is_object())
                .cloned(),
        });
    }
    Ok(profiles)
}

fn active_profile(gateway: &Gateway) -> Result<Profile, String> {
    let active = fs::read_to_string(&gateway.active_file)
        .map(|value| value.trim().to_string())
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| gateway.config["default"].as_str().map(ToString::to_string))
        .ok_or_else(|| "no active profile".to_string())?;
    let find = |name: &str| {
        gateway
            .profiles
            .iter()
            .find(|profile| profile.name == name)
            .cloned()
    };
    // A configured profile without a key file is not usable: fall back to the
    // configured fallback/default rather than failing every request. `llm use`
    // already refuses to select such a profile.
    if let Some(profile) = find(&active).filter(profile_ready) {
        return Ok(profile);
    }
    for key in ["fallback", "default"] {
        if let Some(name) = gateway.config[key].as_str() {
            if let Some(profile) = find(name).filter(profile_ready) {
                return Ok(profile);
            }
        }
    }
    find(&active).ok_or_else(|| format!("active profile '{active}' is not configured"))
}

/// Structural readiness: the local engine is always routable; cloud profiles
/// need an existing key file.
fn profile_ready(profile: &Profile) -> bool {
    if matches!(profile.kind.as_str(), "local" | "dmr") {
        return true;
    }
    profile
        .key_file
        .as_ref()
        .map(|path| path.is_file())
        .unwrap_or(false)
}

fn audit(gateway: &Gateway, profile: &Profile, status: &str, bytes: usize, detail: Value) {
    if let Some(audit) = gateway.audit.as_ref() {
        let _ = audit.append(
            "llm",
            "llm.request",
            json!({
                "profile": profile.name,
                "kind": profile.kind,
                "model": profile.model,
                "status": status,
                "response_bytes": bytes,
                "detail": detail,
            }),
        );
    }
}

fn handle_connection(gateway: Arc<Gateway>, mut stream: TcpStream) -> Result<(), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = stream.set_write_timeout(Some(LOCAL_READ_TIMEOUT));
    let (
        method,
        path,
        body,
        agent_token,
        requested_profile,
        thinking_header,
        session,
        effort_header,
    ) = match read_request(&mut stream) {
        Ok(request) => request,
        Err(err) => {
            // Report a readable HTTP error instead of silently closing the
            // socket (the client would otherwise see only "write: Connection
            // reset by peer" and lose the actual cause).
            eprintln!("llmgw: request failed: {err}");
            let (status, message) = if err == "request body too large" {
                (
                    "413 Payload Too Large",
                    "request body too large (limit 64 MiB)",
                )
            } else {
                ("400 Bad Request", err.as_str())
            };
            let _ = respond(&mut stream, status, &json!({"error": message}).to_string());
            return Ok(());
        }
    };

    if method == "POST" && path == "/v1/chat/completions" {
        if let Err(err) = authorize_agent_model(
            agent_token.as_deref(),
            requested_profile.as_deref(),
            session.as_deref(),
        ) {
            return respond(
                &mut stream,
                "403 Forbidden",
                &json!({"error": err}).to_string(),
            );
        }
    }

    if method == "GET" && path == "/health" {
        let profile = active_profile(&gateway)?;
        let healthy = backend_healthy(&profile);
        let status = if healthy {
            "200 OK"
        } else {
            "503 Service Unavailable"
        };
        return respond(
            &mut stream,
            status,
            &json!({"active": profile.name, "kind": profile.kind, "healthy": healthy}).to_string(),
        );
    }
    if method == "GET" && path.starts_with("/test") {
        let profile_name = path
            .split_once("profile=")
            .map(|(_, value)| value.split('&').next().unwrap_or(""))
            .unwrap_or("");
        if profile_name.is_empty() {
            return respond(
                &mut stream,
                "400 Bad Request",
                "usage: /test?profile=<name>",
            );
        }
        let Some(profile) = gateway
            .profiles
            .iter()
            .find(|p| p.name == profile_name)
            .cloned()
        else {
            return respond(&mut stream, "404 Not Found", "unknown profile");
        };
        if !matches!(profile.kind.as_str(), "local" | "dmr") && !profile.data_egress {
            return respond(
                &mut stream,
                "403 Forbidden",
                "cloud profile requires data_egress=true",
            );
        }
        if rate_limited(&gateway, &profile) {
            return respond(
                &mut stream,
                "429 Too Many Requests",
                "profile rate limit exceeded",
            );
        }
        let started = std::time::Instant::now();
        let body = b"{\"messages\":[{\"role\":\"user\",\"content\":\"ping\"}],\"max_tokens\":4,\"temperature\":0}".to_vec();
        match dispatch_with_retries(&profile, "/v1/chat/completions", &body) {
            Ok(response) => {
                record_usage(&gateway, &profile, &response);
                let usage = serde_json::from_str::<Value>(&response).ok();
                return respond(
                    &mut stream,
                    "200 OK",
                    &json!({
                        "ok": true,
                        "profile": profile.name,
                        "kind": profile.kind,
                        "model": profile.model,
                        "latency_ms": started.elapsed().as_millis(),
                        "usage": usage.and_then(|v| v.get("usage").cloned()),
                    })
                    .to_string(),
                );
            }
            Err(err) => return respond(&mut stream, "502 Bad Gateway", &err),
        }
    }
    if method == "GET" && path == "/usage" {
        let mut usage = gateway
            .usage
            .lock()
            .map(|usage| usage.clone())
            .unwrap_or_default();
        let durable = durable_agent_usage();
        for (profile, count) in durable {
            let entry = usage.entry(profile).or_default();
            entry.requests += count.requests;
            entry.input_tokens += count.input_tokens;
            entry.output_tokens += count.output_tokens;
            entry.cost += count.cost;
        }
        let mut body = serde_json::Map::new();
        for (name, count) in usage {
            body.insert(
                name,
                json!({
                    "requests": count.requests,
                    "input_tokens": count.input_tokens,
                    "output_tokens": count.output_tokens,
                    "cost_usd": (count.cost * 1_000_000.0).round() / 1_000_000.0,
                }),
            );
        }
        // Per-model breakdown for billing UIs; durable usage events carry the
        // model name, while the live map above only knows the profile.
        body.insert("models".to_string(), json!(durable_agent_models(&gateway)));
        return respond(
            &mut stream,
            "200 OK",
            &serde_json::to_string(&body).unwrap_or_default(),
        );
    }
    if method == "GET" && path == "/status" {
        let active_profile = active_profile(&gateway).ok();
        let active = active_profile
            .as_ref()
            .map(|profile| profile.name.clone())
            .unwrap_or_default();
        let profiles: Vec<Value> = gateway
            .profiles
            .iter()
            .map(|profile| {
                json!({
                    "name": profile.name.clone(),
                    "provider": profile.provider.clone(),
                    "kind": profile.kind.clone(),
                    "protocol": profile.kind.clone(),
                    "type": profile.kind.clone(),
                    "model": profile.model.clone(),
                    "data_egress": profile.data_egress,
                    "thinking": profile.thinking,
                    "key_present": if matches!(profile.kind.as_str(), "local" | "dmr") {
                        Value::Null
                    } else {
                        Value::Bool(
                            profile
                                .key_file
                                .as_ref()
                                .map(|path| path.is_file())
                                .unwrap_or(false),
                        )
                    },
                })
            })
            .collect();
        let active_model = active_profile
            .as_ref()
            .and_then(|profile| profile.model.clone());
        let active_egress = active_profile.as_ref().map(|profile| profile.data_egress);
        let active_thinking = active_profile
            .as_ref()
            .and_then(|profile| profile.thinking.clone());
        let active_local = active_profile
            .as_ref()
            .map(|profile| matches!(profile.kind.as_str(), "local" | "dmr"));
        let active_key_present = active_profile
            .as_ref()
            .and_then(|profile| profile.key_file.as_ref())
            .map(|path| path.is_file());
        return respond(
            &mut stream,
            "200 OK",
            &json!({
                "active": active,
                "active_model": active_model,
                "active_egress": active_egress,
                "active_thinking": active_thinking,
                "active_local": active_local,
                "active_key_present": active_key_present,
                "fallback": gateway.config["fallback"].as_str(),
                "profiles": profiles,
            })
            .to_string(),
        );
    }

    let mut profile = match requested_profile
        .as_deref()
        .and_then(|requested| {
            gateway
                .profiles
                .iter()
                .find(|profile| profile.name == requested)
                .cloned()
        })
        .map(Ok)
        .unwrap_or_else(|| active_profile(&gateway))
    {
        Ok(profile) => profile,
        Err(err) => {
            audit(
                &gateway,
                &fallback_profile(),
                "config_error",
                0,
                json!({"error": err}),
            );
            return respond(&mut stream, "500 Internal Server Error", &err);
        }
    };

    if let Some(thinking) = thinking_header.as_deref() {
        profile.thinking = match thinking {
            "enabled" => Some("enabled".to_string()),
            "disabled" => Some("disabled".to_string()),
            _ => None,
        };
    }
    if let Some(effort) = effort_header.as_deref() {
        let effort = effort.trim();
        if matches!(effort, "low" | "medium" | "high") && profile.kind == "openai" {
            let mut options = profile.options.take().unwrap_or_else(|| json!({}));
            if let Some(object) = options.as_object_mut() {
                object.insert("reasoning_effort".to_string(), json!(effort));
                profile.options = Some(options);
            }
        }
    }

    let wants_stream = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|value| value["stream"].as_bool())
        .unwrap_or(false);
    if wants_stream {
        if matches!(profile.kind.as_str(), "local" | "dmr") {
            match local_profile_stream(
                &profile,
                &method,
                &path,
                &body,
                &mut stream,
                thinking_flag(profile.thinking.as_deref()),
            ) {
                Ok(bytes) => {
                    audit(&gateway, &profile, "ok_stream", bytes, json!({}));
                    return Ok(());
                }
                Err(err) => {
                    audit(
                        &gateway,
                        &profile,
                        "upstream_error",
                        0,
                        json!({"error": err}),
                    );
                    return respond(&mut stream, "502 Bad Gateway", &err);
                }
            }
        }
        if !profile.data_egress {
            audit(&gateway, &profile, "egress_disabled", 0, json!({}));
            return respond(
                &mut stream,
                "403 Forbidden",
                "cloud profile requires data_egress=true",
            );
        }
        if profile.kind != "openai" {
            return respond(
                &mut stream,
                "501 Not Implemented",
                "streaming is implemented for openai profiles; retry with stream=false",
            );
        }
        match stream_cloud(&profile, &path, &body, &mut stream) {
            Ok(bytes) => {
                audit(&gateway, &profile, "ok_stream", bytes, json!({}));
                return Ok(());
            }
            Err(err) => {
                audit(
                    &gateway,
                    &profile,
                    "upstream_error",
                    0,
                    json!({"error": err}),
                );
                if let Some(fallback_name) = gateway.config["fallback"].as_str() {
                    if let Some(fallback) = gateway.profiles.iter().find(|candidate| {
                        candidate.name == fallback_name && candidate.kind == "local"
                    }) {
                        if fallback.local_url.is_some() {
                            if let Ok(bytes) = local_profile_stream(
                                fallback,
                                &method,
                                &path,
                                &body,
                                &mut stream,
                                thinking_flag(profile.thinking.as_deref()),
                            ) {
                                audit(
                                    &gateway,
                                    fallback,
                                    "fallback_stream_ok",
                                    bytes,
                                    json!({"from": profile.name}),
                                );
                                return Ok(());
                            }
                        }
                    }
                }
                return respond(&mut stream, "502 Bad Gateway", &err);
            }
        }
    }

    if matches!(profile.kind.as_str(), "local" | "dmr") {
        let result = match local_profile_request(
            &profile,
            &method,
            &path,
            &body,
            thinking_flag(profile.thinking.as_deref()),
        ) {
            Ok(result) => result,
            Err(err) => {
                audit(
                    &gateway,
                    &profile,
                    "upstream_error",
                    0,
                    json!({"error": err}),
                );
                // Answer the client instead of dropping the socket: a bare
                // close surfaces as "0 bytes" in llm-client and hides the
                // upstream cause. Mirrors the streaming path's 502.
                return respond(&mut stream, "502 Bad Gateway", &err);
            }
        };
        audit(&gateway, &profile, "ok", result.1.len(), json!({}));
        return send_raw(&mut stream, result.0, &result.1);
    }

    // Cloud profile.
    if !profile.data_egress {
        audit(&gateway, &profile, "egress_disabled", 0, json!({}));
        return respond(
            &mut stream,
            "403 Forbidden",
            "cloud profile requires data_egress=true",
        );
    }
    if rate_limited(&gateway, &profile) {
        return respond(
            &mut stream,
            "429 Too Many Requests",
            "profile rate limit exceeded",
        );
    }
    let result = dispatch_with_retries(&profile, &path, &body);
    match result {
        Ok(response) => {
            record_usage(&gateway, &profile, &response);
            audit(&gateway, &profile, "ok", response.len(), json!({}));
            respond(&mut stream, "200 OK", &response)
        }
        Err(err) => {
            audit(
                &gateway,
                &profile,
                "upstream_error",
                0,
                json!({"error": err}),
            );
            // Optional fallback to another (usually local) profile.
            if let Some(fallback_name) = gateway.config["fallback"].as_str() {
                if fallback_name != profile.name {
                    if let Some(fallback) = gateway
                        .profiles
                        .iter()
                        .find(|candidate| candidate.name == fallback_name)
                    {
                        if fallback.kind == "local" && fallback.local_url.is_some() {
                            match local_profile_request(
                                fallback,
                                &method,
                                &path,
                                &body,
                                thinking_flag(profile.thinking.as_deref()),
                            ) {
                                Ok((status, response)) => {
                                    record_usage(
                                        &gateway,
                                        fallback,
                                        &String::from_utf8_lossy(&response),
                                    );
                                    audit(
                                        &gateway,
                                        fallback,
                                        "fallback_ok",
                                        response.len(),
                                        json!({"from": profile.name, "error": err}),
                                    );
                                    return send_raw(&mut stream, status, &response);
                                }
                                Err(fallback_err) => {
                                    audit(
                                        &gateway,
                                        fallback,
                                        "fallback_error",
                                        0,
                                        json!({"from": profile.name, "error": fallback_err}),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            respond(&mut stream, "502 Bad Gateway", &err)
        }
    }
}

fn fallback_profile() -> Profile {
    Profile {
        name: "none".to_string(),
        provider: None,
        kind: "local".to_string(),
        local_url: None,
        base_url: None,
        model: None,
        key_file: None,
        allow_host: None,
        ca_file: None,
        data_egress: false,
        timeout: Duration::from_secs(30),
        input_cost: 0.0,
        output_cost: 0.0,
        retries: 0,
        backoff_ms: 0,
        rate_limit_rpm: None,
        thinking: None,
        options: None,
    }
}

fn authorize_agent_model(
    token: Option<&str>,
    requested_profile: Option<&str>,
    session: Option<&str>,
) -> Result<(), String> {
    let Some(token) = token else {
        return Err("agent model call requires a capability token".to_string());
    };
    let key = harnessos_cap_token::read_key(std::path::Path::new("/run/harness/cap.key"))
        .map_err(|err| format!("capability key unavailable: {err}"))?;
    let payload = harnessos_cap_token::verify(&key, token, harnessos_cap_token::now_ms())
        .map_err(|err| format!("invalid capability token: {err}"))?;
    let requested = requested_profile.unwrap_or("");
    // An agent call must name the profile it wants: an empty header would
    // otherwise let any agent ride the active (possibly cloud) profile.
    if requested.is_empty() {
        return Err(format!(
            "agent {} must request a model profile",
            payload.agent
        ));
    }
    let has_model = payload.caps.as_slice().iter().any(|cap| match cap {
        harnessos_agent_core::Capability::Model { profile, .. } => {
            requested == "auto" || profile == requested || profile == "*" || profile == "auto"
        }
        _ => false,
    });
    if !has_model {
        return Err(format!(
            "agent {} lacks model profile '{requested}'",
            payload.agent
        ));
    }
    check_model_selection(
        &payload.agent,
        requested,
        session,
        &harnessos_llm_config::state_root(),
    )
}

/// Enforce the control-plane's authoritative selection for this agent/session.
///
/// The capability token permits a set of profiles, but the model actually
/// used is selected by the system (agent default or session override). A
/// session file wins over the agent default; without one, only the agent's
/// default profile is accepted.
pub(crate) fn check_model_selection(
    agent: &str,
    requested: &str,
    session: Option<&str>,
    state_root: &std::path::Path,
) -> Result<(), String> {
    if let Some(session) = session.filter(|value| !value.is_empty()) {
        if let Some(selected) = harnessos_llm_config::read_session_model(state_root, agent, session)
        {
            if selected.profile == requested {
                return Ok(());
            }
            return Err(format!(
                "agent {agent} session {session} selected profile '{}', not '{requested}'",
                selected.profile
            ));
        }
    }
    match harnessos_llm_config::read_agent_default_profile(state_root, agent) {
        Some(default) if default == requested => Ok(()),
        Some(default) => Err(format!(
            "agent {agent} default profile is '{default}', not '{requested}'"
        )),
        None => Err(format!(
            "agent {agent} has no default model profile configured"
        )),
    }
}

/// (method, path, body, cookie session, requested model profile, agent token, session)
type RequestHead = (
    String,
    String,
    Vec<u8>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn read_request(stream: &mut TcpStream) -> Result<RequestHead, String> {
    let reader_stream = stream.try_clone().map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(reader_stream);
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .map_err(|err| format!("read request: {err}"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    if method.is_empty() {
        return Err("empty request line".to_string());
    }
    let mut content_length = 0usize;
    let mut agent_token = None;
    let mut requested_profile = None;
    let mut thinking_header = None;
    let mut session = None;
    let mut effort_header = None;
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|err| format!("read headers: {err}"))?;
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("x-harness-agent-token:") {
            agent_token = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("x-harness-model-profile:") {
            requested_profile = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("x-harness-thinking:") {
            thinking_header = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("x-harness-session:") {
            session = Some(value.trim().to_string());
        }
        if let Some(value) = lower.strip_prefix("x-harness-effort:") {
            effort_header = Some(value.trim().to_string());
        }
    }
    if content_length > MAX_BODY {
        return Err("request body too large".to_string());
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|err| format!("read body: {err}"))?;
    }
    Ok((
        method,
        path,
        body,
        agent_token,
        requested_profile,
        thinking_header,
        session,
        effort_header,
    ))
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) -> Result<(), String> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(response.as_bytes())
        .map_err(|err| err.to_string())
}

fn send_raw(stream: &mut TcpStream, status: u16, body: &[u8]) -> Result<(), String> {
    let response = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(response.as_bytes())
        .and_then(|_| stream.write_all(body))
        .map_err(|err| err.to_string())
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "only http:// local URLs are supported".to_string())?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host.to_string(),
            port.parse().map_err(|_| "invalid port".to_string())?,
        ),
        None => (authority.to_string(), 80),
    };
    Ok((host, port, rest.to_string()))
}

/// Completion budget for thinking/default cloud profiles. Hidden reasoning
/// shares the `max_tokens` budget with the visible answer: the agent asks for a
/// 512-token step, DeepSeek spends thousands of tokens reasoning and returns an
/// empty `content`, which surfaced as "empty chat completion". Default to 32k
/// so reasoning + the visible answer fit; `HARNESSOS_THINKING_MAX_TOKENS`
/// overrides (clamped to 256..65536).
fn thinking_max_tokens() -> u64 {
    std::env::var("HARNESSOS_THINKING_MAX_TOKENS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(32_768)
        .clamp(256, 65_536)
}

fn ensure_thinking_budget(body: &mut Value) {
    let floor = thinking_max_tokens();
    if body["max_tokens"].as_u64().unwrap_or(0) < floor {
        body["max_tokens"] = json!(floor);
    }
}

fn thinking_flag(value: Option<&str>) -> Option<bool> {
    match value {
        Some("enabled") => Some(true),
        Some("disabled") => Some(false),
        _ => None,
    }
}

fn local_request(
    url: &str,
    method: &str,
    path: &str,
    body: &[u8],
    thinking: Option<bool>,
) -> Result<(u16, Vec<u8>), String> {
    let (host, port, rest) = parse_http_url(url)?;
    let target = format!(
        "/{}{}",
        rest.split_once('/').map(|(_, tail)| tail).unwrap_or(""),
        if path == "/" { "" } else { path }
    );
    let target = if path.starts_with('/') {
        path.to_string()
    } else {
        target
    };
    let mut stream = TcpStream::connect((host.as_str(), port))
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    stream
        .set_read_timeout(Some(LOCAL_READ_TIMEOUT))
        .map_err(|err| err.to_string())?;
    let payload = local_chat_body(body, thinking);
    let request = format!(
        "{method} {target} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .and_then(|_| stream.write_all(&payload))
        .map_err(|err| format!("write: {err}"))?;
    read_http_response(stream)
}

fn read_http_response(mut stream: TcpStream) -> Result<(u16, Vec<u8>), String> {
    let mut data = Vec::new();
    stream
        .read_to_end(&mut data)
        .map_err(|err| format!("read response: {err}"))?;
    let split = data
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "malformed response".to_string())?;
    let head = String::from_utf8_lossy(&data[..split]).to_string();
    let mut body = data[split + 4..].to_vec();
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "no status".to_string())?;
    let lower = head.to_ascii_lowercase();
    if lower.contains("transfer-encoding: chunked") {
        body = decode_chunked(&body)?;
    } else if let Some(length) = lower
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse::<usize>().ok())
    {
        if body.len() > length {
            body.truncate(length);
        }
    }
    Ok((status, body))
}

fn decode_chunked(mut body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = body
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| "chunked: missing size line".to_string())?;
        let size_line = String::from_utf8_lossy(&body[..line_end]);
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| format!("chunked: bad size '{size_text}'"))?;
        body = &body[line_end + 2..];
        if size == 0 {
            break;
        }
        if body.len() < size {
            return Err("chunked: truncated chunk".to_string());
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size..];
        if body.starts_with(b"\r\n") {
            body = &body[2..];
        }
    }
    Ok(out)
}

fn decode_http_body(head: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    let lower = head.to_ascii_lowercase();
    if lower.contains("transfer-encoding: chunked") {
        decode_chunked(body)
    } else if let Some(length) = lower
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse::<usize>().ok())
    {
        Ok(body[..body.len().min(length)].to_vec())
    } else {
        Ok(body.to_vec())
    }
}

/// Local chat requests should not spend the budget on Qwen thinking tokens.
/// llama.cpp accepts chat_template_kwargs; templates without the variable
/// (SmolLM2) ignore it.
fn local_chat_body(body: &[u8], thinking_override: Option<bool>) -> Vec<u8> {
    let Ok(mut value) = serde_json::from_slice::<Value>(body) else {
        return body.to_vec();
    };
    if !value.is_object() || value.get("messages").is_none() {
        return body.to_vec();
    }
    let thinking = thinking_override.unwrap_or_else(|| LOCAL_THINKING.load(Ordering::SeqCst));
    value["chat_template_kwargs"] = json!({"enable_thinking": thinking});
    if thinking {
        ensure_thinking_budget(&mut value);
    }
    // Local model settings live in harness.toml and are local-only; the
    // agentd request keeps temperature=0 for cloud determinism.
    let config_path =
        std::env::var("HARNESSOS_CONFIG").unwrap_or_else(|_| "/etc/harness.toml".to_string());
    if let Ok(text) = std::fs::read_to_string(&config_path) {
        if let Ok(config) = harnessos_config::parse(&text) {
            apply_local_sampling(&mut value, &config.model);
        }
    }
    value.to_string().into_bytes()
}

fn apply_local_sampling(value: &mut Value, model: &harnessos_config::ModelConfig) {
    value["temperature"] = json!(model.temperature);
    value["top_p"] = json!(model.top_p);
    value["top_k"] = json!(model.top_k);
    value["repeat_penalty"] = json!(model.repeat_penalty);
    value["repeat_last_n"] = json!(model.repeat_last_n);
    value["seed"] = json!(model.seed);
}

/// Relay an upstream HTTP response (headers + body) verbatim to the client.
/// Used for SSE streaming: the client receives chunked `data:` events as they
/// arrive instead of waiting for the full completion.
fn relay_http<S: Read>(upstream: &mut S, client: &mut TcpStream) -> Result<usize, String> {
    let mut header = Vec::new();
    let mut byte = [0u8; 1];
    while !header.ends_with(b"\r\n\r\n") {
        let n = upstream
            .read(&mut byte)
            .map_err(|err| format!("upstream read: {err}"))?;
        if n == 0 {
            break;
        }
        header.push(byte[0]);
        if header.len() > 64 * 1024 {
            return Err("upstream headers too large".to_string());
        }
    }
    if header.is_empty() {
        return Err("no upstream response".to_string());
    }
    client
        .write_all(&header)
        .map_err(|err| format!("client write: {err}"))?;
    let mut body_bytes = 0usize;
    let mut buffer = [0u8; 8192];
    loop {
        let n = upstream
            .read(&mut buffer)
            .map_err(|err| format!("upstream body: {err}"))?;
        if n == 0 {
            break;
        }
        client
            .write_all(&buffer[..n])
            .map_err(|err| format!("client write: {err}"))?;
        let _ = client.flush();
        body_bytes += n;
    }
    Ok(body_bytes)
}

fn dmr_upstream_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("/v1") {
        format!("/engines/v1{rest}")
    } else if path.starts_with('/') {
        format!("/engines/v1{path}")
    } else {
        format!("/engines/v1/{path}")
    }
}

fn dmr_chat_body(body: &[u8], model: &str) -> Vec<u8> {
    let Ok(mut value) = serde_json::from_slice::<Value>(body) else {
        return body.to_vec();
    };
    if !value.is_object() || value.get("messages").is_none() {
        return body.to_vec();
    }
    if !model.is_empty() {
        value["model"] = json!(model);
    }
    if let Some(object) = value.as_object_mut() {
        object.remove("chat_template_kwargs");
        object.remove("grammar");
    }
    value.to_string().into_bytes()
}

fn dmr_request(
    url: &str,
    method: &str,
    path: &str,
    body: &[u8],
    model: &str,
) -> Result<(u16, Vec<u8>), String> {
    let (host, port, _rest) = parse_http_url(url)?;
    let target = dmr_upstream_path(path);
    let payload = dmr_chat_body(body, model);
    let mut stream = TcpStream::connect((host.as_str(), port))
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    stream
        .set_read_timeout(Some(LOCAL_READ_TIMEOUT))
        .map_err(|err| err.to_string())?;
    let request = format!(
        "{method} {target} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .and_then(|_| stream.write_all(&payload))
        .map_err(|err| format!("write: {err}"))?;
    read_http_response(stream)
}

fn stream_dmr(
    url: &str,
    method: &str,
    path: &str,
    body: &[u8],
    model: &str,
    client: &mut TcpStream,
) -> Result<usize, String> {
    let (host, port, _rest) = parse_http_url(url)?;
    let target = dmr_upstream_path(path);
    let payload = dmr_chat_body(body, model);
    let mut upstream = TcpStream::connect((host.as_str(), port))
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    let _ = upstream.set_read_timeout(Some(LOCAL_READ_TIMEOUT));
    let request = format!(
        "{method} {target} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    upstream
        .write_all(request.as_bytes())
        .and_then(|_| upstream.write_all(&payload))
        .map_err(|err| format!("upstream write: {err}"))?;
    relay_http(&mut upstream, client)
}

fn local_profile_request(
    profile: &Profile,
    method: &str,
    path: &str,
    body: &[u8],
    thinking: Option<bool>,
) -> Result<(u16, Vec<u8>), String> {
    let url = profile
        .local_url
        .as_deref()
        .ok_or_else(|| "local profile has no url".to_string())?;
    if profile.kind == "dmr" {
        dmr_request(
            url,
            method,
            path,
            body,
            profile.model.as_deref().unwrap_or(""),
        )
    } else {
        local_request(url, method, path, body, thinking)
    }
}

fn local_profile_stream(
    profile: &Profile,
    method: &str,
    path: &str,
    body: &[u8],
    client: &mut TcpStream,
    thinking: Option<bool>,
) -> Result<usize, String> {
    let url = profile
        .local_url
        .as_deref()
        .ok_or_else(|| "local profile has no url".to_string())?;
    if profile.kind == "dmr" {
        stream_dmr(
            url,
            method,
            path,
            body,
            profile.model.as_deref().unwrap_or(""),
            client,
        )
    } else {
        stream_local(url, method, path, body, client, thinking)
    }
}

fn stream_local(
    url: &str,
    method: &str,
    path: &str,
    body: &[u8],
    client: &mut TcpStream,
    thinking: Option<bool>,
) -> Result<usize, String> {
    let (host, port, _rest) = parse_http_url(url)?;
    let mut upstream = TcpStream::connect((host.as_str(), port))
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    let _ = upstream.set_read_timeout(Some(LOCAL_READ_TIMEOUT));
    let payload = local_chat_body(body, thinking);
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    upstream
        .write_all(request.as_bytes())
        .and_then(|_| upstream.write_all(&payload))
        .map_err(|err| format!("upstream write: {err}"))?;
    relay_http(&mut upstream, client)
}

/// Merge provider-specific extra parameters from the profile into the
/// upstream body. Routing/protocol-critical fields stay under HarnessOS
/// control; everything else (temperature, top_p, reasoning_effort, ...) is
/// passed through for the provider.
fn apply_profile_options(body: &mut Value, options: Option<&Value>) {
    let Some(Value::Object(options)) = options else {
        return;
    };
    for (key, value) in options {
        if matches!(
            key.as_str(),
            "model"
                | "messages"
                | "contents"
                | "stream"
                | "prompt"
                | "grammar"
                | "tools"
                | "tool_choice"
                | "api_key"
                | "key_file"
        ) {
            continue;
        }
        body[key] = value.clone();
    }
}

// ring is deprecated upstream in favour of post-quantum-capable aws-lc-rs;
// the static musl build keeps ring deliberately (no C toolchain dependency).
#[allow(deprecated)]
fn stream_cloud(
    profile: &Profile,
    _path: &str,
    body: &[u8],
    client: &mut TcpStream,
) -> Result<usize, String> {
    let base_url = profile
        .base_url
        .clone()
        .ok_or_else(|| "cloud profile has no base_url".to_string())?;
    let base = base_url.trim_end_matches('/');
    let (host, port) = https_host_port(base)?;
    let allow = profile
        .allow_host
        .clone()
        .ok_or_else(|| "cloud profile has no allow_host".to_string())?;
    if allow != format!("{host}:{port}") {
        return Err(format!(
            "base_url destination {host}:{port} is not allow_host {allow}"
        ));
    }
    let key = key_material(profile).ok_or_else(|| "cloud API key is missing".to_string())?;
    let mut request_body: Value =
        serde_json::from_slice(body).map_err(|err| format!("invalid chat body: {err}"))?;
    request_body["model"] = json!(profile.model);
    request_body["stream"] = json!(true);
    normalize_messages_for_cloud(&mut request_body);
    if let Some(object) = request_body.as_object_mut() {
        object.remove("grammar");
    }
    match profile.thinking.as_deref() {
        Some("disabled") => request_body["thinking"] = json!({"type": "disabled"}),
        Some("enabled") => {
            request_body["thinking"] = json!({"type": "enabled"});
            ensure_thinking_budget(&mut request_body);
        }
        // "default"/unset leaves the provider's own default. DeepSeek can
        // reason in that mode too, so the 512-token step must still be raised
        // or it returns an empty completion.
        _ => ensure_thinking_budget(&mut request_body),
    }
    apply_profile_options(&mut request_body, profile.options.as_ref());
    let payload = request_body.to_string();
    let endpoint = format!("{base}/chat/completions");
    let endpoint = endpoint
        .strip_prefix("https://")
        .unwrap_or(&endpoint)
        .split_once('/')
        .map(|(_, path)| format!("/{path}"))
        .unwrap_or_else(|| "/v1/chat/completions".to_string());
    let tcp = TcpStream::connect((host.as_str(), port))
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    tcp.set_read_timeout(Some(profile.timeout))
        .map_err(|err| err.to_string())?;
    let config =
        ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .map_err(|err| format!("TLS protocol versions: {err}"))?
            .with_root_certificates(root_store(profile)?)
            .with_no_client_auth();
    let server_name =
        ServerName::try_from(host.clone()).map_err(|err| format!("invalid server name: {err}"))?;
    let connection = ClientConnection::new(Arc::new(config), server_name)
        .map_err(|err| format!("TLS init: {err}"))?;
    let mut tls = StreamOwned::new(connection, tcp);
    let request = format!(
        "POST {endpoint} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    tls.write_all(request.as_bytes())
        .and_then(|_| tls.flush())
        .map_err(|err| format!("cloud write: {err}"))?;
    relay_http(&mut tls, client)
}

fn retryable_error(err: &str) -> bool {
    !(err.contains("HTTP 400")
        || err.contains("HTTP 401")
        || err.contains("HTTP 403")
        || err.contains("HTTP 404")
        || err.contains("not in allow_host")
        || err.contains("API key is missing"))
}

fn dispatch(profile: &Profile, path: &str, body: &[u8]) -> Result<String, String> {
    match profile.kind.as_str() {
        "local" | "dmr" => {
            let (_, response) = local_profile_request(profile, "POST", path, body, None)?;
            Ok(String::from_utf8_lossy(&response).to_string())
        }
        "anthropic" => anthropic_request(profile, path, body),
        "gemini" => gemini_request(profile, path, body),
        _ => cloud_request(profile, path, body),
    }
}

fn dispatch_with_retries(profile: &Profile, path: &str, body: &[u8]) -> Result<String, String> {
    let mut last_error = String::new();
    for attempt in 0..=profile.retries {
        match dispatch(profile, path, body) {
            Ok(response) => return Ok(response),
            Err(err) => {
                if attempt == profile.retries || !retryable_error(&err) {
                    return Err(err);
                }
                std::thread::sleep(Duration::from_millis(
                    profile.backoff_ms.saturating_mul(u64::from(attempt + 1)),
                ));
                last_error = err;
            }
        }
    }
    Err(last_error)
}

fn rate_limited(gateway: &Gateway, profile: &Profile) -> bool {
    let Some(limit) = profile.rate_limit_rpm else {
        return false;
    };
    if limit == 0 {
        return false;
    }
    let Ok(mut map) = gateway.rate.lock() else {
        return false;
    };
    let now = std::time::Instant::now();
    let entries = map.entry(profile.name.clone()).or_default();
    entries.retain(|instant| now.duration_since(*instant) < Duration::from_secs(60));
    if entries.len() >= limit as usize {
        return true;
    }
    entries.push(now);
    false
}

/// Durable per-profile usage written by agentd after each model reply.
/// Mirrors `harnessctl llm usage` without needing root/CLI access from an app.
fn durable_agent_usage() -> HashMap<String, Usage> {
    let mut totals: HashMap<String, Usage> = HashMap::new();
    let Ok(entries) = std::fs::read_dir("/var/lib/harness/agents") else {
        return totals;
    };
    for entry in entries.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("usage.jsonl")) else {
            continue;
        };
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let profile = value["profile"].as_str().unwrap_or("unknown").to_string();
            let entry = totals.entry(profile).or_default();
            entry.requests += 1;
            entry.input_tokens += value["input_tokens"].as_u64().unwrap_or(0);
            entry.output_tokens += value["output_tokens"].as_u64().unwrap_or(0);
        }
    }
    totals
}

fn durable_agent_models(gateway: &Gateway) -> Vec<Value> {
    let mut models: std::collections::BTreeMap<String, (String, u64, u64, u64, f64)> =
        std::collections::BTreeMap::new();
    let Ok(entries) = std::fs::read_dir("/var/lib/harness/agents") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("usage.jsonl")) else {
            continue;
        };
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let profile = value["profile"].as_str().unwrap_or("unknown").to_string();
            let model = value["model"].as_str().unwrap_or("unknown").to_string();
            let input = value["input_tokens"].as_u64().unwrap_or(0);
            let output = value["output_tokens"].as_u64().unwrap_or(0);
            let (cost_in, cost_out) = gateway
                .profiles
                .iter()
                .find(|candidate| candidate.name == profile)
                .map(|candidate| (candidate.input_cost, candidate.output_cost))
                .unwrap_or((0.0, 0.0));
            let cost =
                (input as f64 / 1_000_000.0) * cost_in + (output as f64 / 1_000_000.0) * cost_out;
            let entry = models
                .entry(model)
                .or_insert_with(|| (profile.clone(), 0, 0, 0, 0.0));
            entry.1 += 1;
            entry.2 += input;
            entry.3 += output;
            entry.4 += cost;
        }
    }
    models
        .into_iter()
        .map(|(model, (profile, requests, input, output, cost))| {
            json!({
                "model": model,
                "profile": profile,
                "requests": requests,
                "input_tokens": input,
                "output_tokens": output,
                "cost_usd": (cost * 1_000_000.0).round() / 1_000_000.0,
            })
        })
        .collect()
}

fn record_usage(gateway: &Gateway, profile: &Profile, response: &str) {
    let Ok(value) = serde_json::from_str::<Value>(response) else {
        return;
    };
    let input = value["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let output = value["usage"]["completion_tokens"].as_u64().unwrap_or(0);
    let cost = (input as f64 / 1_000_000.0) * profile.input_cost
        + (output as f64 / 1_000_000.0) * profile.output_cost;
    if let Ok(mut usage) = gateway.usage.lock() {
        let entry = usage.entry(profile.name.clone()).or_default();
        entry.requests += 1;
        entry.input_tokens += input;
        entry.output_tokens += output;
        entry.cost += cost;
    }
    if let Some(audit) = gateway.audit.as_ref() {
        let _ = audit.append(
            "llm",
            "llm.usage",
            json!({
                "profile": profile.name,
                "model": profile.model,
                "input_tokens": input,
                "output_tokens": output,
                "cost_usd": (cost * 1_000_000.0).round() / 1_000_000.0,
            }),
        );
    }
}

/// POST to an absolute HTTPS URL with extra headers and TLS verification.
#[allow(deprecated)] // ring provider: see stream_cloud
fn https_post(
    profile: &Profile,
    url: &str,
    headers: &[(&str, String)],
    payload: &str,
) -> Result<(u16, String), String> {
    let base = profile
        .base_url
        .clone()
        .ok_or_else(|| "cloud profile has no base_url".to_string())?;
    let _ = base;
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "provider URL must start with https://".to_string())?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host.to_string(),
            port.parse()
                .map_err(|_| "invalid provider port".to_string())?,
        ),
        None => (authority.to_string(), 443),
    };
    let allow = profile
        .allow_host
        .clone()
        .ok_or_else(|| "cloud profile has no allow_host".to_string())?;
    let actual = format!("{host}:{port}");
    let allowed = allow.split(',').any(|entry| entry.trim() == actual);
    if !allowed {
        return Err(format!(
            "provider destination {actual} is not in allow_host {allow}"
        ));
    }
    let path = &rest[authority.len()..];
    let path = if path.is_empty() { "/" } else { path };
    let tcp = TcpStream::connect((host.as_str(), port))
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    tcp.set_read_timeout(Some(profile.timeout))
        .map_err(|err| err.to_string())?;
    let config =
        ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .map_err(|err| format!("TLS protocol versions: {err}"))?
            .with_root_certificates(root_store(profile)?)
            .with_no_client_auth();
    let server_name =
        ServerName::try_from(host.clone()).map_err(|err| format!("invalid server name: {err}"))?;
    let connection = ClientConnection::new(Arc::new(config), server_name)
        .map_err(|err| format!("TLS init: {err}"))?;
    let mut tls = StreamOwned::new(connection, tcp);
    let mut request = format!("POST {path} HTTP/1.1\r\nHost: {host}\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    ));
    tls.write_all(request.as_bytes())
        .and_then(|_| tls.flush())
        .map_err(|err| format!("provider write: {err}"))?;
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match tls.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(_) if !data.is_empty() => break,
            Err(err) => return Err(format!("provider read: {err}")),
        }
    }
    let text = String::from_utf8_lossy(&data);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| "malformed provider response".to_string())?;
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let body = decode_http_body(head, body.as_bytes())?;
    Ok((status, String::from_utf8_lossy(&body).to_string()))
}

fn provider_key(profile: &Profile) -> Result<String, String> {
    key_material(profile).ok_or_else(|| "cloud API key is missing".to_string())
}

fn message_tool_calls(message: &Value) -> Vec<(String, String, Value)> {
    message["tool_calls"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    let name = item["function"]["name"]
                        .as_str()
                        .or_else(|| item["name"].as_str())?
                        .to_string();
                    let id = item["id"]
                        .as_str()
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("call_{}", index + 1));
                    let raw = item["function"]["arguments"].clone();
                    let arguments = match raw {
                        Value::String(text) => {
                            serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text))
                        }
                        other => other,
                    };
                    Some((id, name, arguments))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn anthropic_tools(body: &Value) -> Vec<Value> {
    body["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| {
                    let function = &tool["function"];
                    let name = function["name"].as_str()?;
                    let mut schema = function["parameters"].clone();
                    if schema.is_null() {
                        schema = json!({"type": "object"});
                    }
                    Some(json!({
                        "name": name,
                        "description": function["description"].as_str().unwrap_or(""),
                        "input_schema": schema,
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn native_anthropic_messages(body: &Value) -> (String, Vec<Value>) {
    let mut system = String::new();
    let mut messages = Vec::new();
    if let Some(items) = body["messages"].as_array() {
        for message in items {
            let role = message["role"].as_str().unwrap_or("user");
            let content = message["content"].as_str().unwrap_or("");
            if role == "system" {
                if !system.is_empty() {
                    system.push('\n');
                }
                system.push_str(content);
                continue;
            }
            if role == "assistant" {
                let calls = message_tool_calls(message);
                if calls.is_empty() {
                    messages.push(json!({"role": "assistant", "content": content}));
                } else {
                    let mut blocks = Vec::new();
                    if !content.is_empty() {
                        blocks.push(json!({"type": "text", "text": content}));
                    }
                    for (id, name, arguments) in calls {
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": id,
                            "name": name,
                            "input": arguments,
                        }));
                    }
                    messages.push(json!({"role": "assistant", "content": blocks}));
                }
                continue;
            }
            if role == "tool" {
                let id = message["tool_call_id"].as_str().unwrap_or("");
                if id.is_empty() {
                    messages.push(
                        json!({"role": "user", "content": format!("Tool result: {content}")}),
                    );
                } else {
                    messages.push(json!({
                        "role": "user",
                        "content": [{
                            "type": "tool_result",
                            "tool_use_id": id,
                            "content": content,
                        }],
                    }));
                }
                continue;
            }
            messages.push(json!({"role": "user", "content": content}));
        }
    }
    (system, messages)
}

fn openai_tool_response(parsed: &Value) -> Value {
    let mut text = String::new();
    let mut tool_calls = Vec::new();
    if let Some(parts) = parsed["content"].as_array() {
        for part in parts {
            match part["type"].as_str() {
                Some("text") => text.push_str(part["text"].as_str().unwrap_or("")),
                Some("tool_use") => {
                    let name = part["name"].as_str().unwrap_or("");
                    if name.is_empty() {
                        continue;
                    }
                    let id = part["id"]
                        .as_str()
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("call_{}", tool_calls.len() + 1));
                    let arguments = part["input"].clone();
                    tool_calls.push(json!({
                        "id": id,
                        "type": "function",
                        "function": {"name": name, "arguments": arguments.to_string()}
                    }));
                }
                _ => {}
            }
        }
    }
    let mut message = json!({"role": "assistant", "content": text});
    if !tool_calls.is_empty() {
        message["tool_calls"] = json!(tool_calls);
    }
    message
}

fn gemini_tools(body: &Value) -> Vec<Value> {
    body["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| {
                    let function = &tool["function"];
                    let name = function["name"].as_str()?;
                    Some(json!({
                        "name": name,
                        "description": function["description"].as_str().unwrap_or(""),
                        "parameters": function["parameters"].clone(),
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn native_gemini_contents(body: &Value) -> Vec<Value> {
    let mut contents = Vec::new();
    let mut tool_names = std::collections::HashMap::new();
    if let Some(items) = body["messages"].as_array() {
        for message in items {
            let role = message["role"].as_str().unwrap_or("user");
            let content = message["content"].as_str().unwrap_or("");
            if role == "system" {
                contents.push(json!({"role": "user", "parts": [{"text": content}]}));
                continue;
            }
            if role == "assistant" {
                let calls = message_tool_calls(message);
                let mut parts = Vec::new();
                if !content.is_empty() {
                    parts.push(json!({"text": content}));
                }
                for (id, name, arguments) in calls {
                    tool_names.insert(id, name.clone());
                    parts.push(json!({"functionCall": {"name": name, "args": arguments}}));
                }
                if parts.is_empty() {
                    parts.push(json!({"text": ""}));
                }
                contents.push(json!({"role": "model", "parts": parts}));
                continue;
            }
            if role == "tool" {
                let name = message["tool_call_id"]
                    .as_str()
                    .and_then(|id| tool_names.get(id))
                    .cloned()
                    .unwrap_or_default();
                if name.is_empty() {
                    contents.push(json!({"role": "user", "parts": [{"text": format!("Tool result: {content}")}]}));
                } else {
                    contents.push(json!({
                        "role": "user",
                        "parts": [{
                            "functionResponse": {
                                "name": name,
                                "response": {"result": content}
                            }
                        }]
                    }));
                }
                continue;
            }
            contents.push(json!({"role": "user", "parts": [{"text": content}]}));
        }
    }
    contents
}

/// Normalize a provider stop reason into the low-cardinality GenAI
/// `finish_reason` vocabulary. Unknown values stay lowercase custom strings.
fn normalize_finish_reason(provider: &str, reason: &str) -> String {
    let lower = reason.trim().to_ascii_lowercase();
    match provider {
        "anthropic" => match lower.as_str() {
            "end_turn" | "stop_sequence" | "pause_turn" => "stop".to_string(),
            "max_tokens" => "length".to_string(),
            "tool_use" => "tool_calls".to_string(),
            "refusal" => "content_filter".to_string(),
            _ => lower,
        },
        "gemini" => match lower.as_str() {
            "stop" => "stop".to_string(),
            "max_tokens" => "length".to_string(),
            "safety" | "recitation" | "blocklist" | "prohibited_content" | "spii" => {
                "content_filter".to_string()
            }
            "malformed_function_call" => "error".to_string(),
            _ => lower,
        },
        _ => lower,
    }
}

fn anthropic_request(profile: &Profile, path: &str, body: &[u8]) -> Result<String, String> {
    let key = provider_key(profile)?;
    let value: Value =
        serde_json::from_slice(body).map_err(|err| format!("invalid chat body: {err}"))?;
    let (system, messages) = native_anthropic_messages(&value);
    let max_tokens = value["max_tokens"].as_u64().unwrap_or(1024);
    let mut payload = json!({
        "model": profile.model,
        "max_tokens": max_tokens,
        "messages": messages,
    });
    let tools = anthropic_tools(&value);
    if !tools.is_empty() {
        payload["tools"] = json!(tools);
    }
    if !system.is_empty() {
        payload["system"] = json!(system);
    }
    if let Some(temperature) = value["temperature"].as_f64() {
        payload["temperature"] = json!(temperature);
    }
    apply_profile_options(&mut payload, profile.options.as_ref());
    let base = profile
        .base_url
        .clone()
        .ok_or_else(|| "anthropic profile has no base_url".to_string())?;
    let url = format!("{}/messages", base.trim_end_matches('/'));
    let (status, response) = https_post(
        profile,
        &url,
        &[
            ("x-api-key", key),
            ("anthropic-version", "2023-06-01".to_string()),
        ],
        &payload.to_string(),
    )?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "anthropic HTTP {status}: {}",
            &response[..response.len().min(300)]
        ));
    }
    let parsed: Value =
        serde_json::from_str(&response).map_err(|err| format!("invalid anthropic json: {err}"))?;
    let message = openai_tool_response(&parsed);
    let text = message["content"].as_str().unwrap_or("").to_string();
    let usage = parsed["usage"].clone();
    if path == "/completion" {
        return Ok(json!({"content": text, "stop": true}).to_string());
    }
    let input_tokens = usage["input_tokens"].as_u64().unwrap_or(0);
    let cache_read = usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
    let cache_write = usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
    let mut choice = json!({"message": message});
    if let Some(stop_reason) = parsed["stop_reason"].as_str() {
        choice["finish_reason"] = json!(normalize_finish_reason("anthropic", stop_reason));
    }
    let mut body = json!({
        "choices": [choice],
        "usage": {
            "prompt_tokens": input_tokens + cache_read + cache_write,
            "completion_tokens": usage["output_tokens"].as_u64().unwrap_or(0),
            "cache_read_input_tokens": cache_read,
            "cache_creation_input_tokens": cache_write,
        }
    });
    if let Some(id) = parsed["id"].as_str() {
        body["id"] = json!(id);
    }
    if let Some(model) = parsed["model"].as_str() {
        body["model"] = json!(model);
    }
    Ok(body.to_string())
}

fn gemini_request(profile: &Profile, path: &str, body: &[u8]) -> Result<String, String> {
    let key = provider_key(profile)?;
    let value: Value =
        serde_json::from_slice(body).map_err(|err| format!("invalid chat body: {err}"))?;
    let contents = native_gemini_contents(&value);
    let mut payload = json!({"contents": contents});
    let tools = gemini_tools(&value);
    if !tools.is_empty() {
        payload["tools"] = json!([{"functionDeclarations": tools}]);
    }
    payload["generationConfig"] = json!({
        "maxOutputTokens": value["max_tokens"].as_u64().unwrap_or(1024),
        "temperature": value["temperature"].as_f64().unwrap_or(0.0),
    });
    apply_profile_options(&mut payload, profile.options.as_ref());
    let model = profile
        .model
        .clone()
        .ok_or_else(|| "gemini profile has no model".to_string())?;
    let base = profile
        .base_url
        .clone()
        .ok_or_else(|| "gemini profile has no base_url".to_string())?;
    let url = format!(
        "{}/models/{}:generateContent?key={}",
        base.trim_end_matches('/'),
        model,
        key
    );
    let (status, response) = https_post(profile, &url, &[], &payload.to_string())?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "gemini HTTP {status}: {}",
            &response[..response.len().min(300)]
        ));
    }
    let parsed: Value =
        serde_json::from_str(&response).map_err(|err| format!("invalid gemini json: {err}"))?;
    let parts = parsed["candidates"][0]["content"]["parts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut text = String::new();
    let mut tool_calls = Vec::new();
    for part in parts {
        if let Some(value) = part["text"].as_str() {
            text.push_str(value);
        }
        if let Some(call) = part.get("functionCall") {
            let name = call["name"].as_str().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let arguments = call["args"].clone();
            tool_calls.push(json!({
                "id": format!("call_{}", tool_calls.len() + 1),
                "type": "function",
                "function": {"name": name, "arguments": arguments.to_string()}
            }));
        }
    }
    let usage = &parsed["usageMetadata"];
    if path == "/completion" {
        return Ok(json!({"content": text, "stop": true}).to_string());
    }
    let mut message = json!({"role": "assistant", "content": text});
    if !tool_calls.is_empty() {
        message["tool_calls"] = json!(tool_calls);
    }
    let mut choice = json!({"message": message});
    if let Some(finish) = parsed["candidates"][0]["finishReason"].as_str() {
        choice["finish_reason"] = json!(normalize_finish_reason("gemini", finish));
    }
    let mut body = json!({
        "choices": [choice],
        "usage": {
            "prompt_tokens": usage["promptTokenCount"].as_u64().unwrap_or(0),
            "completion_tokens": usage["candidatesTokenCount"].as_u64().unwrap_or(0),
            "cache_read_input_tokens": usage["cachedContentTokenCount"].as_u64().unwrap_or(0),
        }
    });
    if let Some(model) = parsed["modelVersion"].as_str() {
        body["model"] = json!(model);
    }
    Ok(body.to_string())
}

/// Ephemeral keys in /run/harness/llm (from fw_cfg) take precedence over the
/// profile's persistent key_file.
fn key_material(profile: &Profile) -> Option<String> {
    let dir = std::env::var("HARNESSOS_LLM_KEY_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/run/harness/llm"));
    let ephemeral = dir.join(format!("{}.key", profile.name));
    let read = |path: &PathBuf| {
        fs::read_to_string(path)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    let raw = read(&ephemeral).or_else(|| profile.key_file.as_ref().and_then(read))?;
    if harnessos_secret::looks_encrypted(&raw) {
        let pass_file = std::env::var("HARNESSOS_LLM_PASSPHRASE_FILE")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/run/harness/llm/passphrase"));
        let passphrase = harnessos_secret::read_passphrase_file(&pass_file).ok()?;
        return harnessos_secret::decrypt(&passphrase, &raw).ok();
    }
    Some(raw)
}

fn root_store(profile: &Profile) -> Result<RootCertStore, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = profile.ca_file.as_ref() {
        let data =
            fs::read(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        for cert in rustls_pemfile::certs(&mut Cursor::new(data)) {
            let cert = cert.map_err(|err| format!("invalid CA: {err}"))?;
            roots
                .add(cert)
                .map_err(|err| format!("cannot add CA: {err}"))?;
        }
    }
    Ok(roots)
}

/// OpenAI-compatible APIs require `tool_call_id` for role:"tool". HarnessOS
/// stores a simple role/content history, so flatten tool results into user
/// messages before sending them to a cloud provider.
fn normalize_messages_for_cloud(value: &mut Value) {
    let Some(messages) = value["messages"].as_array_mut() else {
        return;
    };
    for message in messages.iter_mut() {
        // Native tool history carries tool_call_id. Keep it intact for
        // providers that support native tools; only legacy bare tool messages
        // are flattened into user text.
        if message["role"].as_str() == Some("tool")
            && message
                .get("tool_call_id")
                .and_then(Value::as_str)
                .is_none()
        {
            let content = message["content"].as_str().unwrap_or("");
            *message = json!({
                "role": "user",
                "content": format!("Tool result: {content}"),
            });
        }
    }
}

#[allow(deprecated)] // ring provider: see stream_cloud
fn cloud_request(profile: &Profile, path: &str, body: &[u8]) -> Result<String, String> {
    let base_url = profile
        .base_url
        .clone()
        .ok_or_else(|| "cloud profile has no base_url".to_string())?;
    let base = base_url.trim_end_matches('/');
    let (host, port) = https_host_port(base)?;
    let allow = profile
        .allow_host
        .clone()
        .ok_or_else(|| "cloud profile has no allow_host".to_string())?;
    if allow != format!("{host}:{port}") {
        return Err(format!(
            "base_url destination {host}:{port} is not allow_host {allow}"
        ));
    }
    let key = key_material(profile).ok_or_else(|| "cloud API key is missing".to_string())?;

    let (request_body, completion) = if path == "/completion" {
        let value: Value = serde_json::from_slice(body)
            .map_err(|err| format!("invalid completion body: {err}"))?;
        let prompt = value["prompt"].as_str().unwrap_or("");
        let chat = json!({
            "model": profile.model,
            "messages": [{"role": "user", "content": prompt}],
            "max_tokens": value["n_predict"].as_u64().unwrap_or(256),
            "temperature": value["temperature"].as_f64().unwrap_or(0.0),
            "stream": false,
        });
        let mut chat = chat;
        apply_profile_options(&mut chat, profile.options.as_ref());
        (chat, true)
    } else {
        let mut value: Value =
            serde_json::from_slice(body).map_err(|err| format!("invalid chat body: {err}"))?;
        value["model"] = json!(profile.model);
        value["stream"] = json!(false);
        normalize_messages_for_cloud(&mut value);
        if let Some(object) = value.as_object_mut() {
            object.remove("grammar");
        }
        match profile.thinking.as_deref() {
            Some("disabled") => value["thinking"] = json!({"type": "disabled"}),
            Some("enabled") => {
                value["thinking"] = json!({"type": "enabled"});
                ensure_thinking_budget(&mut value);
            }
            _ => ensure_thinking_budget(&mut value),
        }
        apply_profile_options(&mut value, profile.options.as_ref());
        (value, false)
    };

    let tcp = TcpStream::connect((host.as_str(), port))
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    tcp.set_read_timeout(Some(profile.timeout))
        .map_err(|err| err.to_string())?;
    let config =
        ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .map_err(|err| format!("TLS protocol versions: {err}"))?
            .with_root_certificates(root_store(profile)?)
            .with_no_client_auth();
    let server_name =
        ServerName::try_from(host.clone()).map_err(|err| format!("invalid server name: {err}"))?;
    let connection = ClientConnection::new(Arc::new(config), server_name)
        .map_err(|err| format!("TLS init: {err}"))?;
    let mut tls = StreamOwned::new(connection, tcp);

    let endpoint = format!("{base}/chat/completions");
    let endpoint = endpoint
        .strip_prefix("https://")
        .unwrap_or(&endpoint)
        .split_once('/')
        .map(|(_, path)| format!("/{path}"))
        .unwrap_or_else(|| "/v1/chat/completions".to_string());
    let payload = request_body.to_string();
    let request = format!(
        "POST {endpoint} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    tls.write_all(request.as_bytes())
        .and_then(|_| tls.flush())
        .map_err(|err| format!("cloud write: {err}"))?;
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match tls.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            // Some HTTPS servers close without TLS close_notify; accept EOF once
            // the response bytes have been received.
            Err(_) if !data.is_empty() => break,
            Err(err) => return Err(format!("cloud read: {err}")),
        }
    }
    let text = String::from_utf8_lossy(&data);
    let (head, response_body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| "malformed cloud response".to_string())?;
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let response_body =
        String::from_utf8_lossy(&decode_http_body(head, response_body.as_bytes())?).to_string();
    if !(200..300).contains(&status) {
        return Err(format!(
            "cloud HTTP {status}: {}",
            &response_body[..response_body.len().min(300)]
        ));
    }
    if !completion {
        return Ok(response_body);
    }
    let value: Value =
        serde_json::from_str(&response_body).map_err(|err| format!("invalid cloud json: {err}"))?;
    let content = value["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("");
    Ok(json!({"content": content, "stop": true}).to_string())
}

fn https_host_port(base_url: &str) -> Result<(String, u16), String> {
    let rest = base_url
        .strip_prefix("https://")
        .ok_or_else(|| "cloud base_url must start with https://".to_string())?;
    let authority = rest.split('/').next().unwrap_or(rest);
    match authority.rsplit_once(':') {
        Some((host, port)) => Ok((
            host.to_string(),
            port.parse().map_err(|_| "invalid cloud port".to_string())?,
        )),
        None => Ok((authority.to_string(), 443)),
    }
}

fn backend_healthy(profile: &Profile) -> bool {
    match profile.kind.as_str() {
        "local" => {
            profile.local_url.is_some()
                && local_profile_request(profile, "GET", "/health", &[], None).is_ok()
        }
        "dmr" => {
            profile.local_url.is_some()
                && profile.model.is_some()
                && local_profile_request(profile, "GET", "/v1/models", &[], None).is_ok()
        }
        "openai" => profile
            .key_file
            .as_ref()
            .map(|path| path.is_file())
            .unwrap_or(false),
        _ => false,
    }
}

#[cfg(test)]
mod response_tests {
    use super::{
        apply_profile_options, decode_chunked, decode_http_body, read_request, Profile, MAX_BODY,
    };
    use std::time::Duration;

    #[test]
    fn decodes_chunked_json() {
        let body = b"4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        let decoded = decode_chunked(body).expect("chunked");
        assert_eq!(decoded, b"{\"a\":1}");
    }

    #[test]
    fn decodes_http_body_chunked() {
        let body = b"5\r\nhello\r\n0\r\n\r\n";
        let decoded = decode_http_body("Transfer-Encoding: chunked", body).expect("body");
        assert_eq!(decoded, b"hello");
    }

    #[test]
    fn disables_local_thinking() {
        let body = b"{\"messages\":[{\"role\":\"user\",\"content\":\"hi\"}]}";
        let decoded: serde_json::Value =
            serde_json::from_slice(&super::local_chat_body(body, None)).expect("json");
        assert_eq!(decoded["chat_template_kwargs"]["enable_thinking"], false);
    }

    #[test]
    fn local_chat_preserves_native_tools() {
        let body = b"{\"messages\":[{\"role\":\"user\",\"content\":\"hi\"}],\"tools\":[{\"type\":\"function\",\"function\":{\"name\":\"web_search\"}}],\"tool_choice\":\"auto\"}";
        let decoded: serde_json::Value =
            serde_json::from_slice(&super::local_chat_body(body, None)).expect("json");
        assert_eq!(decoded["tools"][0]["function"]["name"], "web_search");
        assert_eq!(decoded["tool_choice"], "auto");
        assert_eq!(decoded["chat_template_kwargs"]["enable_thinking"], false);
    }

    #[test]
    fn local_url_comes_from_harness_config() {
        let path = std::env::temp_dir().join(format!(
            "harnessos-llmgw-local-url-{}.toml",
            std::process::id()
        ));
        std::fs::write(
            &path,
            "[model]\nlocal_url = \"http://10.0.2.2:8081\"\nexternal = true\n",
        )
        .unwrap();
        let mut profiles = vec![Profile {
            name: "local".to_string(),
            provider: Some("Local".to_string()),
            kind: "local".to_string(),
            local_url: Some("http://127.0.0.1:8081".to_string()),
            base_url: None,
            model: None,
            key_file: None,
            allow_host: None,
            ca_file: None,
            data_egress: false,
            timeout: Duration::from_secs(120),
            input_cost: 0.0,
            output_cost: 0.0,
            retries: 2,
            backoff_ms: 300,
            rate_limit_rpm: None,
            thinking: None,
            options: None,
        }];
        super::apply_harness_local_url_from(&mut profiles, &path.to_string_lossy());
        assert_eq!(
            profiles[0].local_url.as_deref(),
            Some("http://10.0.2.2:8081")
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dmr_request_uses_engines_path_and_model_id() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let read = std::io::Read::read(&mut stream, &mut buffer).expect("read");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let Some(head_end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..head_end]);
                let length = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("Content-Length: "))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if request.len() >= head_end + 4 + length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request).to_string();
            assert!(
                request.starts_with("POST /engines/v1/chat/completions "),
                "{request}"
            );
            assert!(request.contains("\"model\":\"ai/smollm2\""), "{request}");
            let body = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            std::io::Write::write_all(&mut stream, response.as_bytes()).expect("write");
        });
        let url = format!("http://{addr}");
        let body = br#"{"model":"local","messages":[{"role":"user","content":"hi"}],"chat_template_kwargs":{"enable_thinking":false}}"#;
        let (status, response) =
            super::dmr_request(&url, "POST", "/v1/chat/completions", body, "ai/smollm2")
                .expect("dmr request");
        assert_eq!(status, 200);
        assert!(String::from_utf8_lossy(&response).contains("ok"));
        server.join().expect("server");
    }

    #[test]
    fn dmr_path_model_and_body_translation() {
        let body = br#"{"model":"qwen","messages":[{"role":"user","content":"hi"}],"stream":true}"#;
        let translated = super::dmr_chat_body(body, "ai/smollm2");
        let value: serde_json::Value = serde_json::from_slice(&translated).expect("json");
        assert_eq!(value["model"], "ai/smollm2");
        assert_eq!(value["stream"], true);
        assert!(value.get("chat_template_kwargs").is_none());
        assert_eq!(
            super::dmr_upstream_path("/v1/chat/completions"),
            "/engines/v1/chat/completions"
        );
        assert_eq!(super::dmr_upstream_path("/v1/models"), "/engines/v1/models");
    }

    #[test]
    fn applies_local_sampling_from_harness_config() {
        let mut body = serde_json::json!({"messages": [], "temperature": 0.0});
        let model = harnessos_config::ModelConfig {
            temperature: 0.25,
            top_p: 0.9,
            top_k: 80,
            repeat_penalty: 1.2,
            repeat_last_n: 64,
            seed: 7,
            ..harnessos_config::ModelConfig::default()
        };
        super::apply_local_sampling(&mut body, &model);
        assert_eq!(body["temperature"], 0.25);
        assert_eq!(body["top_p"], 0.9);
        assert_eq!(body["top_k"], 80);
        assert_eq!(body["repeat_penalty"], 1.2);
        assert_eq!(body["repeat_last_n"], 64);
        assert_eq!(body["seed"], 7);
    }

    #[test]
    fn default_thinking_inherits_the_global_flag() {
        let config = serde_json::json!({
            "thinking": true,
            "profiles": {
                "inherit": {"protocol": "openai", "thinking": "default"},
                "missing": {"protocol": "openai"},
                "disabled": {"protocol": "openai", "thinking": "disabled"},
                "enabled": {"protocol": "openai", "thinking": "enabled"}
            }
        });
        let profiles = super::parse_profiles(&config).expect("profiles");
        let find = |name: &str| {
            profiles
                .iter()
                .find(|profile| profile.name == name)
                .and_then(|profile| profile.thinking.clone())
        };
        assert_eq!(find("inherit").as_deref(), Some("enabled"));
        assert_eq!(find("missing").as_deref(), Some("enabled"));
        assert_eq!(find("disabled").as_deref(), Some("disabled"));
        assert_eq!(find("enabled").as_deref(), Some("enabled"));
        let off = serde_json::json!({
            "thinking": false,
            "profiles": {"inherit": {"protocol": "openai", "thinking": "default"}}
        });
        let profiles = super::parse_profiles(&off).expect("profiles off");
        assert_eq!(profiles[0].thinking.as_deref(), Some("disabled"));
    }

    #[test]
    fn thinking_budget_floor_applies() {
        let previous = std::env::var("HARNESSOS_THINKING_MAX_TOKENS").ok();
        std::env::remove_var("HARNESSOS_THINKING_MAX_TOKENS");
        let mut body = serde_json::json!({"max_tokens": 512});
        super::ensure_thinking_budget(&mut body);
        assert_eq!(body["max_tokens"], 32_768);
        let mut explicit = serde_json::json!({"max_tokens": 512});
        std::env::set_var("HARNESSOS_THINKING_MAX_TOKENS", "2048");
        super::ensure_thinking_budget(&mut explicit);
        assert_eq!(explicit["max_tokens"], 2048);
        match previous {
            Some(value) => std::env::set_var("HARNESSOS_THINKING_MAX_TOKENS", value),
            None => std::env::remove_var("HARNESSOS_THINKING_MAX_TOKENS"),
        }
    }

    #[test]
    fn profile_options_merge_without_rerouting() {
        let mut body = serde_json::json!({"model": "old", "messages": [], "temperature": 0.0});
        apply_profile_options(
            &mut body,
            Some(&serde_json::json!({
                "model": "hijack",
                "messages": "hijack",
                "stream": true,
                "temperature": 0.2,
                "top_p": 0.9,
                "reasoning_effort": "high"
            })),
        );
        assert_eq!(body["model"], "old");
        assert_eq!(body["messages"], serde_json::json!([]));
        assert_eq!(body["temperature"], 0.2);
        assert_eq!(body["top_p"], 0.9);
        assert_eq!(body["reasoning_effort"], "high");
        assert!(body.get("stream").is_none());
    }

    #[test]
    fn decodes_content_length() {
        let decoded = decode_http_body("Content-Length: 2", b"{\"a\":1}").expect("body");
        assert_eq!(decoded, b"{\"");
    }

    #[test]
    fn selected_profile_must_match_session_or_agent_default() {
        let dir = std::env::temp_dir().join(format!(
            "llmgw-selection-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        harnessos_llm_config::write_agent_default_profile(&dir, "a-assistant", "local").unwrap();
        assert!(super::check_model_selection("a-assistant", "local", None, &dir).is_ok());
        assert!(super::check_model_selection("a-assistant", "deepseek", None, &dir).is_err());

        harnessos_llm_config::write_session_model(&dir, "a-assistant", "s-1", "deepseek", "user")
            .unwrap();
        assert!(super::check_model_selection("a-assistant", "deepseek", Some("s-1"), &dir).is_ok());
        assert!(super::check_model_selection("a-assistant", "local", Some("s-1"), &dir).is_err());
        // A session without an override still falls back to the agent default.
        assert!(super::check_model_selection("a-assistant", "local", Some("s-new"), &dir).is_ok());
        assert!(super::check_model_selection("a-other", "local", None, &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn oversized_request_is_rejected_before_reading_the_body() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let client = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(addr).expect("connect");
            let head = format!(
                "POST /v1/chat/completions HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
                MAX_BODY + 1
            );
            std::io::Write::write_all(&mut stream, head.as_bytes()).expect("write");
        });
        let (mut stream, _) = listener.accept().expect("accept");
        let err = read_request(&mut stream).expect_err("oversized body");
        assert_eq!(err, "request body too large");
        client.join().expect("client");
        const _: () = assert!(MAX_BODY >= 32 * 1024 * 1024);
    }
}
