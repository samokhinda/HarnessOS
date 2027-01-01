//! harnessctl — HarnessOS control CLI.
//!
//! harnessd control socket: `status`, `health`, `stop`.
//! agentd socket: `agent-status`, `ask "<text>"`, `chat` (interactive ReAct loop).

// Logging must never panic: the CLI is built with `panic = "abort"` and a
// full filesystem turns `println!`/`eprintln!` into ENOSPC -> abort. These
// macros ignore write errors (approval/console flows must not die on logs).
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
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_CONTROL: &str = "/run/harness/control.sock";
const DEFAULT_AGENT: &str = "/run/harness/agent.sock";
const DEFAULT_TOOLD: &str = "/run/harness/tools.sock";
const DEFAULT_AUDIT: &str = "/var/lib/harness/audit.jsonl";
// Stream reads are idle timeouts between events. Between the `step` event and
// the first model token the agent emits nothing while llama-server prefills
// the prompt: 16 tools ≈ 2369 prompt tokens, ~25-30 minutes on a TCG CI guest
// (no KVM). 1800s cut exactly there, so the whole chain (harnessctl, harnessd
// rpc_chat, llm-client, llmgw) budgets 3600s per call.
const AGENT_TIMEOUT: Duration = Duration::from_secs(3600);

const ALIASES: &[&str] = &[
    "version",
    "help",
    "status",
    "health",
    "metrics",
    "stop",
    "start",
    "agent-status",
    "approvals",
    "approve",
    "ask",
    "run",
    "chat",
    "eval",
    "logs",
    "replay",
    "tools",
    "tool-call",
    "checkpoint",
    "transcript",
    "trace",
    "remote",
    "llm",
    "doctor",
    "agent",
    "memory",
];

/// Busybox-style multi-call dispatch: `version` (symlink) becomes `harnessctl version`.
fn effective_args(program: &str, mut args: Vec<String>) -> Vec<String> {
    if program != "harnessctl" && ALIASES.contains(&program) {
        args.insert(0, program.to_string());
    }
    args
}

fn main() -> ExitCode {
    // args_os + lossy decoding: an interactive line can carry a half-deleted
    // UTF-8 character (console Backspace editing), and env::args() would panic
    // on it with "called `Result::unwrap()` on an `Err` value".
    let raw: Vec<String> = env::args_os()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let program = raw
        .first()
        .and_then(|value| std::path::Path::new(value).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("harnessctl")
        .to_string();
    let args = effective_args(&program, raw.into_iter().skip(1).collect());
    match args.first().map(String::as_str) {
        Some("version") | Some("--version") | Some("-V") => {
            println!("harnessctl {VERSION}");
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") | None => {
            print_help();
            ExitCode::SUCCESS
        }
        Some("help") => {
            match args.get(1).map(String::as_str) {
                Some(topic) => print_topic_help(topic),
                None => print_help(),
            }
            ExitCode::SUCCESS
        }
        Some("status") => call_control("status"),
        Some("health") => health(),
        Some("metrics") => metrics(),
        Some("stop") => call_control("stop"),
        Some("start") => call_control("start"),
        Some("agent") => agent_command(&args[1..]),
        Some("memory") => memory_command(&args[1..]),
        Some("web") => web_command(&args[1..]),
        Some("app") => app_command(&args[1..]),
        Some("pkg") => pkg_command(&args[1..]),
        Some("trust") => trust_command(&args[1..]),
        Some("manifest") => manifest_command(&args[1..]),
        Some("approvals") => approvals(),
        Some("approve") => approve(&args[1..]),
        Some("grants") => grants_command(&args[1..]),
        Some("agent-status") => match agent_call("status", json!({})) {
            Ok(reply) => {
                println!("{}", reply);
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        },
        Some("run") => run_task(&args[1..]),
        Some("ask") => {
            let mut stream = false;
            let mut parts = Vec::new();
            for argument in &args[1..] {
                if argument == "--stream" {
                    stream = true;
                } else {
                    parts.push(argument.clone());
                }
            }
            let text = parts.join(" ");
            if text.trim().is_empty() {
                eprintln!("harnessctl: usage: harnessctl ask [--stream] \"<question>\"");
                return ExitCode::from(2);
            }
            if stream {
                return stream_ask(&text);
            }
            let session = match ensure_cli_session(None) {
                Ok(value) => value,
                Err(err) => return fail(&err),
            };
            let request = json!({
                "message": text,
                "session": session["session"],
                "model": session["profile"],
                "model_source": session["source"],
            });
            match agent_call("chat", request) {
                Ok(reply) => {
                    let mut session = None;
                    process(reply, &mut session, false)
                }
                Err(err) => fail(&err),
            }
        }
        Some("chat") => chat(),
        Some("remote") => remote(&args[1..]),
        Some("llm") => llm(&args[1..]),
        Some("audit-event") => audit_event(&args[1..]),
        Some("tutorial") => tutorial(),
        Some("doctor") => doctor(),
        Some("slot") => slot(&args[1..]),
        Some("session") => session_command(&args[1..]),
        Some("model") => model(&args[1..]),
        Some("logs") => logs(&args[1..]),
        Some("replay") => match args.get(1) {
            Some(session) => replay(session),
            None => {
                eprintln!("harnessctl: usage: harnessctl replay <session>");
                ExitCode::from(2)
            }
        },
        Some("eval") => {
            let limit = parse_limit(&args[1..]).unwrap_or(10);
            match agent_call_timeout("eval", json!({ "limit": limit }), Duration::from_secs(3600)) {
                Ok(value) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                    );
                    let passed = value["passed"].as_u64().unwrap_or(0);
                    let total = value["total"].as_u64().unwrap_or(0);
                    if passed == total {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(err) => fail(&err),
            }
        }
        Some("tools") => match toold_call("tools/list", json!({})) {
            Ok(value) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        },
        Some("checkpoint") => checkpoint_command(&args[1..]),
        Some("storage") => storage_command(&args[1..]),
        Some("runtime") => runtime_command(&args[1..]),
        Some("schedule") => schedule_ctl_command(&args[1..]),
        Some("transcript") => transcript_command(&args[1..]),
        Some("trace") => trace_command(&args[1..]),
        Some("jobs") => jobs_command(&args[1..]),
        Some("answer") => {
            let Some(session) = args.get(1) else {
                eprintln!("harnessctl: usage: harnessctl answer <session> '<text>'");
                return ExitCode::from(2);
            };
            let Some(text) = args.get(2) else {
                eprintln!("harnessctl: usage: harnessctl answer <session> '<text>'");
                return ExitCode::from(2);
            };
            let safe: String = session
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            let dir = std::path::Path::new("/work/.harness/questions");
            if let Err(err) = std::fs::create_dir_all(dir) {
                eprintln!("harnessctl: cannot create question dir: {err}");
                return ExitCode::FAILURE;
            }
            if let Err(err) = std::fs::write(dir.join(format!("{safe}.answer")), text) {
                eprintln!("harnessctl: cannot write answer: {err}");
                return ExitCode::FAILURE;
            }
            println!("answer delivered to {session}");
            ExitCode::SUCCESS
        }
        Some("ota") => {
            let (Some(action), Some(seed)) = (
                args.get(1),
                args.iter()
                    .position(|a| a == "--seed")
                    .and_then(|i| args.get(i + 1)),
            ) else {
                eprintln!("harnessctl: usage: harnessctl ota pubkey|sign --seed <hex> [manifest]");
                return ExitCode::from(2);
            };
            let seed = match harnessos_oci::seed_from_hex(seed) {
                Ok(seed) => seed,
                Err(err) => return fail(&format!("seed: {err}")),
            };
            let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(seed));
            match action.as_str() {
                "build" => {
                    let (Some(payload), Some(out)) = (args.get(2), args.get(3)) else {
                        eprintln!("harnessctl: ota build <payload> <out-dir> --seed <hex>");
                        return ExitCode::from(2);
                    };
                    let bytes = match std::fs::read(payload) {
                        Ok(bytes) => bytes,
                        Err(err) => return fail(&format!("read {payload}: {err}")),
                    };
                    let mut hasher = sha2::Sha256::new();
                    use sha2::Digest as _;
                    hasher.update(&bytes);
                    let digest = hex_lower(&hasher.finalize());
                    let flag = |name: &str| {
                        args.iter()
                            .position(|arg| arg == name)
                            .and_then(|i| args.get(i + 1))
                            .map(String::as_str)
                    };
                    let compression = flag("--compression").unwrap_or("zstd");
                    let version = flag("--version").unwrap_or("1.13.0");
                    let key_id = flag("--key-id").unwrap_or("update");
                    if !matches!(key_id, "update" | "update-next") {
                        return fail("--key-id must be update or update-next");
                    }
                    let security_version = match flag("--security-version") {
                        // Upper bound: the UEFI anti-rollback counter
                        // (HarnessSecurityVersion) is a u32 variable.
                        Some(text) => match text.parse::<u64>() {
                            Ok(v) if (1..=u32::MAX as u64).contains(&v) => v,
                            _ => {
                                return fail(
                                    "--security-version must be an integer in 1..=4294967295",
                                );
                            }
                        },
                        None => 1,
                    };
                    let manifest = serde_json::json!({
                        "format":"harnessos.ota/v1",
                        "id":"harnessos-ota",
                        "version":version,
                        "security_version":security_version,
                        "target":"rootfs-slot",
                        "architecture":"x86_64",
                        "key_id":key_id,
                        "created_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
                        "payload": {
                            "path":"payload/rootfs.ext4.zst",
                            "format":"ext4",
                            "compression":compression,
                            "size":bytes.len(),
                            "sha256":format!("sha256:{digest}")
                        }
                    });
                    let manifest_bytes = match serde_json::to_vec(&manifest) {
                        Ok(bytes) => bytes,
                        Err(err) => return fail(&format!("manifest: {err}")),
                    };
                    let out = std::path::Path::new(out);
                    let payload_dir = out.join("payload");
                    if let Err(err) = std::fs::create_dir_all(&payload_dir) {
                        return fail(&format!("create {out:?}: {err}"));
                    }
                    if let Err(err) = std::fs::write(payload_dir.join("rootfs.ext4.zst"), &bytes) {
                        return fail(&format!("write payload: {err}"));
                    }
                    if let Err(err) = std::fs::write(out.join("manifest.json"), &manifest_bytes) {
                        return fail(&format!("write manifest: {err}"));
                    }
                    let signature = key.sk.sign(&manifest_bytes, None);
                    let signature_hex = signature
                        .as_ref()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>();
                    if let Err(err) = std::fs::write(out.join("manifest.sig"), signature_hex) {
                        return fail(&format!("write signature: {err}"));
                    }
                    let tar_path = out.with_extension("tar");
                    let status = std::process::Command::new("tar")
                        .args([
                            "-cf",
                            tar_path.to_str().unwrap_or("ota.tar"),
                            "-C",
                            out.to_str().unwrap_or("."),
                            "manifest.json",
                            "manifest.sig",
                            "payload",
                        ])
                        .status();
                    match status {
                        Ok(status) if status.success() => {
                            println!("ota package: {}", tar_path.display());
                            ExitCode::SUCCESS
                        }
                        Ok(status) => fail(&format!("tar failed: {status}")),
                        Err(err) => fail(&format!("tar: {err}")),
                    }
                }
                "pubkey" => {
                    println!(
                        "{}",
                        key.pk
                            .as_ref()
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                    );
                    ExitCode::SUCCESS
                }
                "sign" => {
                    let Some(path) = args.get(2) else {
                        eprintln!("harnessctl: ota sign requires a manifest path");
                        return ExitCode::from(2);
                    };
                    let bytes = match std::fs::read(path) {
                        Ok(bytes) => bytes,
                        Err(err) => return fail(&format!("read {path}: {err}")),
                    };
                    let signature = key.sk.sign(&bytes, None);
                    println!(
                        "{}",
                        signature
                            .as_ref()
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                    );
                    ExitCode::SUCCESS
                }
                other => fail(&format!("unknown ota action '{other}'")),
            }
        }
        Some("system") => {
            let value = match control_call_params("status", json!({})) {
                Ok(value) => value,
                Err(err) => return fail(&err),
            };
            let services: Vec<Value> = value
                .get("services")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter(|item| {
                            item.get("name")
                                .and_then(Value::as_str)
                                .map(|name| name.starts_with("system-"))
                                .unwrap_or(false)
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"system_services": services}))
                    .unwrap_or_else(|_| "{}".to_string())
            );
            ExitCode::SUCCESS
        }
        Some("system-call") => {
            let (Some(role), Some(method)) = (args.get(1), args.get(2)) else {
                eprintln!(
                    "harnessctl: usage: harnessctl system-call <role> <method> '[json params]'"
                );
                return ExitCode::from(2);
            };
            let params = match args.get(3) {
                Some(raw) => serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!({})),
                None => json!({}),
            };
            let socket = std::path::PathBuf::from(format!("/run/harness/system/{role}.sock"));
            let stream = match std::os::unix::net::UnixStream::connect(&socket) {
                Ok(stream) => stream,
                Err(err) => {
                    eprintln!("harnessctl: system agent unavailable: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
            let mut writer = stream.try_clone().expect("socket clone");
            if writer.write_all(format!("{request}\n").as_bytes()).is_err() {
                return ExitCode::FAILURE;
            }
            let mut reader = std::io::BufReader::new(stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                return ExitCode::FAILURE;
            }
            println!("{}", line.trim());
            ExitCode::SUCCESS
        }
        Some("otel-probe") => {
            let Some(endpoint) = args.get(1) else {
                eprintln!("harnessctl: usage: harnessctl otel-probe <http-loopback-endpoint>");
                return ExitCode::from(2);
            };
            let exporter = match harnessos_observability::OtlpExporter::new(endpoint) {
                Ok(exporter) => exporter,
                Err(err) => {
                    eprintln!("harnessctl: invalid OTLP endpoint: {err}");
                    return ExitCode::from(2);
                }
            };
            let writer = match harnessos_observability::SpanWriter::open_with_otlp(
                "/tmp/harness-otel-probe.jsonl",
                exporter,
            ) {
                Ok(writer) => writer,
                Err(err) => {
                    eprintln!("harnessctl: cannot open probe writer: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let trace = harnessos_observability::trace_id_for_session("otel-probe");
            let mut attrs = serde_json::Map::new();
            attrs.insert(
                "gen_ai.operation.name".to_string(),
                serde_json::json!("execute_tool"),
            );
            attrs.insert(
                "gen_ai.tool.name".to_string(),
                serde_json::json!("otel-probe"),
            );
            attrs.insert("harness.probe".to_string(), serde_json::json!(true));
            writer
                .start(&trace, None, "execute_tool otel-probe", attrs)
                .end_with([("harness.probe.ok".to_string(), serde_json::json!(true))]);
            println!("otel-probe: span exported to {endpoint}");
            ExitCode::SUCCESS
        }
        Some("tool-call") => {
            let Some(name) = args.get(1) else {
                eprintln!("harnessctl: usage: harnessctl tool-call <name> '<json arguments>'");
                eprintln!("examples:");
                eprintln!("  harnessctl tool-call calc '{{\"expression\":\"17*23\"}}'");
                eprintln!("  harnessctl tool-call fs.read '{{\"path\":\"/work/hello.txt\"}}'");
                eprintln!("  harnessctl tool-call fs.write '{{\"path\":\"/work/a.txt\",\"content\":\"hi\"}}'");
                return ExitCode::from(2);
            };
            let arguments = match args.get(2) {
                Some(raw) => match serde_json::from_str::<Value>(raw) {
                    Ok(value) => value,
                    Err(err) => {
                        eprintln!("harnessctl: invalid arguments json: {err}");
                        eprintln!("  hint: arguments are a JSON object, e.g. '{{\"expression\":\"17*23\"}}'");
                        return ExitCode::from(2);
                    }
                },
                None => json!({}),
            };
            match toold_call(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            ) {
                Ok(value) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&err),
            }
        }
        Some(command) => {
            eprintln!("harnessctl: unknown command '{command}' (try --help)");
            ExitCode::from(2)
        }
    }
}

/// One-shot headless run: `harnessctl run [--json] [--session-id ID] "task"`.
/// With --json every agent stream event is printed as one JSON line; without
/// it only the final answer goes to stdout and progress goes to stderr.
fn pending_files() -> Vec<(Option<String>, PathBuf)> {
    if let Ok(path) = env::var("HARNESSOS_PENDING") {
        return vec![(None, PathBuf::from(path))];
    }
    let mut files = Vec::new();
    let active = std::fs::read_to_string("/var/lib/harness/default-agent")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if let Some(id) = &active {
        files.push((
            Some(id.clone()),
            PathBuf::from(format!(
                "/var/lib/harness/agents/{id}/sessions.pending.json"
            )),
        ));
    }
    if let Ok(entries) = fs::read_dir("/var/lib/harness/agents") {
        for entry in entries.flatten() {
            let id = entry.file_name().to_string_lossy().to_string();
            if !id.starts_with("a-") {
                continue;
            }
            let path = entry.path().join("sessions.pending.json");
            if !path.exists() {
                continue;
            }
            if files.iter().any(|(known, known_path)| {
                known.as_deref() == Some(id.as_str()) && known_path == &path
            }) {
                continue;
            }
            files.push((Some(id), path));
        }
    }
    let legacy = PathBuf::from("/var/lib/harness/sessions.pending.json");
    if legacy.exists() {
        files.push((None, legacy));
    }
    files
}

fn load_pending() -> Result<Value, String> {
    let mut merged = serde_json::Map::new();
    for (agent, path) in pending_files() {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
        };
        let value: Value = serde_json::from_str(&text)
            .map_err(|err| format!("invalid {}: {err}", path.display()))?;
        let Some(items) = value.as_object() else {
            return Err(format!(
                "invalid {}: pending approvals must be an object",
                path.display()
            ));
        };
        for (session, item) in items {
            let mut item = item.clone();
            if let Some(agent) = &agent {
                if let Some(object) = item.as_object_mut() {
                    object.insert("_agent".to_string(), json!(agent));
                }
            }
            merged.insert(session.clone(), item);
        }
    }
    Ok(Value::Object(merged))
}

fn approvals() -> ExitCode {
    let value = match load_pending() {
        Ok(value) => value,
        Err(err) => return fail(&err),
    };
    let Some(map) = value.as_object() else {
        eprintln!("harnessctl: pending approvals is not a JSON object");
        return ExitCode::from(2);
    };
    if map.is_empty() {
        println!("no pending approvals");
        return ExitCode::SUCCESS;
    }
    for (session, pending) in map {
        let tool = pending["tool"].as_str().unwrap_or("?");
        let digest = pending["state_digest"].as_str().unwrap_or("—");
        let created = pending["created_ms"].as_u64().unwrap_or(0);
        let age = if created == 0 {
            "—".to_string()
        } else {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            format!("{}s", now.saturating_sub(created) / 1000)
        };
        let path = pending["arguments"]["path"].as_str().unwrap_or("");
        let agent = pending["_agent"].as_str().unwrap_or("");
        let kind = pending["kind"].as_str().unwrap_or("chat");
        let action = pending["action"].as_str().unwrap_or("");
        println!("session: {session}");
        if !agent.is_empty() {
            println!("  agent: {agent}");
        }
        println!("  kind: {kind}");
        if !action.is_empty() {
            println!("  action: {action}");
        }
        println!("  tool: {tool}");
        if !path.is_empty() {
            println!("  path: {path}");
        }
        println!("  state_digest: {digest}");
        println!("  waiting: {age}");
        println!("  command: harnessctl approve {session} --digest {digest}");
    }
    ExitCode::SUCCESS
}

fn approve(args: &[String]) -> ExitCode {
    let Some(session) = args.first().filter(|arg| !arg.starts_with('-')) else {
        eprintln!("harnessctl: usage: harnessctl approve <session> [--deny] [--digest <state_digest>] [--for-session] [--yes]");
        return ExitCode::from(2);
    };
    let deny = args.iter().any(|arg| arg == "--deny" || arg == "--reject");
    let yes = args.iter().any(|arg| arg == "--yes" || arg == "-y");
    let for_session = args.iter().any(|arg| arg == "--for-session");
    if for_session && deny {
        eprintln!("harnessctl: --for-session requires an approval (not --deny)");
        return ExitCode::from(2);
    }
    let explicit_digest = args
        .iter()
        .position(|arg| arg == "--digest")
        .and_then(|index| args.get(index + 1))
        .map(String::as_str);
    let pending = match load_pending() {
        Ok(value) => value,
        Err(err) => return fail(&err),
    };
    let Some(item) = pending.get(session) else {
        eprintln!(
            "harnessctl: no pending approval for session '{session}' (run: harnessctl approvals)"
        );
        return ExitCode::from(1);
    };
    let tool = item["tool"].as_str().unwrap_or("?");
    let digest = explicit_digest
        .map(ToString::to_string)
        .or_else(|| item["state_digest"].as_str().map(ToString::to_string));
    let Some(digest) = digest else {
        eprintln!("harnessctl: pending approval has no state_digest");
        return ExitCode::from(1);
    };
    let path = item["arguments"]["path"].as_str().unwrap_or("");
    let agent = item["_agent"].as_str().unwrap_or("");
    let kind = item["kind"].as_str().unwrap_or("chat");
    let action = item["action"].as_str().unwrap_or("");
    println!("session: {session}");
    if !agent.is_empty() {
        println!("agent:   {agent}");
    }
    println!("kind:    {kind}");
    if !action.is_empty() {
        println!("action:  {action}");
    }
    println!("tool:    {tool}");
    if !path.is_empty() {
        println!("path:    {path}");
    }
    println!("digest:  {digest}");
    if !yes {
        print!("{}? [y/N] ", if deny { "deny" } else { "approve" });
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer).unwrap_or(0) == 0 {
            return ExitCode::FAILURE;
        }
        let confirmed = matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes");
        if !confirmed {
            println!("cancelled");
            return ExitCode::SUCCESS;
        }
    }
    let mut request = json!({
        "session": session,
        "allow": !deny,
        "state_digest": digest,
        "scope": if for_session { "session" } else { "once" },
    });
    if !agent.is_empty() {
        request["id"] = json!(agent);
    }
    // Approving resumes the model run; wait for the next pause or final
    // answer without a read timeout.
    match control_call_params_indefinite("agent.approve", request) {
        Ok(value) => {
            if let Some(answer) = value.get("answer").and_then(Value::as_str) {
                println!("{answer}");
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

/// `harnessctl grants [session]` — list active session grants.
/// `harnessctl grants revoke <session> [tool]` — revoke one tool or all.
fn grants_command(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) == Some("revoke") {
        let Some(session) = args.get(1) else {
            eprintln!("harnessctl: usage: harnessctl grants revoke <session> [tool]");
            return ExitCode::from(2);
        };
        let mut params = json!({ "session": session });
        if let Some(tool) = args.get(2) {
            params["tool"] = json!(tool);
        }
        return match control_call_params("agent.grants.revoke", params) {
            Ok(value) => {
                let removed = value["removed"].as_u64().unwrap_or(0);
                println!("revoked {removed} grant(s) for {session}");
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    let mut params = json!({});
    if let Some(session) = args.first() {
        params["session"] = json!(session);
    }
    match control_call_params("agent.grants", params) {
        Ok(value) => {
            let list = value["grants"].as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                println!("no active session grants");
                return ExitCode::SUCCESS;
            }
            for grant in list {
                let session = grant["session"].as_str().unwrap_or("?");
                let tool = grant["tool"].as_str().unwrap_or("?");
                let mins = grant["expires_in_ms"].as_u64().unwrap_or(0) / 60_000;
                println!("{session}  {tool}  ещё {mins} мин");
            }
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn run_task(args: &[String]) -> ExitCode {
    let mut json = false;
    let mut session: Option<String> = None;
    let mut parts = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => json = true,
            "--session-id" | "--session" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("harnessctl: {} requires a session id", args[index - 1]);
                    return ExitCode::from(2);
                };
                session = Some(value.clone());
            }
            "--help" | "-h" => {
                println!("usage: harnessctl run [--json] [--session-id ID] \"<task>\"");
                println!("       echo task | harnessctl run [--json] [--session-id ID]");
                return ExitCode::SUCCESS;
            }
            other if other.starts_with("--") => {
                eprintln!("harnessctl: unknown option '{other}' (try run --help)");
                return ExitCode::from(2);
            }
            other => parts.push(other.to_string()),
        }
        index += 1;
    }

    let mut text = parts.join(" ");
    if text.trim().is_empty() {
        let mut stdin = String::new();
        if std::io::Read::read_to_string(&mut std::io::stdin(), &mut stdin).is_err() {
            eprintln!("harnessctl: cannot read task from stdin");
            return ExitCode::FAILURE;
        }
        text = stdin;
    }
    if text.trim().is_empty() {
        eprintln!("harnessctl: usage: harnessctl run [--json] \"<task>\"");
        return ExitCode::from(2);
    }

    let socket = env::var("HARNESSOS_AGENT_SOCKET").unwrap_or_else(|_| DEFAULT_AGENT.to_string());
    let stream = match UnixStream::connect(&socket) {
        Ok(stream) => stream,
        Err(err) => {
            eprintln!("harnessctl: cannot connect to {socket}: {err}");
            return ExitCode::from(2);
        }
    };
    let _ = stream.set_read_timeout(Some(AGENT_TIMEOUT));
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(err) => return fail(&format!("socket clone failed: {err}")),
    };
    let session = match ensure_cli_session(session.as_deref()) {
        Ok(value) => value,
        Err(err) => return fail(&err),
    };
    let params = json!({
        "message": text,
        "session": session["session"],
        "model": session["profile"],
        "model_source": session["source"],
    });
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "chat_stream",
        "params": params,
    });
    if let Err(err) = writer.write_all(format!("{request}\n").as_bytes()) {
        return fail(&format!("write failed: {err}"));
    }
    let _ = writer.flush();

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => {
                eprintln!("harnessctl: stream ended without a final event");
                return ExitCode::FAILURE;
            }
            Ok(_) => {}
            Err(err) => return fail(&format!("stream read failed: {err}")),
        }
        let Ok(event) = serde_json::from_str::<Value>(line.trim()) else {
            return fail(&format!("invalid stream event: {}", line.trim()));
        };
        if json {
            println!("{event}");
        }
        match event["event"].as_str().unwrap_or("") {
            "start" => {}
            "step" => eprintln!("[step {}]", event["step"].as_u64().unwrap_or(0)),
            "tool" => eprintln!(
                "[tool {} {}]",
                event["name"].as_str().unwrap_or("?"),
                event["arguments"]
            ),
            "tool_result" => eprintln!(
                "[tool result ok={} {}]",
                event["ok"].as_bool().unwrap_or(false),
                event["observation"].as_str().unwrap_or("")
            ),
            "final" => {
                if !json {
                    println!("{}", event["answer"].as_str().unwrap_or(""));
                }
                return ExitCode::SUCCESS;
            }
            "approval_required" => {
                if !json {
                    eprintln!(
                        "approval required: {} (use harnessctl chat)",
                        event["question"].as_str().unwrap_or("")
                    );
                }
                return ExitCode::from(3);
            }
            "error" => {
                eprintln!(
                    "agent error: {}",
                    event["message"].as_str().unwrap_or("unknown")
                );
                return ExitCode::FAILURE;
            }
            _ => {}
        }
    }
}

fn chat() -> ExitCode {
    let model = match ensure_cli_session(None) {
        Ok(value) => value,
        Err(err) => return fail(&err),
    };
    let mut session: Option<String> = model["session"].as_str().map(ToString::to_string);
    println!("HarnessOS chat (agentd). Commands: exit / quit");
    loop {
        print!("you> ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        if matches!(text, "exit" | "quit") {
            break;
        }
        let request = json!({
            "message": text,
            "session": session,
            "model": model["profile"],
            "model_source": model["source"],
        });
        match agent_call("chat", request) {
            Ok(reply) => {
                let code = process(reply, &mut session, true);
                if code != ExitCode::SUCCESS {
                    return code;
                }
            }
            Err(err) => return fail(&err),
        }
    }
    ExitCode::SUCCESS
}

fn process(mut reply: Value, session: &mut Option<String>, interactive: bool) -> ExitCode {
    loop {
        let status = reply["status"].as_str().unwrap_or("error");
        match status {
            "final" => {
                if let Some(id) = reply["session"].as_str() {
                    *session = Some(id.to_string());
                    if !interactive {
                        eprintln!("session: {id}");
                    }
                }
                println!("{}", reply["answer"].as_str().unwrap_or(""));
                return ExitCode::SUCCESS;
            }
            "approval_required" => {
                let tool = reply["tool"].as_str().unwrap_or("?");
                let arguments = &reply["arguments"];
                let question = reply["question"].as_str().unwrap_or("approval required");
                if !interactive {
                    eprintln!("approval required: tool={tool} arguments={arguments}");
                    eprintln!("run 'harnessctl chat' to approve interactively");
                    return ExitCode::from(3);
                }
                println!("agent> approval required: {question}");
                println!("       tool={tool} arguments={arguments}");
                print!("approve? [y/N/s — для сессии] ");
                let _ = std::io::stdout().flush();
                let mut answer = String::new();
                if std::io::stdin().read_line(&mut answer).unwrap_or(0) == 0 {
                    return ExitCode::FAILURE;
                }
                let answer = answer.trim().to_ascii_lowercase();
                let for_session = matches!(answer.as_str(), "s" | "session");
                let allow = for_session || matches!(answer.as_str(), "y" | "yes");
                let Some(session_id) = reply["session"].as_str() else {
                    eprintln!("harnessctl: approval reply has no session");
                    return ExitCode::FAILURE;
                };
                let state_digest = reply["state_digest"].as_str();
                let request = json!({
                    "session": session_id,
                    "allow": allow,
                    "state_digest": state_digest,
                    "scope": if for_session { "session" } else { "once" }
                });
                // Approving resumes the model run; wait for the next pause or
                // final answer without a read timeout.
                match control_call_params_indefinite("agent.approve", request) {
                    Ok(next) => {
                        *session = Some(session_id.to_string());
                        reply = next;
                        continue;
                    }
                    Err(err) => return fail(&err),
                }
            }
            _ => {
                let message = reply["message"].as_str().unwrap_or("unknown agent error");
                eprintln!("agent error: {message}");
                return ExitCode::FAILURE;
            }
        }
    }
}

/// `harnessctl manifest keygen|sign|verify` — offline Ed25519 manifest signer.
///
/// Signatures cover the ASCII manifest digest string (`sha256:…`) computed by
/// `agent-core`, so the signer and the admission verifier can never disagree
/// about what was signed. The private seed is never printed.
fn manifest_command(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("keygen") => manifest_keygen(&args[1..]),
        Some("sign") => manifest_sign(&args[1..]),
        Some("verify") => manifest_verify(&args[1..]),
        Some(other) => fail(&format!(
            "unknown manifest action '{other}' (keygen|sign|verify)"
        )),
        None => {
            eprintln!("harnessctl: usage: harnessctl manifest keygen|sign|verify ...");
            eprintln!("  manifest keygen [--seed <hex>] [--out <seed-file>]");
            eprintln!("  manifest sign <manifest.json> --seed <hex> [--out <path>]");
            eprintln!("  manifest verify <manifest.json> [--pubkey <hex>]");
            ExitCode::from(2)
        }
    }
}

fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

/// First positional (non-flag) argument, skipping the values of flags that
/// take one (`--seed`, `--pubkey`, `--out`).
fn positional_arg(args: &[String]) -> Option<&str> {
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if matches!(arg.as_str(), "--seed" | "--pubkey" | "--out") {
            skip_next = true;
            continue;
        }
        if !arg.starts_with("--") {
            return Some(arg.as_str());
        }
    }
    None
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn random_seed() -> Result<[u8; 32], String> {
    use std::io::Read as _;
    let mut seed = [0u8; 32];
    let mut file =
        fs::File::open("/dev/urandom").map_err(|err| format!("open /dev/urandom: {err}"))?;
    file.read_exact(&mut seed)
        .map_err(|err| format!("read /dev/urandom: {err}"))?;
    Ok(seed)
}

fn write_secret_file(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|err| err.to_string())?;
    file.write_all(format!("{text}\n").as_bytes())
        .map_err(|err| err.to_string())
}

fn manifest_keygen(args: &[String]) -> ExitCode {
    let out = flag_value(args, "--out").map(Path::new);
    let seed = match flag_value(args, "--seed") {
        Some(hex) => match harnessos_oci::seed_from_hex(hex) {
            Ok(seed) => seed,
            Err(err) => return fail(&format!("seed: {err}")),
        },
        None => match out {
            // A fresh seed is a secret: it only goes to a 0600 file, never stdout.
            Some(_) => match random_seed() {
                Ok(seed) => seed,
                Err(err) => return fail(&format!("random seed: {err}")),
            },
            None => {
                eprintln!("harnessctl: manifest keygen needs --seed <hex> or --out <seed-file>");
                eprintln!("harnessctl: a freshly generated seed is a secret and is not printed");
                return ExitCode::from(2);
            }
        },
    };
    if let Some(path) = out {
        if let Err(err) = write_secret_file(path, &hex_lower(&seed)) {
            return fail(&format!("write {}: {err}", path.display()));
        }
    }
    println!("{}", hex_lower(&harnessos_oci::public_key_from_seed(&seed)));
    ExitCode::SUCCESS
}

/// Structurally parse a manifest body without digest/signature admission.
/// A missing or malformed `metadata.digest` gets an all-zero placeholder so an
/// unsigned template can be parsed; the real digest is always recomputed.
fn parse_manifest_for_signing(
    value: &Value,
) -> Result<harnessos_agent_core::AgentManifest, String> {
    let mut probe = value.clone();
    let object = probe
        .as_object_mut()
        .ok_or_else(|| "manifest must be a JSON object".to_string())?;
    let metadata = object.entry("metadata").or_insert_with(|| json!({}));
    let metadata = metadata
        .as_object_mut()
        .ok_or_else(|| "manifest metadata must be an object".to_string())?;
    let digest_valid = metadata
        .get("digest")
        .and_then(Value::as_str)
        .map(|text| harnessos_agent_core::Digest::parse(text).is_ok())
        .unwrap_or(false);
    if !digest_valid {
        metadata.insert(
            "digest".to_string(),
            json!(harnessos_agent_core::Digest::zero().as_str()),
        );
    }
    harnessos_agent_core::AgentManifest::from_json_unverified(&probe)
        .map_err(|err| format!("manifest: {err}"))
}

/// Recompute the canonical digest, store it in `metadata.digest`, sign the
/// digest string and store the signature. Returns `(digest, signature-hex)`.
fn sign_manifest_value(value: &mut Value, seed_hex: &str) -> Result<(String, String), String> {
    let seed = harnessos_oci::seed_from_hex(seed_hex).map_err(|err| format!("seed: {err}"))?;
    let manifest = parse_manifest_for_signing(value)?;
    let digest = manifest
        .compute_digest()
        .map_err(|err| format!("digest: {err}"))?;
    let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(seed));
    let signature = key.sk.sign(digest.as_str().as_bytes(), None);
    let signature_hex = hex_lower(signature.as_ref());
    let object = value
        .as_object_mut()
        .ok_or_else(|| "manifest must be a JSON object".to_string())?;
    let metadata = object
        .get_mut("metadata")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "manifest metadata must be an object".to_string())?;
    metadata.insert("digest".to_string(), json!(digest.as_str()));
    object.insert("signature".to_string(), json!(signature_hex.clone()));
    Ok((digest.as_str().to_string(), signature_hex))
}

/// Check the declared digest against the canonical one, then verify the
/// signature with an explicit key or the trusted OS key.
fn verify_manifest_value(value: &Value, public_key_hex: Option<&str>) -> Result<String, String> {
    let manifest = harnessos_agent_core::AgentManifest::from_json_unverified(value)
        .map_err(|err| format!("manifest: {err}"))?;
    let computed = manifest
        .compute_digest()
        .map_err(|err| format!("digest: {err}"))?;
    if computed != manifest.metadata.digest {
        return Err(format!(
            "manifest digest mismatch: declared {}, computed {}",
            manifest.metadata.digest, computed
        ));
    }
    match public_key_hex {
        Some(key) => manifest.verify_signature_with_key(key),
        None => manifest.verify_signature(),
    }
    .map_err(|err| format!("signature: {err}"))?;
    Ok(computed.as_str().to_string())
}

fn manifest_sign(args: &[String]) -> ExitCode {
    let Some(path) = positional_arg(args) else {
        eprintln!("harnessctl: manifest sign <manifest.json> --seed <hex> [--out <path>]");
        return ExitCode::from(2);
    };
    let Some(seed) = flag_value(args, "--seed") else {
        eprintln!("harnessctl: manifest sign requires --seed <hex> (offline signing key)");
        return ExitCode::from(2);
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => return fail(&format!("read {path}: {err}")),
    };
    let mut value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(err) => return fail(&format!("parse {path}: {err}")),
    };
    let (digest, signature) = match sign_manifest_value(&mut value, seed) {
        Ok(signed) => signed,
        Err(err) => return fail(&err),
    };
    let rendered = match serde_json::to_string_pretty(&value) {
        Ok(rendered) => rendered,
        Err(err) => return fail(&format!("serialize manifest: {err}")),
    };
    let out = flag_value(args, "--out").unwrap_or(path);
    if let Err(err) = fs::write(out, format!("{rendered}\n")) {
        return fail(&format!("write {out}: {err}"));
    }
    println!("digest {digest}");
    println!("signature {signature}");
    ExitCode::SUCCESS
}

fn manifest_verify(args: &[String]) -> ExitCode {
    let Some(path) = positional_arg(args) else {
        eprintln!("harnessctl: manifest verify <manifest.json> [--pubkey <hex>]");
        return ExitCode::from(2);
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => return fail(&format!("read {path}: {err}")),
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(err) => return fail(&format!("parse {path}: {err}")),
    };
    match verify_manifest_value(&value, flag_value(args, "--pubkey")) {
        Ok(digest) => {
            println!("verified {digest}");
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn call_control(method: &str) -> ExitCode {
    let socket = env::var("HARNESSOS_SOCKET").unwrap_or_else(|_| DEFAULT_CONTROL.to_string());
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method });
    match rpc(&socket, &request, Duration::from_secs(10)) {
        Ok(response) => {
            println!("{response}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("harnessctl: {err}");
            eprintln!("harnessctl: is harnessd running?");
            ExitCode::from(2)
        }
    }
}

/// Aggregate durable per-agent usage events written by agentd. The gateway's
/// in-memory `/usage` only sees non-streaming requests and resets on restart,
/// so streamed agent traffic lives here across restarts.
fn aggregate_agent_usage(config: &Value) -> Option<Value> {
    let root = Path::new("/var/lib/harness/agents");
    let entries = fs::read_dir(root).ok()?;
    let mut totals: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let mut models: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path().join("usage.jsonl");
        let Ok(text) = fs::read_to_string(&path) else {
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
            for (map, key) in [(&mut totals, profile), (&mut models, model.to_string())] {
                let entry = map.entry(key).or_insert((0, 0, 0));
                entry.0 += 1;
                entry.1 += input;
                entry.2 += output;
            }
        }
    }
    if totals.is_empty() {
        return None;
    }
    let mut result = serde_json::Map::new();
    for (profile, (requests, input, output)) in totals {
        let input_cost = config["profiles"][&profile]["input_cost_per_mtok"]
            .as_f64()
            .unwrap_or(0.0);
        let output_cost = config["profiles"][&profile]["output_cost_per_mtok"]
            .as_f64()
            .unwrap_or(0.0);
        let cost =
            (input as f64 / 1_000_000.0) * input_cost + (output as f64 / 1_000_000.0) * output_cost;
        result.insert(
            profile,
            json!({
                "requests": requests,
                "input_tokens": input,
                "output_tokens": output,
                "cost_usd": (cost * 1_000_000.0).round() / 1_000_000.0,
            }),
        );
    }
    let models: Vec<Value> = models
        .into_iter()
        .map(|(model, (requests, input, output))| {
            json!({
                "model": model,
                "requests": requests,
                "input_tokens": input,
                "output_tokens": output,
            })
        })
        .collect();
    result.insert("models".to_string(), json!(models));
    Some(Value::Object(result))
}

fn control_call(method: &str) -> Result<Value, String> {
    let socket = env::var("HARNESSOS_SOCKET").unwrap_or_else(|_| DEFAULT_CONTROL.to_string());
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method });
    let response = rpc(&socket, &request, Duration::from_secs(10))?;
    if let Some(error) = response.get("error") {
        return Err(format!("harnessd error: {error}"));
    }
    Ok(response["result"].clone())
}

fn control_call_params(method: &str, params: Value) -> Result<Value, String> {
    control_call_params_timeout(method, params, Duration::from_secs(10))
}

fn control_call_params_timeout(
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let socket = env::var("HARNESSOS_SOCKET").unwrap_or_else(|_| DEFAULT_CONTROL.to_string());
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params
    });
    let response = rpc(&socket, &request, timeout)?;
    if let Some(error) = response.get("error") {
        return Err(format!("harnessd error: {error}"));
    }
    Ok(response["result"].clone())
}

fn control_call_params_indefinite(method: &str, params: Value) -> Result<Value, String> {
    let socket = env::var("HARNESSOS_SOCKET").unwrap_or_else(|_| DEFAULT_CONTROL.to_string());
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params
    });
    let response = rpc_indefinite(&socket, &request)?;
    if let Some(error) = response.get("error") {
        return Err(format!("harnessd error: {error}"));
    }
    Ok(response["result"].clone())
}

fn session_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("harnessctl: session create [--agent ID] [--session ID]");
        eprintln!("harnessctl: session get <agent> <session>");
        eprintln!("harnessctl: session model <agent> <session> <profile>");
        eprintln!("harnessctl: session usage <agent> <session>");
        return ExitCode::from(2);
    };
    match command {
        "create" => {
            let mut agent = default_agent_id();
            let mut session: Option<&str> = None;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--agent" => {
                        index += 1;
                        match args.get(index) {
                            Some(value) => agent = value.clone(),
                            None => {
                                eprintln!("harnessctl: session create --agent requires an id");
                                return ExitCode::from(2);
                            }
                        }
                    }
                    "--session" => {
                        index += 1;
                        match args.get(index) {
                            Some(value) => session = Some(value.as_str()),
                            None => {
                                eprintln!("harnessctl: session create --session requires an id");
                                return ExitCode::from(2);
                            }
                        }
                    }
                    other => {
                        eprintln!("harnessctl: unknown session create argument '{other}'");
                        return ExitCode::from(2);
                    }
                }
                index += 1;
            }
            let mut params = json!({"agent": agent});
            if let Some(session) = session {
                params["session"] = json!(session);
            }
            match control_call_params("session.create", params) {
                Ok(value) => {
                    println!(
                        "session: {}  agent: {}  model: {} ({})",
                        value["session"].as_str().unwrap_or("?"),
                        value["agent"].as_str().unwrap_or("?"),
                        value["profile"].as_str().unwrap_or("?"),
                        value["source"].as_str().unwrap_or("?"),
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&err),
            }
        }
        "usage" => {
            let (Some(agent), Some(session)) = (args.get(1), args.get(2)) else {
                eprintln!("harnessctl: session usage <agent> <session>");
                return ExitCode::from(2);
            };
            let path = Path::new("/var/lib/harness/agents")
                .join(agent)
                .join("usage.jsonl");
            let Ok(text) = fs::read_to_string(&path) else {
                eprintln!(
                    "harnessctl: no usage yet for agent {agent} ({})",
                    path.display()
                );
                return ExitCode::from(1);
            };
            let mut requests = 0u64;
            let mut input = 0u64;
            let mut output = 0u64;
            for line in text.lines() {
                let Ok(value) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if value["session"].as_str() != Some(session) {
                    continue;
                }
                requests += 1;
                input += value["input_tokens"].as_u64().unwrap_or(0);
                output += value["output_tokens"].as_u64().unwrap_or(0);
            }
            println!(
                "{}",
                json!({
                    "agent": agent,
                    "session": session,
                    "requests": requests,
                    "input_tokens": input,
                    "output_tokens": output,
                    "total_tokens": input + output,
                })
            );
            ExitCode::SUCCESS
        }
        "get" => {
            let (Some(agent), Some(session)) = (args.get(1), args.get(2)) else {
                eprintln!("harnessctl: session get <agent> <session>");
                return ExitCode::from(2);
            };
            match control_call_params(
                "session.model.get",
                json!({"agent": agent, "session": session}),
            ) {
                Ok(value) => {
                    println!(
                        "session: {}  agent: {}  model: {} ({})",
                        value["session"].as_str().unwrap_or("?"),
                        value["agent"].as_str().unwrap_or("?"),
                        value["profile"].as_str().unwrap_or("?"),
                        value["source"].as_str().unwrap_or("?"),
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&err),
            }
        }
        "model" => {
            let (Some(agent), Some(session), Some(profile)) =
                (args.get(1), args.get(2), args.get(3))
            else {
                eprintln!("harnessctl: session model <agent> <session> <profile>");
                return ExitCode::from(2);
            };
            match control_call_params(
                "session.model.set",
                json!({"agent": agent, "session": session, "profile": profile}),
            ) {
                Ok(value) => {
                    println!(
                        "session {}: model -> {} ({})",
                        session,
                        value["profile"].as_str().unwrap_or(profile),
                        value["source"].as_str().unwrap_or("user"),
                    );
                    println!("harnessctl: applies to the next message; the agent is not restarted");
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&err),
            }
        }
        other => {
            eprintln!("harnessctl: unknown session command '{other}'");
            ExitCode::from(2)
        }
    }
}

fn default_agent_id() -> String {
    control_call_params("agent.default", json!({}))
        .ok()
        .and_then(|value| value["id"].as_str().map(ToString::to_string))
        .unwrap_or_else(|| "a-assistant".to_string())
}

/// Ensure the root-owned session model record exists and return its selected
/// profile. Direct CLI chat remains subject to the same gateway authorization
/// as the UI.
fn ensure_cli_session(session: Option<&str>) -> Result<Value, String> {
    let agent = default_agent_id();
    let mut params = json!({"agent": agent});
    if let Some(session) = session {
        params["session"] = json!(session);
    }
    control_call_params("session.create", params)
}

fn app_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("harnessctl: usage: harnessctl app list|search|show|check-updates|verify|pack|install|update|rollback|remove|promote ...");
        return ExitCode::from(2);
    };
    let params = match command {
        "list" | "check-updates" => json!({}),
        "search" => {
            let Some(query) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl app search <query>");
                return ExitCode::from(2);
            };
            json!({"query": query})
        }
        "show" => {
            let Some(query) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl app show <name|id>");
                return ExitCode::from(2);
            };
            if query.starts_with("a-") {
                json!({"id": query})
            } else {
                json!({"name": query})
            }
        }
        "verify" => {
            let mut params = serde_json::Map::new();
            if let Some(file) = flag_value(args, "--draft") {
                match std::fs::read_to_string(file) {
                    Ok(text) => match serde_json::from_str::<Value>(&text) {
                        Ok(value) => {
                            params.insert("draft".into(), value);
                        }
                        Err(err) => return fail(&format!("parse {file}: {err}")),
                    },
                    Err(err) => return fail(&format!("read {file}: {err}")),
                }
            } else if let Some(target) = args.get(1).map(String::as_str) {
                if target.starts_with('/') {
                    params.insert("path".into(), json!(target));
                } else if target.starts_with("a-") {
                    params.insert("id".into(), json!(target));
                } else {
                    params.insert("name".into(), json!(target));
                }
            } else {
                eprintln!("harnessctl: usage: harnessctl app verify <id|path> | --draft FILE");
                return ExitCode::from(2);
            }
            Value::Object(params)
        }
        "pack" => {
            let Some(id) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl app pack <id> [--format local|portable] [--out DIR] [--rootfs DIR]");
                return ExitCode::from(2);
            };
            let mut params =
                json!({"id": id, "format": flag_value(args, "--format").unwrap_or("local")});
            if let Some(out) = flag_value(args, "--out") {
                params["out"] = json!(out);
            }
            if let Some(rootfs) = flag_value(args, "--rootfs") {
                params["rootfs"] = json!(rootfs);
            }
            params
        }
        "install" | "update" => {
            let Some(target) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl app {command} <name|path>");
                return ExitCode::from(2);
            };
            if target.starts_with('/') {
                json!({"path": target})
            } else {
                json!({"name": target})
            }
        }
        "rollback" | "remove" | "promote" => {
            let Some(id) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl app {command} <id>");
                return ExitCode::from(2);
            };
            json!({"id": id})
        }
        other => {
            eprintln!("harnessctl: unknown app action '{other}'");
            return ExitCode::from(2);
        }
    };
    match control_call_params_timeout(&format!("app.{command}"), params, Duration::from_secs(600)) {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn pkg_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("harnessctl: usage: harnessctl pkg list|search|show|verify|sign|pubkey|install|update|remove|rollback ...");
        return ExitCode::from(2);
    };
    let result = match command {
        "list" => control_call_params("app.list", json!({})),
        "search" => {
            let Some(query) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg search <query>");
                return ExitCode::from(2);
            };
            control_call_params("app.search", json!({"query": query}))
        }
        "show" => {
            let Some(query) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg show <name|id>");
                return ExitCode::from(2);
            };
            if query.starts_with("a-") {
                control_call_params("app.show", json!({"id": query}))
            } else {
                control_call_params("app.show", json!({"name": query}))
            }
        }
        "verify" => {
            let Some(kind) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg verify <agent|tool|runtime> <path>");
                return ExitCode::from(2);
            };
            let Some(path) = args.get(2).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg verify <agent|tool|runtime> <path>");
                return ExitCode::from(2);
            };
            return verify_package_local(kind, std::path::Path::new(path));
        }
        "sign" => {
            let Some(kind) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg sign <agent|tool|runtime> <path> --key-id ID --seed HEX");
                return ExitCode::from(2);
            };
            let Some(path) = args.get(2).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg sign <agent|tool|runtime> <path> --key-id ID --seed HEX");
                return ExitCode::from(2);
            };
            let (Some(key_id), Some(seed)) =
                (flag_value(args, "--key-id"), flag_value(args, "--seed"))
            else {
                eprintln!("harnessctl: pkg sign requires --key-id and --seed");
                return ExitCode::from(2);
            };
            let kind = match harnessos_packages::PackageKind::parse(kind) {
                Ok(kind) => kind,
                Err(err) => return fail(&err),
            };
            let seed = match harnessos_packages::seed_from_hex(seed) {
                Ok(seed) => seed,
                Err(err) => return fail(&format!("seed: {err}")),
            };
            match harnessos_packages::sign_package(kind, std::path::Path::new(path), key_id, &seed)
            {
                Ok(signature) => Ok(signature.to_json()),
                Err(err) => Err(err.to_string()),
            }
        }
        "pubkey" => {
            let Some(seed) = flag_value(args, "--seed") else {
                eprintln!("harnessctl: usage: harnessctl pkg pubkey --seed <32-byte-hex>");
                return ExitCode::from(2);
            };
            match harnessos_packages::seed_from_hex(seed) {
                Ok(seed) => {
                    println!(
                        "{}",
                        harnessos_packages::hex_lower(&harnessos_packages::public_key_from_seed(
                            &seed
                        ))
                    );
                    return ExitCode::SUCCESS;
                }
                Err(err) => Err(format!("seed: {err}")),
            }
        }
        "install" | "update" => {
            let Some(target) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg {command} <path|name>");
                return ExitCode::from(2);
            };
            if target.ends_with(".tool") {
                control_call_params("pkg.tool", json!({"action": command, "path": target}))
            } else if is_runtime_package(target) {
                control_call_params("runtime.install", json!({"path": target}))
            } else if target.starts_with('/') {
                control_call_params(&format!("app.{command}"), json!({"path": target}))
            } else {
                control_call_params(&format!("app.{command}"), json!({"name": target}))
            }
        }
        "remove" | "rollback" => {
            let Some(name) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl pkg {command} <name> [--kind agent|tool|runtime]");
                return ExitCode::from(2);
            };
            let kind = flag_value(args, "--kind").unwrap_or("agent");
            match kind {
                "tool" => control_call_params("pkg.tool", json!({"action": command, "name": name})),
                "runtime" if command == "remove" => {
                    control_call_params("runtime.remove", json!({"name": name}))
                }
                "runtime" => control_call_params("runtime.rollback", json!({"name": name})),
                "agent" => control_call_params(&format!("app.{command}"), json!({"id": name})),
                other => Err(format!("unknown package kind '{other}'")),
            }
        }
        other => {
            eprintln!("harnessctl: unknown pkg action '{other}'");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn verify_package_local(kind: &str, path: &std::path::Path) -> ExitCode {
    let kind = match harnessos_packages::PackageKind::parse(kind) {
        Ok(kind) => kind,
        Err(err) => return fail(&err),
    };
    let trust = harnessos_packages::TrustStore::default_store();
    match harnessos_packages::verify_package(kind, path, &trust) {
        Ok(verified) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&verified.to_json())
                    .unwrap_or_else(|_| verified.to_json().to_string())
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&format!("package verify [{}]: {err}", err.code())),
    }
}

fn is_runtime_package(path: &str) -> bool {
    [".runtime", ".tar.gz", ".tgz", ".tar.zst"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

fn trust_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("harnessctl: usage: harnessctl trust list|status|add|revoke|unrevoke|rotate ...");
        return ExitCode::from(2);
    };
    let result = match command {
        "list" | "status" => control_call_params("trust.status", json!({})),
        "revoke" | "unrevoke" => {
            let Some(key_id) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl trust {command} <key_id>");
                return ExitCode::from(2);
            };
            control_call_params(&format!("trust.{command}"), json!({"key_id": key_id}))
        }
        "add" => {
            let Some(key_id) = args.get(1).map(String::as_str) else {
                eprintln!(
                    "harnessctl: usage: harnessctl trust add <key_id> --pubkey HEX|--file PATH"
                );
                return ExitCode::from(2);
            };
            let public_key = match public_key_argument(args) {
                Ok(value) => value,
                Err(err) => return fail(&err),
            };
            control_call_params(
                "trust.add",
                json!({"key_id": key_id, "public_key": public_key}),
            )
        }
        "rotate" => {
            let (Some(old_key), Some(new_key)) = (
                args.get(1).map(String::as_str),
                args.get(2).map(String::as_str),
            ) else {
                eprintln!("harnessctl: usage: harnessctl trust rotate <old> <new> --pubkey HEX|--file PATH [--revoke-old]");
                return ExitCode::from(2);
            };
            let public_key = match public_key_argument(args) {
                Ok(value) => value,
                Err(err) => return fail(&err),
            };
            control_call_params(
                "trust.rotate",
                json!({
                    "old_key_id": old_key,
                    "new_key_id": new_key,
                    "public_key": public_key,
                    "revoke_old": args.iter().any(|arg| arg == "--revoke-old"),
                }),
            )
        }
        "verify" => {
            let (Some(kind), Some(path)) = (
                args.get(1).map(String::as_str),
                args.get(2).map(String::as_str),
            ) else {
                eprintln!("harnessctl: usage: harnessctl trust verify <kind> <path>");
                return ExitCode::from(2);
            };
            return verify_package_local(kind, std::path::Path::new(path));
        }
        other => {
            eprintln!("harnessctl: unknown trust action '{other}'");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn public_key_argument(args: &[String]) -> Result<String, String> {
    if let Some(value) = flag_value(args, "--pubkey") {
        return Ok(value.to_string());
    }
    if let Some(file) = flag_value(args, "--file") {
        return std::fs::read_to_string(file)
            .map(|text| text.trim().to_string())
            .map_err(|err| format!("read {file}: {err}"));
    }
    Err("requires --pubkey HEX or --file PATH".to_string())
}

fn web_command(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("search") => {
            let query = args[1..].join(" ");
            if query.trim().is_empty() {
                eprintln!("harnessctl: usage: harnessctl web search <query>");
                return ExitCode::from(2);
            }
            let socket = env::var("HARNESSOS_WEBGW_SOCKET")
                .unwrap_or_else(|_| "/run/harness/webgw.sock".to_string());
            let stream = match UnixStream::connect(&socket) {
                Ok(stream) => stream,
                Err(err) => return fail(&format!("webgw unavailable at {socket}: {err}")),
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(90)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(90)));
            let request = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "search",
                "params": {"queries": [query], "max_results": 5}
            });
            let mut writer = match stream.try_clone() {
                Ok(stream) => stream,
                Err(err) => return fail(&format!("webgw clone failed: {err}")),
            };
            if let Err(err) = writer.write_all(format!("{request}\n").as_bytes()) {
                return fail(&format!("webgw write failed: {err}"));
            }
            writer.flush().ok();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            if let Err(err) = reader.read_line(&mut line) {
                return fail(&format!("webgw read failed: {err}"));
            }
            let response: Value = match serde_json::from_str(line.trim()) {
                Ok(value) => value,
                Err(err) => return fail(&format!("invalid webgw response: {err}")),
            };
            if let Some(error) = response.get("error") {
                return fail(&format!("webgw error: {error}"));
            }
            let text = response["result"]["text"].as_str().unwrap_or("");
            if text.is_empty() {
                println!("{}", response["result"]);
            } else {
                println!("{text}");
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("harnessctl: usage: harnessctl web search <query>");
            ExitCode::from(2)
        }
    }
}

fn memory_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("harnessctl: usage: harnessctl memory list|show|stats ...");
        return ExitCode::from(2);
    };
    let rest = &args[1..];
    let mut params = serde_json::Map::new();
    let mut positional: Vec<&String> = Vec::new();
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--agent" => {
                if let Some(value) = rest.get(index + 1) {
                    params.insert("agent".to_string(), json!(value));
                    index += 1;
                }
            }
            "--scope" => {
                if let Some(value) = rest.get(index + 1) {
                    params.insert("scope".to_string(), json!(value));
                    index += 1;
                }
            }
            "--q" | "--query" => {
                if let Some(value) = rest.get(index + 1) {
                    params.insert("q".to_string(), json!(value));
                    index += 1;
                }
            }
            "--limit" => {
                if let Some(value) = rest.get(index + 1) {
                    params.insert(
                        "limit".to_string(),
                        json!(value.parse::<u64>().unwrap_or(50)),
                    );
                    index += 1;
                }
            }
            _ => positional.push(&rest[index]),
        }
        index += 1;
    }
    let method = match command {
        "list" => {
            if let Some(agent) = positional.first() {
                params.insert("agent".to_string(), json!(agent));
            }
            "memory.list"
        }
        "stats" => {
            if let Some(agent) = positional.first() {
                params.insert("agent".to_string(), json!(agent));
            }
            "memory.stats"
        }
        "evict" => {
            let mut agent = None;
            let mut scope = "session";
            let mut keep = 50u64;
            if let Some(value) = positional.first() {
                agent = Some(*value);
            }
            if let Some(value) = positional.get(1) {
                scope = value.as_str();
            }
            if let Some(value) = positional.get(2) {
                keep = value.parse().unwrap_or(50);
            }
            if let Some(agent) = agent {
                params.insert("agent".to_string(), json!(agent));
            }
            params.insert("scope".to_string(), json!(scope));
            params.insert("keep".to_string(), json!(keep));
            "memory.evict"
        }
        "show" => {
            let (agent, id) = match positional.as_slice() {
                [id] => (None, Some(*id)),
                [agent, id, ..] => (Some(*agent), Some(*id)),
                [] => (None, None),
            };
            let Some(id) = id else {
                eprintln!("harnessctl: usage: harnessctl memory show [agent] <cell-id>");
                return ExitCode::from(2);
            };
            if let Some(agent) = agent {
                params.insert("agent".to_string(), json!(agent));
            }
            params.insert("id".to_string(), json!(id));
            "memory.show"
        }
        other => {
            eprintln!("harnessctl: unknown memory command '{other}' (list|show|stats)");
            return ExitCode::from(2);
        }
    };
    match control_call_params(method, Value::Object(params)) {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn agent_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!(
            "harnessctl: usage: harnessctl agent list|catalog|package|install|update|rollback|use|spawn|inspect|pin|freeze|resume|stop|restart|ipc"
        );
        return ExitCode::from(2);
    };
    if command == "ipc" {
        let (Some(agent), Some(method)) = (
            args.get(1).map(String::as_str),
            args.get(2).map(String::as_str),
        ) else {
            eprintln!("harnessctl: usage: harnessctl agent ipc <agent-id> <method> [json-params]");
            return ExitCode::from(2);
        };
        let token_path = format!("/var/lib/harness/agents/{agent}/agent.token");
        let token = match fs::read_to_string(&token_path) {
            Ok(token) => token.trim().to_string(),
            Err(err) => return fail(&format!("read {token_path}: {err}")),
        };
        let mut params: serde_json::Value = match args.get(3) {
            Some(raw) => match serde_json::from_str(raw) {
                Ok(value) => value,
                Err(err) => return fail(&format!("params json: {err}")),
            },
            None => serde_json::json!({}),
        };
        let Some(object) = params.as_object_mut() else {
            return fail("IPC params must be a JSON object");
        };
        object.insert("agent_token".to_string(), serde_json::json!(token));
        let socket = std::env::var("HARNESSOS_IPC_SOCKET")
            .unwrap_or_else(|_| "/run/harness/ipc.sock".to_string());
        let mut stream = match UnixStream::connect(&socket) {
            Ok(stream) => stream,
            Err(err) => return fail(&format!("IPC socket {socket}: {err}")),
        };
        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });
        if let Err(err) = stream
            .write_all(request.to_string().as_bytes())
            .and_then(|_| stream.write_all(b"\n"))
            .and_then(|_| stream.flush())
        {
            return fail(&format!("IPC write: {err}"));
        }
        let mut line = String::new();
        if let Err(err) = BufReader::new(stream).read_line(&mut line) {
            return fail(&format!("IPC read: {err}"));
        }
        if line.trim().is_empty() {
            return fail("IPC returned an empty response");
        }
        let value: serde_json::Value = match serde_json::from_str(line.trim()) {
            Ok(value) => value,
            Err(err) => return fail(&format!("IPC response json: {err}")),
        };
        if let Some(error) = value.get("error") {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            );
            return fail(&format!("IPC error: {error}"));
        }
        println!(
            "{}",
            serde_json::to_string_pretty(value.get("result").unwrap_or(&value))
                .unwrap_or_else(|_| value.to_string())
        );
        return ExitCode::SUCCESS;
    }
    if command == "builtin-manifests" {
        let Some(dir) = args.get(1) else {
            eprintln!("harnessctl: agent builtin-manifests <dir> --seed <32-byte-hex>");
            return ExitCode::from(2);
        };
        let Some(seed) = flag_value(args, "--seed") else {
            eprintln!("harnessctl: agent builtin-manifests requires --seed");
            return ExitCode::from(2);
        };
        let seed = match harnessos_oci::seed_from_hex(seed) {
            Ok(seed) => seed,
            Err(err) => return fail(&format!("seed: {err}")),
        };
        let mut worker = match harnessos_agent_core::worker_coder_manifest_unsigned() {
            Ok(manifest) => manifest,
            Err(err) => return fail(&format!("worker-coder: {err}")),
        };
        if let Err(err) = worker.sign_with_seed(&seed) {
            return fail(&format!("sign worker-coder: {err}"));
        }
        let mut assistant = match harnessos_agent_core::assistant_manifest_unsigned(&worker) {
            Ok(manifest) => manifest,
            Err(err) => return fail(&format!("assistant: {err}")),
        };
        if let Err(err) = assistant.sign_with_seed(&seed) {
            return fail(&format!("sign assistant: {err}"));
        }
        let mut manager = match harnessos_agent_core::app_manager_manifest_unsigned(&worker) {
            Ok(manifest) => manifest,
            Err(err) => return fail(&format!("app-manager: {err}")),
        };
        if let Err(err) = manager.sign_with_seed(&seed) {
            return fail(&format!("sign app-manager: {err}"));
        }
        if let Err(err) = fs::create_dir_all(dir) {
            return fail(&format!("create {dir}: {err}"));
        }
        for (name, manifest) in [
            ("worker-coder", worker),
            ("assistant", assistant),
            ("app-manager", manager),
        ] {
            let value = match serde_json::to_string_pretty(&manifest.to_json()) {
                Ok(value) => value,
                Err(err) => return fail(&format!("serialize {name}: {err}")),
            };
            let path = std::path::Path::new(dir).join(format!("{name}.json"));
            if let Err(err) = fs::write(&path, format!("{value}\n")) {
                return fail(&format!("write {}: {err}", path.display()));
            }
        }
        println!("built-in manifests written to {dir}");
        return ExitCode::SUCCESS;
    }
    if command == "manifest" {
        let name = args.get(1).map(String::as_str).unwrap_or("worker-coder");
        if name != "worker-coder" {
            return fail("only the built-in worker-coder manifest is exportable");
        }
        return match harnessos_agent_core::worker_coder_manifest() {
            Ok(manifest) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&manifest.to_json())
                        .unwrap_or_else(|_| manifest.to_json().to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&format!("manifest: {err}")),
        };
    }
    if command == "template" {
        let template = include_str!("../../../image/templates/agent.v2.json");
        if let Some(out) = flag_value(args, "--out") {
            if let Err(err) = fs::write(out, template) {
                return fail(&format!("write {out}: {err}"));
            }
            println!("template written to {out}");
        } else {
            println!("{template}");
        }
        return ExitCode::SUCCESS;
    }
    if command == "new" {
        let Some(name) = args.get(1).map(String::as_str) else {
            eprintln!("harnessctl: agent new <name> --goal TEXT [--tools a,b] [--paths /work] [--exposure none|user|ipc] [--lifecycle ephemeral|persistent] [--ui ui.json] [--out FILE]");
            return ExitCode::from(2);
        };
        let Some(goal) = flag_value(args, "--goal") else {
            eprintln!("harnessctl: agent new <name> requires --goal TEXT");
            return ExitCode::from(2);
        };
        let tools: Vec<Value> = flag_value(args, "--tools")
            .unwrap_or("fs.read,fs.write,glob,grep")
            .split(',')
            .map(str::trim)
            .filter(|tool| !tool.is_empty())
            .map(|tool| json!({"type": "tool", "name": tool}))
            .collect();
        let paths: Vec<Value> = flag_value(args, "--paths")
            .unwrap_or("/work")
            .split(',')
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(|path| {
                json!({
                    "type": "path",
                    "path": path,
                    "rights": {"read": true, "write": true, "execute": false}
                })
            })
            .collect();
        let tool_names: Vec<Value> = tools
            .iter()
            .filter_map(|cap| cap.get("name").cloned())
            .collect();
        let path_entries: Vec<Value> = paths
            .iter()
            .filter_map(|cap| {
                let path = cap.get("path")?.as_str()?;
                let rights = cap.get("rights")?;
                Some(json!({
                    "path": path,
                    "read": rights.get("read").and_then(Value::as_bool).unwrap_or(false),
                    "write": rights.get("write").and_then(Value::as_bool).unwrap_or(false),
                    "execute": rights.get("execute").and_then(Value::as_bool).unwrap_or(false),
                }))
            })
            .collect();
        let mut capabilities = paths;
        capabilities.extend(tools);
        let profile = flag_value(args, "--model").unwrap_or("local");
        capabilities.push(json!({"type": "model", "profile": profile, "max_tokens": 8192}));
        let mut spec = json!({
            "kind": "app",
            "exposure": flag_value(args, "--exposure").unwrap_or("none"),
            "lifecycle": flag_value(args, "--lifecycle").unwrap_or("ephemeral"),
            "orchestration": {"max_children": 0, "max_depth": 0},
            "trust": "T3",
            "image": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
            "entrypoint": "/usr/lib/harness/agentd",
            "goal": goal,
            "model": {"mode": "auto", "profile": profile, "max_tokens": 8192},
            "capabilities": capabilities,
            "tools": tool_names,
            "paths": path_entries,
            "network": [],
            "runtimes": [],
            "services": [],
            "schedule": [],
            "dependencies": [],
            "resources": {
                "cpu_ms": 120000,
                "mem_mb": 512,
                "pids": 64,
                "tokens_in": 200000,
                "tokens_out": 20000,
                "wall_ms": 600000,
                "tool_calls": 50
            },
            "triggers": ["ipc", "demand"],
            "supervision": {"restart": {"kind": "never"}},
            "security": {"egress": "none", "secret_scope": "none"}
        });
        if let Some(ui_path) = flag_value(args, "--ui") {
            let text = match fs::read_to_string(ui_path) {
                Ok(text) => text,
                Err(err) => return fail(&format!("read {ui_path}: {err}")),
            };
            let ui: Value = match serde_json::from_str(&text) {
                Ok(value) => value,
                Err(err) => return fail(&format!("parse {ui_path}: {err}")),
            };
            spec["ui"] = ui;
        }
        let manifest = json!({
            "apiVersion": harnessos_agent_core::MANIFEST_API_VERSION,
            "kind": "Agent",
            "metadata": {
                "name": name,
                "version": flag_value(args, "--version").unwrap_or("1.0.0"),
                "vendor": flag_value(args, "--vendor").unwrap_or("local"),
                "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            },
            "spec": spec
        });
        let rendered = match serde_json::to_string_pretty(&manifest) {
            Ok(rendered) => format!("{rendered}\n"),
            Err(err) => return fail(&format!("serialize manifest: {err}")),
        };
        let out = flag_value(args, "--out")
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("/work/{name}.json"));
        if let Err(err) = fs::write(&out, rendered) {
            return fail(&format!("write {out}: {err}"));
        }
        println!("manifest written to {out}");
        println!("next: harnessctl agent validate {out}");
        println!("      harnessctl agent create {out}   (root: signs with the OS-local T3 key)");
        return ExitCode::SUCCESS;
    }
    if command == "validate" {
        let Some(path) = args.get(1) else {
            eprintln!("harnessctl: agent validate <manifest.json>");
            return ExitCode::from(2);
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) => return fail(&format!("read {path}: {err}")),
        };
        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(err) => return fail(&format!("parse {path}: {err}")),
        };
        let manifest = match harnessos_agent_core::AgentManifest::from_json_unverified(&value) {
            Ok(manifest) => manifest,
            Err(err) => return fail(&format!("manifest: {err}")),
        };
        let computed = match manifest.compute_digest() {
            Ok(digest) => digest,
            Err(err) => return fail(&format!("digest: {err}")),
        };
        println!("name      {}", manifest.metadata.name);
        println!("version   {}", manifest.metadata.version);
        println!("vendor    {}", manifest.metadata.vendor);
        println!("digest    {computed}");
        println!("exposure  {}", manifest.spec.exposure.as_str());
        println!("lifecycle {}", manifest.spec.lifecycle.as_str());
        println!("goal      {}", manifest.spec.goal);
        println!(
            "caps      {} entries",
            manifest.spec.capabilities.as_slice().len()
        );
        if manifest.metadata.digest == computed {
            println!("digest ok");
        } else {
            println!("declared digest differs; agent create recomputes and signs it");
        }
        match harnessos_agent_core::AgentManifest::from_json(&value) {
            Ok(_) => println!("signature ok (admissible)"),
            Err(err) => println!("not admissible yet: {err}"),
        }
        return ExitCode::SUCCESS;
    }
    if command == "create" {
        let Some(path) = args.get(1) else {
            eprintln!("harnessctl: agent create <manifest.json> [--activate]");
            return ExitCode::from(2);
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) => return fail(&format!("read {path}: {err}")),
        };
        let manifest: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(err) => return fail(&format!("parse {path}: {err}")),
        };
        let activate = args.iter().any(|arg| arg == "--activate");
        return match control_call_params(
            "agent.create",
            json!({"manifest": manifest, "activate": activate}),
        ) {
            Ok(value) => {
                println!(
                    "agent created: {} (digest {})",
                    value["id"].as_str().unwrap_or("-"),
                    value["digest"].as_str().unwrap_or("-")
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "promote" {
        let (Some(id), Some(exposure)) = (
            args.get(1).map(String::as_str),
            flag_value(args, "--exposure"),
        ) else {
            eprintln!("harnessctl: agent promote <id> --exposure user|ipc|none");
            return ExitCode::from(2);
        };
        return match control_call_params("agent.promote", json!({"id": id, "exposure": exposure})) {
            Ok(value) => {
                println!(
                    "agent {id}: exposure={} digest={}",
                    value["exposure"].as_str().unwrap_or("-"),
                    value["digest"].as_str().unwrap_or("-")
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "remove" {
        let Some(id) = args.get(1) else {
            eprintln!("harnessctl: agent remove <id>");
            return ExitCode::from(2);
        };
        return match control_call_params("agent.remove", json!({"id": id})) {
            Ok(_) => {
                println!("agent removed: {id}");
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "pin" {
        let Some(id) = args.get(1).map(String::as_str) else {
            eprintln!("harnessctl: agent pin <id> <tool...> | --clear");
            return ExitCode::from(2);
        };
        let tools: Vec<String> = args[2..]
            .iter()
            .filter(|arg| !arg.starts_with("--"))
            .filter(|arg| arg.as_str() != "clear")
            .cloned()
            .collect();
        let pinned = if tools.is_empty() || args.iter().any(|arg| arg == "--clear") {
            Value::Null
        } else {
            json!(tools)
        };
        return match control_call_params("agent.pinned", json!({"id": id, "pinned": pinned})) {
            Ok(value) => {
                let label = match value.get("pinned") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => "global default".to_string(),
                };
                println!("agent {id}: pinned = [{label}]");
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "tools" {
        return match control_call_params("agent.tools", json!({})) {
            Ok(value) => {
                let tools = value["tools"].as_array().cloned().unwrap_or_default();
                println!(
                    "{:<20} {:<8} {:<10} DESCRIPTION",
                    "NAME", "ENABLED", "APPROVAL"
                );
                for tool in tools {
                    println!(
                        "{:<20} {:<8} {:<10} {}",
                        tool["name"].as_str().unwrap_or("-"),
                        tool["enabled"].as_bool().unwrap_or(false),
                        tool["requires_approval"].as_bool().unwrap_or(false),
                        tool["description"].as_str().unwrap_or("")
                    );
                }
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "grants" {
        if args.iter().any(|arg| arg == "--revoke") {
            let parent = args
                .iter()
                .position(|arg| arg == "--revoke")
                .and_then(|index| args.get(index + 1))
                .map(String::as_str);
            let digest = args
                .iter()
                .position(|arg| arg == "--revoke")
                .and_then(|index| args.get(index + 2))
                .map(String::as_str)
                .filter(|value| value.starts_with("sha256:"));
            return match control_call_params(
                "agent.grants.spawn.revoke",
                json!({"parent": parent, "digest": digest}),
            ) {
                Ok(value) => {
                    println!(
                        "spawn grants revoked: {}",
                        value["revoked"].as_u64().unwrap_or(0)
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&err),
            };
        }
        let parent = args.get(1).map(String::as_str);
        return match control_call_params("agent.grants.spawn", json!({"parent": parent})) {
            Ok(value) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value["grants"])
                        .unwrap_or_else(|_| value["grants"].to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "pubkey" {
        let Some(seed) = args
            .iter()
            .position(|arg| arg == "--seed")
            .and_then(|index| args.get(index + 1))
        else {
            eprintln!("harnessctl: agent pubkey --seed <32-byte-hex>");
            return ExitCode::from(2);
        };
        let seed = match harnessos_oci::seed_from_hex(seed) {
            Ok(seed) => seed,
            Err(err) => return fail(&format!("seed: {err}")),
        };
        let public = harnessos_oci::public_key_from_seed(&seed);
        println!(
            "{}",
            public
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        return ExitCode::SUCCESS;
    }
    if command == "package" {
        let (Some(manifest), Some(rootfs), Some(output), Some(seed)) = (
            args.get(1),
            args.get(2),
            args.get(3),
            args.iter()
                .position(|arg| arg == "--seed")
                .and_then(|index| args.get(index + 1)),
        ) else {
            eprintln!(
                "harnessctl: agent package <manifest.json> <rootfs-dir> <output-dir> --seed <32-byte-hex>"
            );
            return ExitCode::from(2);
        };
        let seed = match harnessos_oci::seed_from_hex(seed) {
            Ok(seed) => seed,
            Err(err) => return fail(&format!("seed: {err}")),
        };
        return match harnessos_oci::build(
            std::path::Path::new(manifest),
            std::path::Path::new(rootfs),
            std::path::Path::new(output),
            &seed,
        ) {
            Ok(info) => {
                println!(
                    "package: {} ({})",
                    info.directory.display(),
                    info.index_digest
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&format!("package: {err}")),
        };
    }
    if command == "install"
        && args
            .get(1)
            .map(|path| path.starts_with("oci:"))
            .unwrap_or(false)
    {
        let path = args[1].trim_start_matches("oci:");
        return match control_call_params_timeout(
            "agent.install_oci",
            json!({"path": path}),
            Duration::from_secs(600),
        ) {
            Ok(value) => {
                println!("agent installed: {}", value["id"].as_str().unwrap_or("-"));
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "update" {
        let Some(path) = args.get(1) else {
            eprintln!("harnessctl: agent update oci:<dir>");
            return ExitCode::from(2);
        };
        let path = path.trim_start_matches("oci:");
        return match control_call_params_timeout(
            "agent.update_oci",
            json!({"path": path}),
            Duration::from_secs(600),
        ) {
            Ok(value) => {
                println!("agent updated: {}", value["id"].as_str().unwrap_or("-"));
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "rollback" {
        let Some(id) = args.get(1) else {
            eprintln!("harnessctl: agent rollback <id>");
            return ExitCode::from(2);
        };
        return match control_call_params("agent.rollback_oci", json!({"id": id})) {
            Ok(value) => {
                println!("agent rolled back: {}", value["id"].as_str().unwrap_or("-"));
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "install" {
        let Some(path) = args.get(1) else {
            eprintln!("harnessctl: agent install <manifest.json>");
            return ExitCode::from(2);
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) => return fail(&format!("read {path}: {err}")),
        };
        let manifest: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(err) => return fail(&format!("parse {path}: {err}")),
        };
        return match control_call_params("agent.install", json!({"manifest": manifest})) {
            Ok(value) => {
                println!("agent installed: {}", value["id"].as_str().unwrap_or("-"));
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "catalog" {
        return match control_call_params("agent.catalog", json!({})) {
            Ok(value) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value["manifests"])
                        .unwrap_or_else(|_| value.to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "use" {
        let Some(id) = args.get(1) else {
            eprintln!("harnessctl: agent use <id>");
            return ExitCode::from(2);
        };
        return match control_call_params("agent.use", json!({"id": id})) {
            Ok(value) => {
                println!(
                    "default agent: {}",
                    value["default_agent"].as_str().unwrap_or("-")
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "list" {
        return match control_call_params("agent.list", json!({})) {
            Ok(value) => {
                let agents = value["agents"].as_array().cloned().unwrap_or_default();
                if agents.is_empty() {
                    println!("no agents registered");
                } else {
                    println!(
                        "{:<22} {:<8} {:<5} {:<10} {:<10} {:<8}",
                        "ID", "KIND", "TRUST", "STATE", "CGROUP", "PID"
                    );
                    for agent in agents {
                        let acb = &agent["acb"];
                        println!(
                            "{:<22} {:<8} {:<5} {:<10} {:<10} {:<8}",
                            acb["id"].as_str().unwrap_or("-"),
                            acb["kind"].as_str().unwrap_or("-"),
                            acb["trust"].as_str().unwrap_or("-"),
                            acb["state"].as_str().unwrap_or("-"),
                            acb["cgroup_id"]
                                .as_u64()
                                .map(|value| value.to_string())
                                .unwrap_or_else(|| "-".to_string()),
                            acb["pid"]
                                .as_u64()
                                .map(|value| value.to_string())
                                .unwrap_or_else(|| "-".to_string()),
                        );
                    }
                }
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "spawn" {
        let params = if let Some(manifest) = args.get(1) {
            json!({"manifest": manifest})
        } else {
            json!({})
        };
        return match control_call_params("agent.spawn", params) {
            Ok(value) => {
                println!("agent spawned: {}", value["id"].as_str().unwrap_or("-"));
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "model" || command == "default-model" {
        // harnessctl agent model <id> [<profile>|default|system]
        let Some(id) = args.get(1) else {
            eprintln!("harnessctl: agent model <id> [<profile>|default]");
            return ExitCode::from(2);
        };
        let requested = args.get(2).map(String::as_str).unwrap_or("default");
        let profile = match requested {
            "default" | "system" | "clear" | "-" => {
                let config = env::var("HARNESSOS_LLMGW_CONFIG")
                    .unwrap_or_else(|_| "/etc/llmgw.json".to_string());
                match harnessos_llm_config::load(&config)
                    .ok()
                    .and_then(|effective| {
                        effective.active_installed(&harnessos_llm_config::local_model_path())
                    }) {
                    Some(profile) => profile,
                    None => return fail("no installed system model profile available"),
                }
            }
            other => other.to_string(),
        };
        return match control_call_params(
            "agent.default_model.set",
            json!({"id": id, "profile": profile}),
        ) {
            Ok(_) => {
                println!("agent {id}: default model -> {profile}");
                println!("harnessctl: new chats/sessions inherit this model; existing sessions keep theirs");
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "call" {
        let Some(id) = args.get(1) else {
            eprintln!("harnessctl: agent call <id> \"<message>\"");
            return ExitCode::from(2);
        };
        let message = args[2..].join(" ");
        if message.trim().is_empty() {
            eprintln!("harnessctl: agent call requires a message");
            return ExitCode::from(2);
        }
        return match control_call_params_timeout(
            "agent.call",
            json!({"id": id, "message": message}),
            Duration::from_secs(3600),
        ) {
            Ok(value) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    if command == "ui" {
        let Some(id) = args.get(1) else {
            eprintln!("harnessctl: agent ui <id>");
            return ExitCode::from(2);
        };
        return match control_call_params("agent.ui", json!({"id": id})) {
            Ok(value) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    let id = match args.get(1) {
        Some(id) => id.clone(),
        None => {
            eprintln!("harnessctl: agent {command} requires an agent id");
            return ExitCode::from(2);
        }
    };
    if command == "scope" {
        let socket = format!("/run/harness/agents/{id}.sock");
        let session = flag_value(args, "--session").map(|value| json!(value));
        let params = json!({ "session": session });
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "scope", "params": params });
        return match rpc(&socket, &request, AGENT_TIMEOUT) {
            Ok(response) => {
                if let Some(error) = response.get("error") {
                    return fail(&format!("agentd error: {error}"));
                }
                println!(
                    "{}",
                    serde_json::to_string(&response["result"])
                        .unwrap_or_else(|_| response["result"].to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        };
    }
    let (method, params) = match command {
        "inspect" => ("agent.inspect", json!({"id": id})),
        "freeze" => ("agent.freeze", json!({"id": id})),
        "resume" => ("agent.resume", json!({"id": id})),
        "stop" => ("agent.stop", json!({"id": id})),
        "revoke" => ("agent.revoke", json!({"id": id})),
        "restart" => ("agent.restart", json!({"id": id})),
        other => {
            eprintln!("harnessctl: unknown agent command '{other}'");
            return ExitCode::from(2);
        }
    };
    match control_call_params(method, params) {
        Ok(value) => {
            if command == "inspect" {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                );
            } else {
                println!(
                    "agent {command}: {}",
                    value["ok"].as_bool().unwrap_or(false)
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn health_component(name: &str, result: Result<String, String>) -> usize {
    match result {
        Ok(detail) => {
            println!("{name:<10} ok   {detail}");
            0
        }
        Err(err) => {
            println!("{name:<10} FAIL {err}");
            1
        }
    }
}

fn health() -> ExitCode {
    let mut failures = 0usize;

    failures += health_component(
        "harnessd",
        control_call("health").map(|value| format!("uptime {}s", value["uptime_s"])),
    );

    failures += health_component(
        "llm",
        control_call("status").and_then(|status| {
            let ready = status["llm"]["ready"].as_bool().unwrap_or(false);
            let sample = status["llm"]["sample"].as_str().unwrap_or("-");
            if ready {
                Ok(format!("ready (sample={sample})"))
            } else {
                Err(format!(
                    "not ready (last_error={})",
                    status["llm"]["last_error"]
                ))
            }
        }),
    );

    failures += health_component(
        "agentd",
        agent_call_timeout("ping", json!({}), Duration::from_secs(3))
            .map(|_| "reachable".to_string()),
    );
    failures += health_component(
        "toold",
        toold_call("ping", json!({})).map(|_| "reachable".to_string()),
    );

    println!("overall: {}", if failures == 0 { "ok" } else { "degraded" });
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn metric(out: &mut String, name: &str, value: &str) {
    out.push_str(name);
    out.push(' ');
    out.push_str(value);
    out.push('\n');
}

fn metrics_text(
    status: Option<&Value>,
    agent: Option<&Value>,
    tools: Option<&Value>,
    audit: Option<&harnessos_audit::VerifyReport>,
    audit_bytes: u64,
) -> String {
    let mut out = String::new();
    out.push_str("# TYPE harnessos_up gauge\n");
    metric(
        &mut out,
        "harnessos_up",
        if status.is_some() { "1" } else { "0" },
    );
    out.push_str("# TYPE harnessos_service_running gauge\n");
    out.push_str("# TYPE harnessos_service_restarts_total counter\n");
    if let Some(services) = status.and_then(|value| value["services"].as_array()) {
        for service in services {
            let name = service["name"].as_str().unwrap_or("?");
            let running = service["state"].as_str() == Some("running");
            metric(
                &mut out,
                &format!("harnessos_service_running{{service=\"{name}\"}}"),
                if running { "1" } else { "0" },
            );
            metric(
                &mut out,
                &format!("harnessos_service_restarts_total{{service=\"{name}\"}}"),
                &service["restarts"].as_u64().unwrap_or(0).to_string(),
            );
        }
    }
    out.push_str("# TYPE harnessos_llm_ready gauge\n");
    let ready = status
        .map(|value| value["llm"]["ready"].as_bool().unwrap_or(false))
        .unwrap_or(false);
    metric(
        &mut out,
        "harnessos_llm_ready",
        if ready { "1" } else { "0" },
    );

    out.push_str("# TYPE harnessos_agent_sessions_total gauge\n");
    metric(
        &mut out,
        "harnessos_agent_sessions_total",
        &agent
            .and_then(|value| value["sessions"].as_i64())
            .unwrap_or(0)
            .to_string(),
    );
    out.push_str("# TYPE harnessos_agent_pending_approvals gauge\n");
    metric(
        &mut out,
        "harnessos_agent_pending_approvals",
        &agent
            .and_then(|value| value["pending"].as_u64())
            .unwrap_or(0)
            .to_string(),
    );
    out.push_str("# TYPE harnessos_tools_total gauge\n");
    metric(
        &mut out,
        "harnessos_tools_total",
        &tools
            .and_then(|value| value["tools"].as_array())
            .map(|items| items.len())
            .unwrap_or(0)
            .to_string(),
    );
    out.push_str("# TYPE harnessos_audit_events_total counter\n");
    metric(
        &mut out,
        "harnessos_audit_events_total",
        &audit.map(|report| report.events).unwrap_or(0).to_string(),
    );
    out.push_str("# TYPE harnessos_audit_chain_ok gauge\n");
    metric(
        &mut out,
        "harnessos_audit_chain_ok",
        if audit.map(|report| report.ok).unwrap_or(false) {
            "1"
        } else {
            "0"
        },
    );
    out.push_str("# TYPE harnessos_audit_bytes gauge\n");
    metric(&mut out, "harnessos_audit_bytes", &audit_bytes.to_string());
    out
}

fn metrics() -> ExitCode {
    let status = control_call("status").ok();
    let agent = agent_call_timeout("status", json!({}), Duration::from_secs(3)).ok();
    let tools = toold_call("tools/list", json!({})).ok();
    let path = env::var("HARNESSOS_AUDIT_LOG").unwrap_or_else(|_| DEFAULT_AUDIT.to_string());
    let audit = harnessos_audit::verify(Path::new(&path)).ok();
    let audit_bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    print!(
        "{}",
        metrics_text(
            status.as_ref(),
            agent.as_ref(),
            tools.as_ref(),
            audit.as_ref(),
            audit_bytes
        )
    );
    ExitCode::SUCCESS
}

fn rotate_audit(path: &Path) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let mut rotated = path.with_file_name(format!("audit-{stamp}.jsonl"));
    let mut suffix = 1u32;
    while rotated.exists() {
        rotated = path.with_file_name(format!("audit-{stamp}-{suffix}.jsonl"));
        suffix += 1;
    }
    if path.exists() {
        std::fs::rename(path, &rotated)
            .map_err(|err| format!("cannot rotate {}: {err}", path.display()))?;
    }
    std::fs::write(path, b"").map_err(|err| format!("cannot create {}: {err}", path.display()))?;
    Ok(rotated)
}

fn logs(args: &[String]) -> ExitCode {
    let path = env::var("HARNESSOS_AUDIT_LOG").unwrap_or_else(|_| DEFAULT_AUDIT.to_string());
    let mut verify_flag = false;
    let mut rotate_flag = false;
    let mut tail = 20usize;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--verify" => verify_flag = true,
            "--rotate" => rotate_flag = true,
            "--tail" => {
                index += 1;
                tail = args
                    .get(index)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(20);
            }
            other => {
                eprintln!("harnessctl: unknown logs option '{other}'");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    if rotate_flag {
        match rotate_audit(Path::new(&path)) {
            Ok(rotated) => {
                println!("audit: rotated to {}", rotated.display());
                println!("audit: new chain starts at genesis");
                return ExitCode::SUCCESS;
            }
            Err(err) => return fail(&err),
        }
    }

    if verify_flag {
        match harnessos_audit::verify(std::path::Path::new(&path)) {
            Ok(report) if report.ok => {
                println!("audit: {} event(s), hash-chain OK", report.events);
            }
            Ok(report) => {
                println!(
                    "audit: chain BROKEN: {}",
                    report.error.unwrap_or_else(|| "unknown error".to_string())
                );
                return ExitCode::FAILURE;
            }
            Err(err) => {
                eprintln!("harnessctl: {err}");
                return ExitCode::FAILURE;
            }
        }
    }

    match harnessos_audit::read_events(std::path::Path::new(&path)) {
        Ok(events) => {
            let start = events.len().saturating_sub(tail);
            for event in &events[start..] {
                print_event(event);
            }
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn model_config_path() -> &'static str {
    "/etc/harness.toml"
}

/// The local embedding model is owned by `[memory]` and must never be
/// selected as the chat or system model (it has no chat/logits support).
fn embedding_model_file() -> Option<String> {
    let text = fs::read_to_string(model_config_path()).ok()?;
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

/// Agents follow the OS default model (the gateway's active profile) unless a
/// per-agent setting exists. The file lives outside the agent's writable state
#[derive(Debug, Clone)]
struct LocalModelToml {
    name: String,
    path: String,
    ctx: u64,
    threads: u64,
    mem_budget_mb: u64,
    local_url: String,
    external: bool,
    batch_size: u64,
    ubatch_size: u64,
    parallel: u64,
    threads_batch: u64,
    flash_attn: String,
    load_mode: String,
    seed: i64,
    temperature: f64,
    top_p: f64,
    top_k: u64,
    repeat_penalty: f64,
    repeat_last_n: u64,
}

impl Default for LocalModelToml {
    fn default() -> Self {
        Self {
            name: "qwen3-0.6b-local".to_string(),
            path: "/models/model.gguf".to_string(),
            ctx: 4096,
            threads: 2,
            mem_budget_mb: 1536,
            local_url: "http://127.0.0.1:8081".to_string(),
            external: false,
            batch_size: 2048,
            ubatch_size: 512,
            parallel: 4,
            threads_batch: 0,
            flash_attn: "auto".to_string(),
            load_mode: "auto".to_string(),
            seed: -1,
            temperature: 0.0,
            top_p: 0.95,
            top_k: 40,
            repeat_penalty: 1.1,
            repeat_last_n: 128,
        }
    }
}

fn set_model_toml(path: &Path, settings: &LocalModelToml) -> Result<(), String> {
    let text =
        fs::read_to_string(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let values = [
        ("name", format!("\"{}\"", settings.name)),
        ("path", format!("\"{}\"", settings.path)),
        ("ctx", settings.ctx.to_string()),
        ("threads", settings.threads.to_string()),
        ("mem_budget_mb", settings.mem_budget_mb.to_string()),
        ("local_url", format!("\"{}\"", settings.local_url)),
        ("external", settings.external.to_string()),
        ("batch_size", settings.batch_size.to_string()),
        ("ubatch_size", settings.ubatch_size.to_string()),
        ("parallel", settings.parallel.to_string()),
        ("threads_batch", settings.threads_batch.to_string()),
        ("flash_attn", format!("\"{}\"", settings.flash_attn)),
        ("load_mode", format!("\"{}\"", settings.load_mode)),
        ("seed", settings.seed.to_string()),
        ("temperature", settings.temperature.to_string()),
        ("top_p", settings.top_p.to_string()),
        ("top_k", settings.top_k.to_string()),
        ("repeat_penalty", settings.repeat_penalty.to_string()),
        ("repeat_last_n", settings.repeat_last_n.to_string()),
    ];
    let mut lines = text.lines().map(ToString::to_string).collect::<Vec<_>>();
    let mut in_model = false;
    let mut seen = std::collections::BTreeSet::new();
    for line in &mut lines {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_model = trimmed == "[model]";
            continue;
        }
        if !in_model {
            continue;
        }
        for (key, value) in &values {
            if trimmed.starts_with(&format!("{key} = ")) {
                *line = format!("{key} = {value}");
                seen.insert(*key);
                break;
            }
        }
    }
    if let Some(index) = lines.iter().position(|line| line.trim() == "[model]") {
        let missing = values
            .iter()
            .filter(|(key, _)| !seen.contains(*key))
            .map(|(key, value)| format!("{key} = {value}"))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            let mut insert_at = index + 1;
            // Keep new keys inside the [model] section, after its last line.
            while insert_at < lines.len()
                && !lines[insert_at].trim_start().starts_with('[')
                && !lines[insert_at].trim().is_empty()
            {
                insert_at += 1;
            }
            lines.splice(insert_at..insert_at, missing);
        }
    }
    fs::write(path, lines.join("\n") + "\n")
        .map_err(|err| format!("cannot write {}: {err}", path.display()))
}

/// Current `[model]` values from harness.toml (defaults when missing).
fn read_model_toml(path: &Path) -> LocalModelToml {
    let text = fs::read_to_string(path).unwrap_or_default();
    let value = |key: &str| {
        text.lines().find_map(|line| {
            line.trim_start().strip_prefix(key).map(|value| {
                value
                    .split('#')
                    .next()
                    .unwrap_or(value)
                    .trim()
                    .trim_matches('"')
                    .to_string()
            })
        })
    };
    let defaults = LocalModelToml::default();
    LocalModelToml {
        name: value("name = ").unwrap_or(defaults.name),
        path: value("path = ").unwrap_or(defaults.path),
        ctx: value("ctx = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.ctx),
        threads: value("threads = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.threads),
        mem_budget_mb: value("mem_budget_mb = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.mem_budget_mb),
        local_url: value("local_url = ").unwrap_or(defaults.local_url),
        external: value("external = ")
            .map(|v| v == "true")
            .unwrap_or(defaults.external),
        batch_size: value("batch_size = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.batch_size),
        ubatch_size: value("ubatch_size = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.ubatch_size),
        parallel: value("parallel = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.parallel),
        threads_batch: value("threads_batch = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.threads_batch),
        flash_attn: value("flash_attn = ").unwrap_or(defaults.flash_attn),
        load_mode: value("load_mode = ").unwrap_or(defaults.load_mode),
        seed: value("seed = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.seed),
        temperature: value("temperature = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.temperature),
        top_p: value("top_p = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.top_p),
        top_k: value("top_k = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.top_k),
        repeat_penalty: value("repeat_penalty = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.repeat_penalty),
        repeat_last_n: value("repeat_last_n = ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.repeat_last_n),
    }
}

fn local_model_choice(value: &str, allowed: &[&str]) -> Result<String, String> {
    if allowed.contains(&value) {
        Ok(value.to_string())
    } else {
        Err(format!("must be one of {}", allowed.join(", ")))
    }
}

fn next_model_value<T: std::str::FromStr>(
    args: &[String],
    index: &mut usize,
    flag: &str,
) -> Result<T, String> {
    *index += 1;
    let raw = args
        .get(*index)
        .ok_or_else(|| format!("{flag} needs a value"))?;
    raw.parse::<T>()
        .map_err(|_| format!("invalid value for {flag}: {raw}"))
}

fn model(args: &[String]) -> ExitCode {
    let config = match llm_config() {
        Ok(config) => config,
        Err(err) => return fail(&err),
    };
    let active = llm_active(&config);
    let command = args.first().map(String::as_str).unwrap_or("list");
    let models_dir = Path::new("/models");
    let local_files = fs::read_dir(models_dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| name.ends_with(".gguf"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    match command {
        "list" => {
            println!("models: active profile: {active}");
            println!("  local files in /models:");
            for file in &local_files {
                if is_embedding_model(file) {
                    println!(
                        "    {:<28} (embedding, managed by [memory] — not selectable)",
                        file
                    );
                    continue;
                }
                let path = models_dir.join(file);
                let size = fs::metadata(&path)
                    .map(|m| m.len() / (1024 * 1024))
                    .unwrap_or(0);
                let current = active == "local"
                    && fs::read_to_string(model_config_path())
                        .ok()
                        .map(|text| text.contains(&format!("path = \"/models/{file}\"")))
                        .unwrap_or(false);
                println!(
                    "  {}{:<28} (local) {:>6} MB",
                    if current { "* " } else { "  " },
                    file,
                    size
                );
            }
            if let Some(profiles) = config["profiles"].as_object() {
                println!("  DMR/cloud profiles:");
                for (name, profile) in profiles {
                    if name == "local" || !profile_configured(profile) {
                        continue;
                    }
                    let kind = harnessos_llm_config::profile_type(profile);
                    println!(
                        "  {}{} ({}) {:<12} {}",
                        if name == &active { "* " } else { "  " },
                        name,
                        kind,
                        harnessos_llm_config::protocol_of(profile).unwrap_or("?"),
                        profile["model"].as_str().unwrap_or("-")
                    );
                }
            }
            ExitCode::SUCCESS
        }
        "use" => {
            let Some(name) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl model use <local-file|profile|local>");
                return ExitCode::from(2);
            };
            if name != "local" && is_embedding_model(name) {
                eprintln!(
                    "harnessctl: '{name}' is the embedding model managed by [memory]; it cannot be used as the chat/system model"
                );
                return ExitCode::from(2);
            }
            if name != "local" && !local_files.iter().any(|file| file == name) {
                if config["profiles"].get(name).is_none() {
                    eprintln!(
                        "harnessctl: unknown model/profile '{name}' (see harnessctl model list)"
                    );
                    return ExitCode::from(2);
                }
                if !profile_configured(&config["profiles"][name]) {
                    eprintln!(
                        "harnessctl: profile '{name}' is not installed (model, key or egress missing)"
                    );
                    return ExitCode::from(2);
                }
                if harnessos_llm_config::profile_scope(&config["profiles"][name]) != "os" {
                    eprintln!("harnessctl: profile '{name}' is agent-scoped and cannot be the system model");
                    return ExitCode::from(2);
                }
                let path = config["active_file"]
                    .as_str()
                    .unwrap_or("/var/lib/harness/llm-active");
                if let Some(parent) = Path::new(path).parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if let Err(err) = fs::write(path, format!("{name}\n")) {
                    return fail(&format!("cannot write {path}: {err}"));
                }
                println!("model: default -> {name} (cloud/custom profile)");
                return ExitCode::SUCCESS;
            }
            let file = if name == "local" {
                let text = fs::read_to_string(model_config_path()).unwrap_or_default();
                let current = text
                    .lines()
                    .find_map(|line| line.trim().strip_prefix("path = \""))
                    .and_then(|value| value.strip_suffix('"'))
                    .and_then(|path| Path::new(path).file_name())
                    .and_then(|name| name.to_str())
                    .map(ToString::to_string);
                match current {
                    Some(current) if !is_embedding_model(&current) => current,
                    _ => local_files
                        .iter()
                        .find(|file| !is_embedding_model(file))
                        .cloned()
                        .unwrap_or_else(|| "model.gguf".to_string()),
                }
            } else {
                name.to_string()
            };
            let path = models_dir.join(&file);
            if !path.is_file() {
                return fail(&format!("model file not found: {}", path.display()));
            }
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let mem_mb = if size > 4 * 1024 * 1024 * 1024 {
                6144
            } else {
                4096
            };
            let stem = file.strip_suffix(".gguf").unwrap_or(&file);
            let mut settings = read_model_toml(Path::new(model_config_path()));
            settings.name = stem.to_string();
            settings.path = path.to_string_lossy().to_string();
            settings.ctx = 8192;
            settings.mem_budget_mb = mem_mb;
            if let Err(err) = set_model_toml(Path::new(model_config_path()), &settings) {
                return fail(&err);
            }
            let active_path = config["active_file"]
                .as_str()
                .unwrap_or("/var/lib/harness/llm-active");
            if let Err(err) = fs::write(active_path, b"local\n") {
                return fail(&format!("cannot write {active_path}: {err}"));
            }
            if let Err(err) = control_call("restart") {
                eprintln!("harnessctl: warning: restart request failed: {err}; reboot to apply");
            }
            println!(
                "model: default -> local:{file} (ctx=8192, mem={mem_mb}MB); harnessd restarting"
            );
            ExitCode::SUCCESS
        }
        "set" => {
            let mut file: Option<String> = None;
            let mut ctx: Option<u64> = None;
            let mut threads: Option<u64> = None;
            let mut mem_mb: Option<u64> = None;
            let mut local_url: Option<String> = None;
            let mut external: Option<bool> = None;
            let mut batch_size: Option<u64> = None;
            let mut ubatch_size: Option<u64> = None;
            let mut parallel: Option<u64> = None;
            let mut threads_batch: Option<u64> = None;
            let mut flash_attn: Option<String> = None;
            let mut load_mode: Option<String> = None;
            let mut seed: Option<i64> = None;
            let mut temperature: Option<f64> = None;
            let mut top_p: Option<f64> = None;
            let mut top_k: Option<u64> = None;
            let mut repeat_penalty: Option<f64> = None;
            let mut repeat_last_n: Option<u64> = None;
            let mut i = 1;
            while i < args.len() {
                let flag = args[i].as_str();
                let result =
                    match flag {
                        "--file" => {
                            i += 1;
                            file = args.get(i).cloned();
                            if file.is_none() {
                                Err("--file needs a value".to_string())
                            } else {
                                Ok(())
                            }
                        }
                        "--ctx" => {
                            next_model_value::<u64>(args, &mut i, flag).map(|v| ctx = Some(v))
                        }
                        "--threads" => {
                            next_model_value::<u64>(args, &mut i, flag).map(|v| threads = Some(v))
                        }
                        "--mem-mb" => {
                            next_model_value::<u64>(args, &mut i, flag).map(|v| mem_mb = Some(v))
                        }
                        "--local-url" => next_model_value::<String>(args, &mut i, flag)
                            .map(|v| local_url = Some(v)),
                        "--external" => {
                            external = Some(true);
                            Ok(())
                        }
                        "--managed" => {
                            external = Some(false);
                            Ok(())
                        }
                        "--batch-size" => next_model_value::<u64>(args, &mut i, flag)
                            .map(|v| batch_size = Some(v)),
                        "--ubatch-size" => next_model_value::<u64>(args, &mut i, flag)
                            .map(|v| ubatch_size = Some(v)),
                        "--parallel" => {
                            next_model_value::<u64>(args, &mut i, flag).map(|v| parallel = Some(v))
                        }
                        "--threads-batch" => next_model_value::<u64>(args, &mut i, flag)
                            .map(|v| threads_batch = Some(v)),
                        "--flash-attn" => next_model_value::<String>(args, &mut i, flag)
                            .and_then(|v| local_model_choice(&v, &["auto", "on", "off"]))
                            .map(|v| flash_attn = Some(v)),
                        "--load-mode" => next_model_value::<String>(args, &mut i, flag)
                            .and_then(|v| {
                                local_model_choice(
                                    &v,
                                    &["auto", "none", "mmap", "mlock", "mmap+mlock", "dio"],
                                )
                            })
                            .map(|v| load_mode = Some(v)),
                        "--seed" => {
                            next_model_value::<i64>(args, &mut i, flag).map(|v| seed = Some(v))
                        }
                        "--temperature" => next_model_value::<f64>(args, &mut i, flag)
                            .map(|v| temperature = Some(v)),
                        "--top-p" => {
                            next_model_value::<f64>(args, &mut i, flag).map(|v| top_p = Some(v))
                        }
                        "--top-k" => {
                            next_model_value::<u64>(args, &mut i, flag).map(|v| top_k = Some(v))
                        }
                        "--repeat-penalty" => next_model_value::<f64>(args, &mut i, flag)
                            .map(|v| repeat_penalty = Some(v)),
                        "--repeat-last-n" => next_model_value::<u64>(args, &mut i, flag)
                            .map(|v| repeat_last_n = Some(v)),
                        other => Err(format!("unknown model set option '{other}'")),
                    };
                if let Err(err) = result {
                    eprintln!("harnessctl: {err}");
                    return ExitCode::from(2);
                }
                i += 1;
            }
            let any = file.is_some()
                || ctx.is_some()
                || threads.is_some()
                || mem_mb.is_some()
                || local_url.is_some()
                || external.is_some()
                || batch_size.is_some()
                || ubatch_size.is_some()
                || parallel.is_some()
                || threads_batch.is_some()
                || flash_attn.is_some()
                || load_mode.is_some()
                || seed.is_some()
                || temperature.is_some()
                || top_p.is_some()
                || top_k.is_some()
                || repeat_penalty.is_some()
                || repeat_last_n.is_some();
            if !any {
                eprintln!(
                    "harnessctl: usage: model set [--file FILE.gguf] [--ctx N] [--threads N] [--mem-mb N] [--local-url URL] [--external|--managed] [--batch-size N] [--ubatch-size N] [--parallel N] [--threads-batch N] [--flash-attn auto|on|off] [--load-mode auto|none|mmap|mlock|mmap+mlock|dio] [--seed N] [--temperature N] [--top-p N] [--top-k N] [--repeat-penalty N] [--repeat-last-n N]"
                );
                return ExitCode::from(2);
            }
            let mut settings = read_model_toml(Path::new(model_config_path()));
            if let Some(file) = file.as_deref() {
                if file.is_empty()
                    || file.contains('/')
                    || file.contains('\\')
                    || !file.ends_with(".gguf")
                {
                    eprintln!("harnessctl: invalid model file '{file}'");
                    return ExitCode::from(2);
                }
                if is_embedding_model(file) {
                    eprintln!(
                        "harnessctl: '{file}' is the embedding model managed by [memory]; it cannot be used as the chat/system model"
                    );
                    return ExitCode::from(2);
                }
                let path = models_dir.join(file);
                if !path.is_file() {
                    eprintln!("harnessctl: model file not found: {}", path.display());
                    return ExitCode::from(2);
                }
                settings.name = file.strip_suffix(".gguf").unwrap_or(file).to_string();
                settings.path = path.to_string_lossy().to_string();
            }
            if let Some(value) = ctx {
                settings.ctx = value;
            }
            if let Some(value) = threads {
                settings.threads = value;
            }
            if let Some(value) = mem_mb {
                settings.mem_budget_mb = value;
            }
            if let Some(value) = local_url {
                match harnessos_config::normalize_local_url(&value) {
                    Ok(url) => settings.local_url = url,
                    Err(err) => {
                        eprintln!("harnessctl: {err}");
                        return ExitCode::from(2);
                    }
                }
            }
            if let Some(value) = external {
                settings.external = value;
            }
            if let Some(value) = batch_size {
                settings.batch_size = value;
            }
            if let Some(value) = ubatch_size {
                settings.ubatch_size = value;
            }
            if let Some(value) = parallel {
                settings.parallel = value;
            }
            if let Some(value) = threads_batch {
                settings.threads_batch = value;
            }
            if let Some(value) = flash_attn {
                settings.flash_attn = value;
            }
            if let Some(value) = load_mode {
                settings.load_mode = value;
            }
            if let Some(value) = seed {
                settings.seed = value;
            }
            if let Some(value) = temperature {
                settings.temperature = value;
            }
            if let Some(value) = top_p {
                settings.top_p = value;
            }
            if let Some(value) = top_k {
                settings.top_k = value;
            }
            if let Some(value) = repeat_penalty {
                settings.repeat_penalty = value;
            }
            if let Some(value) = repeat_last_n {
                settings.repeat_last_n = value;
            }
            if let Err(err) = harnessos_config::validate_local_url(&settings.local_url) {
                eprintln!("harnessctl: {err}");
                return ExitCode::from(2);
            }
            if !(512..=32768).contains(&settings.ctx) {
                eprintln!("harnessctl: ctx must be 512..=32768");
                return ExitCode::from(2);
            }
            if !(1..=64).contains(&settings.threads) {
                eprintln!("harnessctl: threads must be 1..=64");
                return ExitCode::from(2);
            }
            if !(256..=16384).contains(&settings.mem_budget_mb) {
                eprintln!("harnessctl: mem-budget must be 256..=16384 MB");
                return ExitCode::from(2);
            }
            if !(1..=8192).contains(&settings.batch_size) {
                eprintln!("harnessctl: batch-size must be 1..=8192");
                return ExitCode::from(2);
            }
            if !(1..=2048).contains(&settings.ubatch_size) {
                eprintln!("harnessctl: ubatch-size must be 1..=2048");
                return ExitCode::from(2);
            }
            if settings.ubatch_size > settings.batch_size {
                eprintln!("harnessctl: ubatch-size must not exceed batch-size");
                return ExitCode::from(2);
            }
            if !(1..=16).contains(&settings.parallel) {
                eprintln!("harnessctl: parallel must be 1..=16");
                return ExitCode::from(2);
            }
            if settings.threads_batch > 64 {
                eprintln!("harnessctl: threads-batch must be 0..=64");
                return ExitCode::from(2);
            }
            if !["auto", "on", "off"].contains(&settings.flash_attn.as_str()) {
                eprintln!("harnessctl: flash-attn must be auto, on or off");
                return ExitCode::from(2);
            }
            if !["auto", "none", "mmap", "mlock", "mmap+mlock", "dio"]
                .contains(&settings.load_mode.as_str())
            {
                eprintln!(
                    "harnessctl: load-mode must be auto, none, mmap, mlock, mmap+mlock or dio"
                );
                return ExitCode::from(2);
            }
            if !(-1..=2_147_483_647).contains(&settings.seed) {
                eprintln!("harnessctl: seed must be -1..=2147483647");
                return ExitCode::from(2);
            }
            if !settings.temperature.is_finite() || !(0.0..=2.0).contains(&settings.temperature) {
                eprintln!("harnessctl: temperature must be 0..=2");
                return ExitCode::from(2);
            }
            if !settings.top_p.is_finite() || !(0.0..=1.0).contains(&settings.top_p) {
                eprintln!("harnessctl: top-p must be 0..=1");
                return ExitCode::from(2);
            }
            if settings.top_k > 1000 {
                eprintln!("harnessctl: top-k must be 0..=1000");
                return ExitCode::from(2);
            }
            if !settings.repeat_penalty.is_finite()
                || !(0.0..=2.0).contains(&settings.repeat_penalty)
            {
                eprintln!("harnessctl: repeat-penalty must be 0..=2");
                return ExitCode::from(2);
            }
            if settings.repeat_last_n > 2048 {
                eprintln!("harnessctl: repeat-last-n must be 0..=2048");
                return ExitCode::from(2);
            }
            if let Err(err) = set_model_toml(Path::new(model_config_path()), &settings) {
                return fail(&err);
            }
            let mut applied = false;
            if let Err(err) = control_call("model.reload") {
                eprintln!(
                    "harnessctl: warning: llama-server reload failed: {err}; reboot to apply"
                );
            } else {
                applied = true;
            }
            println!(
                "model: local {} local_url={} external={} ctx={} threads={} mem={}MB batch={}/{} parallel={} temp={} top_p={} top_k={} repeat={}/{} threads_batch={} flash_attn={} load_mode={} seed={}{}",
                settings.name,
                settings.local_url,
                settings.external,
                settings.ctx,
                settings.threads,
                settings.mem_budget_mb,
                settings.batch_size,
                settings.ubatch_size,
                settings.parallel,
                settings.temperature,
                settings.top_p,
                settings.top_k,
                settings.repeat_penalty,
                settings.repeat_last_n,
                settings.threads_batch,
                settings.flash_attn,
                settings.load_mode,
                settings.seed,
                if applied {
                    "; llama-server reloading"
                } else {
                    " (saved; applies on the next local launch)"
                }
            );
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("harnessctl: unknown model command '{other}' (list|use|set)");
            ExitCode::from(2)
        }
    }
}

fn read_grubenv(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text =
        fs::read_to_string(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let mut vars = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            vars.push((key.to_string(), value.to_string()));
        }
    }
    Ok(vars)
}

fn write_grubenv(path: &Path, vars: &[(String, String)]) -> Result<(), String> {
    let mut block = String::from("# GRUB Environment Block\n");
    for (key, value) in vars {
        block.push_str(&format!("{key}={value}\n"));
    }
    const SIZE: usize = 1024;
    if block.len() > SIZE {
        return Err("grubenv is too large".to_string());
    }
    while block.len() < SIZE {
        block.push('#');
    }
    fs::write(path, block).map_err(|err| format!("cannot write {}: {err}", path.display()))
}

fn slot(args: &[String]) -> ExitCode {
    let path = Path::new("/boot/EFI/BOOT/grubenv");
    if !path.is_file() {
        return fail("grubenv not found: /boot/EFI/BOOT/grubenv (ESP not mounted?)");
    }
    let mut vars = match read_grubenv(path) {
        Ok(vars) => vars,
        Err(err) => return fail(&err),
    };
    let command = args.first().map(String::as_str).unwrap_or("status");
    match command {
        "status" => {
            for key in ["default", "boot_attempts", "boot_success", "llmtimeout"] {
                let value = vars
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.as_str())
                    .unwrap_or("?");
                println!("slot: {key}={value}");
            }
            ExitCode::SUCCESS
        }
        "a" | "b" => {
            let value = if command == "a" { "0" } else { "1" };
            let mut set = |key: &str, value: &str| {
                if let Some(entry) = vars.iter_mut().find(|(name, _)| name == key) {
                    entry.1 = value.to_string();
                } else {
                    vars.push((key.to_string(), value.to_string()));
                }
            };
            set("default", value);
            set("boot_attempts", "0");
            set("boot_success", "0");
            if let Err(err) = write_grubenv(path, &vars) {
                return fail(&err);
            }
            println!(
                "slot: next boot uses slot {} (boot_success reset)",
                command.to_uppercase()
            );
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("harnessctl: unknown slot command '{other}' (status|a|b)");
            ExitCode::from(2)
        }
    }
}

fn tutorial() -> ExitCode {
    println!("============================================================");
    println!(" HarnessOS — AIOS research prototype");
    println!("============================================================");
    println!();
    println!("Это консоль первого запуска. Всё управляется через harnessctl.");
    println!();
    println!("1) Проверить систему:");
    println!("   harnessctl doctor");
    println!("   harnessctl health");
    println!("   harnessctl status");
    println!();
    println!("2) Чат с моделью:");
    println!("   harnessctl ask --stream \"what is 2+2?\"");
    println!("   harnessctl chat");
    println!();
    println!("3) Инструменты (то, что умеет агент):");
    println!("   harnessctl app verify|pack|install|update|rollback|remove|promote ...");
    println!("   harnessctl tool-call calc '{{\"expression\":\"17*23\"}}'");
    println!("   harnessctl tool-call fs.read '{{\"path\":\"/etc/hostname\"}}'");
    println!("   harnessctl tool-call http.fetch '{{\"url\":\"https://example.com\"}}'");
    println!("   harnessctl tool-call net.ping '{{\"url\":\"https://api.deepseek.com\"}}'");
    println!();
    println!("4) Модели и провайдеры (default сохраняется):");
    println!("   harnessctl model list");
    println!("   harnessctl model use local|deepseek|<file.gguf>");
    println!("   harnessctl model set [--file F.gguf] [--ctx N] [--threads N] [--mem-mb N] [--local-url URL] [--external|--managed] [--batch-size N] [--ubatch-size N] [--parallel N] [--threads-batch N] [--flash-attn auto|on|off] [--load-mode auto|none|mmap|mlock|mmap+mlock|dio] [--seed N] [--temperature N] [--top-p N] [--top-k N] [--repeat-penalty N] [--repeat-last-n N]");
    println!("   harnessctl llm list");
    println!("   harnessctl llm status");
    println!("   harnessctl llm test deepseek");
    println!("   harnessctl llm use deepseek        # если настроен cloud");
    println!(
        "   harnessctl llm add-profile <name> --protocol openai --provider LABEL --base-url URL --model M --key-file F --egress --use"
    );
    println!(
        "   harnessctl llm set-profile <name> [--base-url URL] [--model M] [--timeout S] [--thinking enabled|disabled] [--egress|--no-egress]"
    );
    println!("   harnessctl llm remove-profile <name> [--purge-key]");
    println!("   harnessctl llm unlock              # passphrase для encrypted key");
    println!();
    println!("5) A/B-слот (если ESP смонтирован):");
    println!("   harnessctl slot status");
    println!("   harnessctl slot a|b");
    println!();
    println!("6) Логи и диагностика:");
    println!("   tail -n 50 /var/log/harness/harnessd.log");
    println!("   tail -n 50 /var/log/harness/llama-server.log");
    println!();
    println!("7) SSH (выключен по умолчанию):");
    println!("   harnessctl remote add-key \"ssh-ed25519 ...\"");
    println!();
    println!("Подсказки: harnessctl help, harnessctl llm --help.");
    println!("============================================================");
    println!();
    let _ = health();
    ExitCode::SUCCESS
}

fn doctor() -> ExitCode {
    println!("HarnessOS doctor");
    let mut failures = 0usize;
    let status = control_call("status");
    match &status {
        Ok(value) => {
            let services = value["services"].as_array().cloned().unwrap_or_default();
            for service in services {
                let name = service["name"].as_str().unwrap_or("?");
                let state = service["state"].as_str().unwrap_or("?");
                println!("service {name:<12} {state}");
                // A build without dropbear has no sshd; its absence is not a
                // doctor failure.
                let optional = match name {
                    "sshd" => !std::path::Path::new("/usr/sbin/dropbear").is_file(),
                    _ => false,
                };
                if state != "running" && name != "llama-server" && !optional {
                    failures += 1;
                }
            }
            let local_ready = value["llm"]["ready"].as_bool().unwrap_or(false);
            let sample = value["llm"]["sample"].as_str().unwrap_or("-");
            println!(
                "local LLM     {} (sample={sample})",
                if local_ready { "ready" } else { "degraded" }
            );
            if !local_ready {
                failures += 1;
            }
        }
        Err(err) => {
            println!("harnessd      FAIL {err}");
            failures += 1;
        }
    }

    let config = match llm_config() {
        Ok(config) => config,
        Err(err) => {
            println!("llmgw config  FAIL {err}");
            return ExitCode::FAILURE;
        }
    };
    let listen = config["listen"].as_str().unwrap_or("127.0.0.1:8080");
    match http_get(listen, "/status")
        .and_then(|body| serde_json::from_str::<Value>(&body).map_err(|err| err.to_string()))
    {
        Ok(gateway) => {
            let active = gateway["active"].as_str().unwrap_or("-");
            let model = gateway["active_model"].as_str().unwrap_or("-");
            let egress = gateway["active_egress"].as_bool().unwrap_or(false);
            let key = gateway["active_key_present"].as_bool();
            let fallback = gateway["fallback"].as_str().unwrap_or("-");
            println!("LLM profile   {active} / {model}");
            println!(
                "LLM flags     egress={egress} thinking={} key={} fallback={fallback}",
                gateway["active_thinking"].as_str().unwrap_or("default"),
                match key {
                    Some(true) => "present",
                    Some(false) => "missing",
                    None => "n/a",
                }
            );
            if !egress && active != "local" {
                println!("LLM           FAIL cloud profile without egress");
                failures += 1;
            }
            if matches!(key, Some(false)) && active != "local" {
                println!("LLM           FAIL cloud key missing (llm set-key)");
                failures += 1;
            }
        }
        Err(err) => {
            println!("LLM           FAIL gateway unavailable: {err}");
            failures += 1;
        }
    }
    if failures == 0 {
        println!("doctor: OK");
        ExitCode::SUCCESS
    } else {
        println!("doctor: {failures} issue(s)");
        ExitCode::FAILURE
    }
}

fn llm_config_path() -> String {
    env::var("HARNESSOS_LLMGW_CONFIG").unwrap_or_else(|_| "/etc/llmgw.json".to_string())
}

fn llm_config() -> Result<Value, String> {
    let path = llm_config_path();
    let effective = harnessos_llm_config::load(&path)?;
    for err in &effective.errors {
        eprintln!("harnessctl: warning: {err}");
    }
    Ok(effective.config)
}

fn llm_active(config: &Value) -> String {
    let path = config["active_file"]
        .as_str()
        .unwrap_or("/var/lib/harness/llm-active");
    fs::read_to_string(path)
        .map(|value| value.trim().to_string())
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| config["default"].as_str().map(ToString::to_string))
        .unwrap_or_default()
}

fn http_get(addr: &str, path: &str) -> Result<String, String> {
    http_get_timeout(addr, path, 10)
}

fn http_get_timeout(addr: &str, path: &str, timeout_s: u64) -> Result<String, String> {
    let mut stream = TcpStream::connect(addr).map_err(|err| format!("connect {addr}: {err}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(timeout_s)));
    let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|err| format!("write: {err}"))?;
    let mut data = Vec::new();
    use std::io::Read;
    stream.read_to_end(&mut data).map_err(|err| {
        let text = err.to_string();
        if text.contains("temporarily unavailable")
            || text.contains("timed out")
            || text.contains("Would block")
        {
            format!(
                "timeout after {timeout_s}s waiting for llmgw (model may still be loading; retry)"
            )
        } else {
            format!("read: {err}")
        }
    })?;
    let text = String::from_utf8_lossy(&data).to_string();
    Ok(text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or(text))
}

fn llm_restart_gateway() -> Result<(), String> {
    let status = control_call("status")?;
    let pid = status["services"]
        .as_array()
        .and_then(|services| services.iter().find(|service| service["name"] == "llmgw"))
        .and_then(|service| service["pid"].as_u64())
        .ok_or_else(|| "llmgw is not running".to_string())?;
    // SAFETY: pid comes from harnessd's status; signal 15 asks the supervisor
    // to restart llmgw and reload /etc/llmgw.json.
    let rc = unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    if rc != 0 {
        return Err(format!(
            "kill({pid}) failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    // The supervisor restarts the service with backoff (2s for the first
    // restart). Wait for the new process so callers and gates do not observe a
    // transient `backoff` state right after a profile write.
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    while std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
        let Ok(status) = control_call("status") else {
            continue;
        };
        let Some(service) = status["services"]
            .as_array()
            .and_then(|services| services.iter().find(|service| service["name"] == "llmgw"))
        else {
            continue;
        };
        if service["state"].as_str() == Some("running")
            && service["pid"]
                .as_u64()
                .is_some_and(|new_pid| new_pid != pid)
        {
            return Ok(());
        }
    }
    Err("llmgw did not come back after restart".to_string())
}

fn llm_overlay_path(config: &Value) -> PathBuf {
    env::var("HARNESSOS_LLMGW_PROFILES")
        .map(PathBuf::from)
        .ok()
        .or_else(|| config["profiles_file"].as_str().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(harnessos_llm_config::DEFAULT_PROFILES))
}

fn llm_overlay_profiles(config: &Value) -> std::collections::BTreeMap<String, Value> {
    harnessos_llm_config::read_overlay(&llm_overlay_path(config)).unwrap_or_default()
}

/// Persist user profiles. Base profiles (`local`, `deepseek`) are image-owned and
/// are written here only when the user explicitly overrides one of them.
fn only_profile_referenced_by(name: &str) -> Vec<String> {
    let state = env::var("HARNESSOS_STATE_DIR").unwrap_or_else(|_| "/var/lib/harness".to_string());
    let mut refs = Vec::new();
    if let Ok(entries) = fs::read_dir(Path::new(&state).join("agent-model")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if fs::read_to_string(&path)
                .ok()
                .map(|value| value.trim() == name)
                .unwrap_or(false)
            {
                refs.push(format!("agent {}", entry.file_name().to_string_lossy()));
            }
        }
    }
    if let Ok(agents) = fs::read_dir(Path::new(&state).join("session-model")) {
        for agent in agents.flatten() {
            let Ok(sessions) = fs::read_dir(agent.path()) else {
                continue;
            };
            for session in sessions.flatten() {
                let selected = fs::read_to_string(session.path()).ok().and_then(|text| {
                    let trimmed = text.trim();
                    if trimmed.starts_with('{') {
                        serde_json::from_str::<Value>(trimmed)
                            .ok()
                            .and_then(|value| value["profile"].as_str().map(ToString::to_string))
                    } else {
                        Some(trimmed.to_string())
                    }
                });
                if selected.as_deref() == Some(name) {
                    refs.push(format!(
                        "session {}/{}",
                        agent.file_name().to_string_lossy(),
                        session.file_name().to_string_lossy()
                    ));
                }
            }
        }
    }
    refs
}

fn llm_write_overlay(
    config: &Value,
    profiles: &std::collections::BTreeMap<String, Value>,
) -> Result<(), String> {
    llm_write_overlay_with_thinking(config, profiles, config["thinking"].as_bool())
}

fn llm_write_overlay_with_thinking(
    config: &Value,
    profiles: &std::collections::BTreeMap<String, Value>,
    thinking: Option<bool>,
) -> Result<(), String> {
    harnessos_llm_config::write_overlay_ext(&llm_overlay_path(config), profiles, thinking)
}

fn profile_allow_host(base_url: &str) -> Result<String, String> {
    harnessos_llm_config::allow_host_for(base_url)
}

/// Update an existing cloud/custom profile in place. Only the flags that are
/// present are changed, so unrelated fields (costs, key_file, allow_host for an
/// unchanged base_url) are preserved. `local` is edited via `model set`, not
/// here: its parameters live in harness.toml.
fn llm_set_profile(args: &[String]) -> ExitCode {
    let Some(name) = args.first().filter(|name| !name.starts_with("--")) else {
        eprintln!(
            "harnessctl: usage: llm set-profile <name> [--provider LABEL] [--protocol openai|anthropic|gemini|dmr] [--base-url URL] [--model MODEL] [--timeout S] [--retries N] [--thinking default|enabled|disabled] [--egress|--no-egress] [--options JSON] [--clear-options]"
        );
        return ExitCode::from(2);
    };
    if name == "local" {
        eprintln!("harnessctl: 'local' is edited with `model set --file/--ctx/--threads/--mem-mb/...` (see model set usage)");
        return ExitCode::from(2);
    }
    let config = match llm_config() {
        Ok(config) => config,
        Err(err) => return fail(&err),
    };
    let Some(current) = config["profiles"].get(name) else {
        eprintln!("harnessctl: unknown profile '{name}'");
        return ExitCode::from(2);
    };
    let mut profile = current.clone();
    let mut egress: Option<bool> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--provider" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    eprintln!("harnessctl: --provider needs a value");
                    return ExitCode::from(2);
                };
                let provider = harnessos_llm_config::sanitize_provider(value);
                if provider.trim().is_empty() {
                    if let Some(object) = profile.as_object_mut() {
                        object.remove("provider");
                    }
                } else {
                    profile["provider"] = Value::String(provider);
                }
            }
            "--protocol" | "--kind" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    eprintln!("harnessctl: --protocol needs a value");
                    return ExitCode::from(2);
                };
                if !matches!(value.as_str(), "openai" | "anthropic" | "gemini" | "dmr") {
                    eprintln!("harnessctl: unsupported protocol '{value}'");
                    return ExitCode::from(2);
                }
                profile["protocol"] = Value::String(value.clone());
                profile["kind"] = Value::String(value.clone());
            }
            "--base-url" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    eprintln!("harnessctl: --base-url needs a value");
                    return ExitCode::from(2);
                };
                if !(value.starts_with("https://") || value.starts_with("http://"))
                    || value.len() > 512
                {
                    eprintln!("harnessctl: base_url must be http(s) and shorter than 512 bytes");
                    return ExitCode::from(2);
                }
                if profile["protocol"].as_str() == Some("dmr") {
                    profile["url"] = Value::String(value.clone());
                    if let Some(object) = profile.as_object_mut() {
                        object.remove("base_url");
                        object.remove("allow_host");
                        object.remove("key_file");
                    }
                } else {
                    let allow_host = match profile_allow_host(value) {
                        Ok(allow_host) => allow_host,
                        Err(err) => {
                            eprintln!("harnessctl: {err}");
                            return ExitCode::from(2);
                        }
                    };
                    profile["base_url"] = Value::String(value.clone());
                    profile["allow_host"] = Value::String(allow_host);
                }
            }
            "--model" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    eprintln!("harnessctl: --model needs a value");
                    return ExitCode::from(2);
                };
                if value.is_empty() || value.len() > 200 {
                    eprintln!("harnessctl: invalid model name");
                    return ExitCode::from(2);
                }
                profile["model"] = Value::String(value.clone());
            }
            "--timeout" => {
                i += 1;
                let Some(timeout) = args.get(i).and_then(|value| value.parse::<u64>().ok()) else {
                    eprintln!("harnessctl: --timeout needs a number of seconds");
                    return ExitCode::from(2);
                };
                if !(1..=600).contains(&timeout) {
                    eprintln!("harnessctl: timeout must be 1..=600");
                    return ExitCode::from(2);
                }
                profile["timeout_s"] = serde_json::json!(timeout);
            }
            "--retries" => {
                i += 1;
                let Some(retries) = args.get(i).and_then(|value| value.parse::<u64>().ok()) else {
                    eprintln!("harnessctl: --retries needs a number");
                    return ExitCode::from(2);
                };
                if retries > 5 {
                    eprintln!("harnessctl: retries must be <= 5");
                    return ExitCode::from(2);
                }
                profile["retries"] = serde_json::json!(retries);
            }
            "--thinking" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    eprintln!("harnessctl: --thinking needs default|enabled|disabled");
                    return ExitCode::from(2);
                };
                if !matches!(value.as_str(), "default" | "enabled" | "disabled") {
                    eprintln!("harnessctl: thinking must be default|enabled|disabled");
                    return ExitCode::from(2);
                }
                if value == "default" {
                    if let Some(object) = profile.as_object_mut() {
                        object.remove("thinking");
                    }
                } else {
                    profile["thinking"] = Value::String(value.clone());
                }
            }
            "--egress" => egress = Some(true),
            "--no-egress" => egress = Some(false),
            "--options" => {
                i += 1;
                let Some(raw) = args.get(i) else {
                    eprintln!("harnessctl: --options needs a JSON object");
                    return ExitCode::from(2);
                };
                let value: Value = match serde_json::from_str(raw) {
                    Ok(value) => value,
                    Err(err) => {
                        eprintln!("harnessctl: invalid --options JSON: {err}");
                        return ExitCode::from(2);
                    }
                };
                if !value.is_object() {
                    eprintln!("harnessctl: --options must be a JSON object");
                    return ExitCode::from(2);
                }
                profile["options"] = value;
            }
            "--clear-options" => {
                if let Some(object) = profile.as_object_mut() {
                    object.remove("options");
                }
            }
            other => {
                eprintln!("harnessctl: unknown set-profile option '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    if profile["protocol"].as_str() == Some("dmr") {
        profile["data_egress"] = Value::Bool(false);
        if let Some(object) = profile.as_object_mut() {
            object.remove("key_file");
            object.remove("allow_host");
        }
    } else if let Some(enabled) = egress {
        profile["data_egress"] = Value::Bool(enabled);
    }
    if let Err(err) = harnessos_llm_config::validate(name, &profile) {
        eprintln!("harnessctl: {err}");
        return ExitCode::from(2);
    }
    let mut profiles = llm_overlay_profiles(&config);
    profiles.insert(name.clone(), profile.clone());
    if let Err(err) = llm_write_overlay(&config, &profiles) {
        return fail(&err);
    }
    if let Err(err) = llm_restart_gateway() {
        eprintln!("harnessctl: warning: {err}; restart llmgw manually");
    }
    audit_privileged(
        "llm_profile_updated",
        serde_json::json!({"profile": name, "egress": profile["data_egress"]}),
    );
    println!("llm: profile '{name}' updated");
    println!(
        "  protocol={} base_url={} model={}",
        profile["protocol"].as_str().unwrap_or("-"),
        profile["base_url"]
            .as_str()
            .or_else(|| profile["url"].as_str())
            .unwrap_or("-"),
        profile["model"].as_str().unwrap_or("-")
    );
    println!(
        "  provider={} egress={} thinking={} timeout_s={} retries={}",
        profile["provider"].as_str().unwrap_or("-"),
        profile["data_egress"].as_bool().unwrap_or(false),
        profile["thinking"].as_str().unwrap_or("default"),
        profile["timeout_s"]
            .as_u64()
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".to_string()),
        profile["retries"]
            .as_u64()
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".to_string())
    );
    ExitCode::SUCCESS
}

fn llm_add_profile(args: &[String]) -> ExitCode {
    let Some(name) = args.first().filter(|name| !name.starts_with("--")) else {
        eprintln!("harnessctl: usage: harnessctl llm add-profile <name> --base-url URL --model MODEL [--protocol openai|anthropic|gemini|dmr] [--provider LABEL] [--key-file FILE] [--egress] [--use]");
        return ExitCode::from(2);
    };
    if name == "local" {
        eprintln!("harnessctl: 'local' is reserved by the base config");
        return ExitCode::from(2);
    }
    let mut protocol = "openai".to_string();
    let mut provider = None;
    let mut base_url = None;
    let mut model = None;
    let mut key_file = None;
    let mut allow_host = None;
    let mut egress = false;
    let mut use_it = false;
    let mut encrypted = false;
    let mut ephemeral = false;
    let mut no_thinking = false;
    let mut timeout = 120u64;
    let mut scope: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--protocol" | "--kind" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    protocol = value.clone();
                }
            }
            "--provider" => {
                i += 1;
                provider = args
                    .get(i)
                    .map(|value| harnessos_llm_config::sanitize_provider(value));
            }
            "--base-url" => {
                i += 1;
                base_url = args.get(i).cloned();
            }
            "--model" => {
                i += 1;
                model = args.get(i).cloned();
            }
            "--key-file" => {
                i += 1;
                key_file = args.get(i).cloned();
            }
            "--allow-host" => {
                i += 1;
                allow_host = args.get(i).cloned();
            }
            "--timeout" => {
                i += 1;
                timeout = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(120);
            }
            "--egress" => egress = true,
            "--use" => use_it = true,
            "--encrypted" => encrypted = true,
            "--ephemeral" => ephemeral = true,
            "--no-thinking" => no_thinking = true,
            "--scope" => {
                i += 1;
                scope = args.get(i).cloned();
            }
            other => {
                eprintln!("harnessctl: unknown add-profile option '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let (Some(base_url), Some(model)) = (base_url, model) else {
        eprintln!("harnessctl: add-profile requires --base-url and --model");
        return ExitCode::from(2);
    };
    let allow_host = match allow_host {
        Some(value) => value,
        None => match profile_allow_host(&base_url) {
            Ok(value) => value,
            Err(err) => return fail(&err),
        },
    };
    let key_path = if ephemeral {
        PathBuf::from("/run/harness/llm").join(format!("{name}.key"))
    } else {
        PathBuf::from(format!("/var/lib/harness/llm/{name}.key"))
    };
    if name == "local" {
        eprintln!("harnessctl: 'local' is reserved by the base config");
        return ExitCode::from(2);
    }
    let config = match llm_config() {
        Ok(config) => config,
        Err(err) => return fail(&err),
    };
    let is_dmr = protocol == "dmr";
    let mut profile = if is_dmr {
        serde_json::json!({
            "provider": provider.or(Some("Docker Model Runner".to_string())),
            "protocol": protocol,
            "kind": protocol,
            "url": base_url,
            "model": model,
            "timeout_s": timeout,
            "data_egress": false,
            "retries": 2,
            "retry_backoff_ms": 300,
            "thinking": if no_thinking { "disabled" } else { "default" }
        })
    } else {
        serde_json::json!({
            "provider": provider,
            "protocol": protocol,
            "kind": protocol,
            "base_url": base_url,
            "model": model,
            "key_file": key_path.to_string_lossy(),
            "allow_host": allow_host,
            "timeout_s": timeout,
            "data_egress": egress,
            "input_cost_per_mtok": 0.0,
            "output_cost_per_mtok": 0.0,
            "retries": 2,
            "retry_backoff_ms": 300,
            "thinking": if no_thinking { "disabled" } else { "default" }
        })
    };
    if let Some(scope) = scope {
        profile["scope"] = Value::String(scope);
    }
    if profile["provider"].is_null() {
        if let Some(object) = profile.as_object_mut() {
            object.remove("provider");
        }
    }
    if let Err(err) = harnessos_llm_config::validate(name, &profile) {
        eprintln!("harnessctl: {err}");
        return ExitCode::from(2);
    }
    let mut profiles = llm_overlay_profiles(&config);
    match profiles.get_mut(name) {
        Some(existing) => {
            for (key, value) in profile.as_object().unwrap() {
                existing[key] = value.clone();
            }
        }
        None => {
            profiles.insert(name.to_string(), profile);
        }
    }
    if !is_dmr {
        if let Some(source) = key_file.as_ref() {
            let key = match fs::read_to_string(source) {
                Ok(key) => key,
                Err(err) => return fail(&format!("cannot read {source}: {err}")),
            };
            let material = if encrypted {
                let pass_file = env::var("HARNESSOS_LLM_PASSPHRASE_FILE")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| PathBuf::from("/run/harness/llm/passphrase"));
                match harnessos_secret::read_passphrase_file(&pass_file)
                    .and_then(|pass| harnessos_secret::encrypt(&pass, key.trim()))
                {
                    Ok(blob) => blob,
                    Err(err) => return fail(&format!("cannot encrypt key: {err}")),
                }
            } else {
                key.trim().to_string()
            };
            if let Some(parent) = key_path.parent() {
                let _ = fs::create_dir_all(parent);
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
            if let Err(err) = fs::write(&key_path, material) {
                return fail(&format!("cannot write {}: {err}", key_path.display()));
            }
            let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
        }
    }
    if let Err(err) = llm_write_overlay(&config, &profiles) {
        return fail(&err);
    }
    if use_it {
        let active_path = config["active_file"]
            .as_str()
            .unwrap_or("/var/lib/harness/llm-active");
        if let Some(parent) = Path::new(active_path).parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(err) = fs::write(active_path, format!("{name}\n")) {
            return fail(&format!("cannot write {active_path}: {err}"));
        }
    }
    let _ = llm_restart_gateway();
    println!(
        "llm: profile '{name}' added/updated (type={})",
        if is_dmr { "dmr" } else { "cloud" }
    );
    println!(
        "  base_url={base_url} model={model} allow_host={allow_host} egress={egress} thinking={}",
        if no_thinking { "disabled" } else { "default" }
    );
    if is_dmr {
        println!("  active: {}", if use_it { name } else { "unchanged" });
    } else {
        println!("  key_file={}", key_path.display());
        if egress {
            println!("  active: {}", if use_it { name } else { "unchanged" });
        } else {
            eprintln!(
                "harnessctl: warning: data_egress=false; add --egress to allow cloud requests"
            );
        }
        if key_file.is_none() {
            eprintln!(
                "harnessctl: warning: no --key-file; use `harnessctl llm set-key {name} <file>`"
            );
        }
    }
    println!("  test: harnessctl llm test {name}");
    ExitCode::SUCCESS
}

fn profile_configured(profile: &Value) -> bool {
    harnessos_llm_config::is_installed(profile, &harnessos_llm_config::local_model_path())
}

fn llm(args: &[String]) -> ExitCode {
    let config = match llm_config() {
        Ok(config) => config,
        Err(err) => return fail(&err),
    };
    let active = llm_active(&config);
    match args.first().map(String::as_str).unwrap_or("status") {
        "list" => {
            let show_all = args.iter().any(|arg| arg == "--all");
            if let Some(profiles) = config["profiles"].as_object() {
                for (name, profile) in profiles {
                    if !show_all && !profile_configured(profile) {
                        continue;
                    }
                    println!(
                        "{}{} ({}) {:<16} {:<8} {:<20} egress={}",
                        if name == &active { "* " } else { "  " },
                        name,
                        harnessos_llm_config::profile_type(profile),
                        profile["provider"].as_str().unwrap_or("-"),
                        harnessos_llm_config::protocol_of(profile).unwrap_or("?"),
                        profile["model"].as_str().unwrap_or("-"),
                        profile["data_egress"].as_bool().unwrap_or(false)
                    );
                }
            }
            println!(
                "thinking: {} (applies to local and cloud)",
                if config["thinking"].as_bool().unwrap_or(false) {
                    "on"
                } else {
                    "off"
                }
            );
            if !show_all {
                println!(
                    "(installed profiles only; --all also shows profiles without key/model/egress)"
                );
            }
            ExitCode::SUCCESS
        }
        "unlock" => {
            let dir = PathBuf::from("/run/harness/llm");
            if let Err(err) = fs::create_dir_all(&dir) {
                return fail(&format!("cannot create {}: {err}", dir.display()));
            }
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
            let mut pass = String::new();
            if let Err(err) = std::io::stdin().read_line(&mut pass) {
                return fail(&format!("cannot read passphrase: {err}"));
            }
            if pass.trim().is_empty() {
                eprintln!("harnessctl: empty passphrase");
                return ExitCode::from(2);
            }
            let target = dir.join("passphrase");
            if let Err(err) = fs::write(&target, pass.trim()) {
                return fail(&format!("cannot write {}: {err}", target.display()));
            }
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
            println!("llm: passphrase stored in {} (tmpfs)", target.display());
            ExitCode::SUCCESS
        }
        "lock" => {
            let _ = fs::remove_file("/run/harness/llm/passphrase");
            println!("llm: passphrase removed");
            ExitCode::SUCCESS
        }
        "test" => {
            let name = args.get(1).cloned().unwrap_or_else(|| active.clone());
            let listen = config["listen"].as_str().unwrap_or("127.0.0.1:8080");
            match http_get_timeout(listen, &format!("/test?profile={name}"), 180) {
                Ok(body) => println!("{body}"),
                Err(err) => return fail(&format!("gateway unavailable: {err}")),
            }
            ExitCode::SUCCESS
        }
        "usage" => {
            if let Some(body) = aggregate_agent_usage(&config) {
                println!("{body}");
                return ExitCode::SUCCESS;
            }
            let listen = config["listen"].as_str().unwrap_or("127.0.0.1:8080");
            match http_get(listen, "/usage") {
                Ok(body) => println!("{body}"),
                Err(err) => return fail(&format!("gateway unavailable: {err}")),
            }
            ExitCode::SUCCESS
        }
        "status" => {
            let listen = config["listen"].as_str().unwrap_or("127.0.0.1:8080");
            match http_get(listen, "/status").and_then(|body| {
                serde_json::from_str::<Value>(&body).map_err(|err| err.to_string())
            }) {
                Ok(status) => {
                    println!("llm: active profile: {active}");
                    println!(
                        "llm: model: {}",
                        status["active_model"].as_str().unwrap_or("-")
                    );
                    println!(
                        "llm: egress: {}  thinking: {}  key: {}",
                        status["active_egress"]
                            .as_bool()
                            .map(|value| value.to_string())
                            .unwrap_or_else(|| "?".to_string()),
                        status["active_thinking"].as_str().unwrap_or("default"),
                        status["active_key_present"]
                            .as_bool()
                            .map(|value| if value { "present" } else { "missing" })
                            .unwrap_or("n/a")
                    );
                    println!(
                        "llm: local fallback: {}  fallback profile: {}",
                        status["active_local"]
                            .as_bool()
                            .map(|value| if value { "active" } else { "available" })
                            .unwrap_or("?"),
                        status["fallback"].as_str().unwrap_or("-")
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    println!("llm: active profile: {active}");
                    println!("llm: gateway unavailable: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "use" => {
            let thinking_on = args.iter().any(|arg| arg == "--thinking");
            let thinking_off = args.iter().any(|arg| arg == "--no-thinking");
            if thinking_on && thinking_off {
                eprintln!("harnessctl: use either --thinking or --no-thinking");
                return ExitCode::from(2);
            }
            let requested = args
                .iter()
                .skip(1)
                .find(|arg| !arg.starts_with("--"))
                .cloned();
            let name = match requested {
                Some(name) => name,
                None if thinking_on || thinking_off => active.clone(),
                None => {
                    eprintln!("harnessctl: usage: harnessctl llm use <profile> [--thinking|--no-thinking]");
                    return ExitCode::from(2);
                }
            };
            if config["profiles"].get(&name).is_none() {
                eprintln!("harnessctl: unknown profile '{name}' (see llm list)");
                return ExitCode::from(2);
            }
            if !profile_configured(&config["profiles"][&name]) {
                eprintln!(
                    "harnessctl: profile '{name}' is not installed (model, key or egress missing)"
                );
                return ExitCode::from(2);
            }
            if harnessos_llm_config::profile_scope(&config["profiles"][&name]) != "os" {
                eprintln!(
                    "harnessctl: profile '{name}' is agent-scoped and cannot be the system model"
                );
                return ExitCode::from(2);
            }
            let path = config["active_file"]
                .as_str()
                .unwrap_or("/var/lib/harness/llm-active");
            if let Some(parent) = Path::new(path).parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(err) = fs::write(path, format!("{name}\n")) {
                return fail(&format!("cannot write {path}: {err}"));
            }
            if thinking_on || thinking_off {
                let enabled = thinking_on;
                let mut profiles = llm_overlay_profiles(&config);
                let value = Value::String(if enabled { "enabled" } else { "disabled" }.to_string());
                if let Some(entries) = config["profiles"].as_object() {
                    for (profile_name, profile) in entries {
                        if harnessos_llm_config::protocol_of(profile) == Some("openai") {
                            let mut copy = profile.clone();
                            copy["thinking"] = value.clone();
                            profiles.insert(profile_name.clone(), copy);
                        }
                    }
                }
                if let Err(err) = llm_write_overlay_with_thinking(&config, &profiles, Some(enabled))
                {
                    return fail(&err);
                }
                if let Err(err) = llm_restart_gateway() {
                    eprintln!("harnessctl: warning: llmgw restart failed: {err}");
                }
                println!(
                    "llm: thinking {} for all models; active profile -> {name}",
                    if enabled { "enabled" } else { "disabled" }
                );
            } else {
                println!("llm: active profile -> {name}");
            }
            ExitCode::SUCCESS
        }
        "enable-egress" | "disable-egress" => {
            let enabled = args[0] == "enable-egress";
            let Some(name) = args.get(1) else {
                eprintln!(
                    "harnessctl: usage: harnessctl llm {args0} <profile>",
                    args0 = args[0]
                );
                return ExitCode::from(2);
            };
            let config = config.clone();
            let Some(profile) = config["profiles"].get(name) else {
                eprintln!("harnessctl: unknown profile '{name}'");
                return ExitCode::from(2);
            };
            let mut override_profile = profile.clone();
            override_profile["data_egress"] = Value::Bool(enabled);
            let mut profiles = llm_overlay_profiles(&config);
            profiles.insert(name.clone(), override_profile);
            if let Err(err) = llm_write_overlay(&config, &profiles) {
                return fail(&err);
            }
            audit_privileged(
                if enabled {
                    "llm_egress_enabled"
                } else {
                    "llm_egress_disabled"
                },
                serde_json::json!({"profile": name}),
            );
            println!(
                "llm: data_egress={enabled} for {name}; restarting llmgw to reload the gateway config"
            );
            if let Err(err) = llm_restart_gateway() {
                eprintln!("harnessctl: warning: {err}; restart llmgw manually");
            }
            if enabled {
                if let Some(key_file) = config["profiles"][name]["key_file"].as_str() {
                    if !Path::new(key_file).is_file() {
                        eprintln!(
                            "harnessctl: warning: key file {key_file} missing; use `llm set-key {name} <file>`"
                        );
                    }
                }
            }
            ExitCode::SUCCESS
        }
        "reload" => match llm_restart_gateway() {
            Ok(()) => {
                println!("llm: llmgw restart requested (supervisor reloads /etc/llmgw.json)");
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        },
        "set-local-thinking" => {
            let Some(value) = args.get(1).map(String::as_str) else {
                eprintln!("harnessctl: usage: harnessctl llm set-local-thinking enabled|disabled");
                return ExitCode::from(2);
            };
            let enabled = match value {
                "enabled" | "on" | "true" | "1" => true,
                "disabled" | "off" | "false" | "0" => false,
                _ => {
                    eprintln!("harnessctl: thinking must be enabled|disabled");
                    return ExitCode::from(2);
                }
            };
            let profiles = llm_overlay_profiles(&config);
            if let Err(err) = llm_write_overlay_with_thinking(&config, &profiles, Some(enabled)) {
                return fail(&err);
            }
            if let Err(err) = llm_restart_gateway() {
                eprintln!("harnessctl: warning: {err}");
            }
            println!(
                "llm: local thinking {} (cloud profiles unchanged)",
                if enabled { "enabled" } else { "disabled" }
            );
            ExitCode::SUCCESS
        }
        "add-profile" => llm_add_profile(&args[1..]),
        "set-profile" => llm_set_profile(&args[1..]),
        "remove-profile" => {
            let Some(name) = args.get(1) else {
                eprintln!(
                    "harnessctl: usage: harnessctl llm remove-profile <profile> [--purge-key]"
                );
                return ExitCode::from(2);
            };
            if name == "local" {
                eprintln!("harnessctl: 'local' is reserved by the base config");
                return ExitCode::from(2);
            }
            let refs = only_profile_referenced_by(name);
            if !refs.is_empty() {
                eprintln!(
                    "harnessctl: profile '{name}' is referenced by {}; reassign them first (e.g. harnessctl agent model <id> <profile> / harnessctl session model <agent> <session> <profile>)",
                    refs.join(", ")
                );
                return ExitCode::from(2);
            }
            let config = config.clone();
            let mut profiles = llm_overlay_profiles(&config);
            let removed = profiles.remove(name);
            let removed = match removed {
                Some(removed) => removed,
                None if config["profiles"].get(name).is_some() => {
                    eprintln!(
                        "harnessctl: profile '{name}' is image-owned (base config); nothing to remove"
                    );
                    return ExitCode::from(2);
                }
                None => {
                    eprintln!("harnessctl: unknown profile '{name}'");
                    return ExitCode::from(2);
                }
            };
            if args.iter().any(|arg| arg == "--purge-key") {
                if let Some(key_file) = removed["key_file"].as_str() {
                    let _ = fs::remove_file(key_file);
                }
            }
            if let Err(err) = llm_write_overlay(&config, &profiles) {
                return fail(&err);
            }
            if llm_active(&config) == *name {
                let fallback = harnessos_llm_config::load(&llm_config_path())
                    .ok()
                    .and_then(|effective| {
                        effective.active_installed(&harnessos_llm_config::local_model_path())
                    })
                    .unwrap_or_else(|| "local".to_string());
                let path = config["active_file"]
                    .as_str()
                    .unwrap_or("/var/lib/harness/llm-active");
                if let Err(err) = fs::write(path, format!("{fallback}\n")) {
                    return fail(&format!("cannot write {path}: {err}"));
                }
            }
            let _ = llm_restart_gateway();
            println!("llm: profile '{name}' removed");
            ExitCode::SUCCESS
        }
        "set-key" => {
            let (Some(profile_name), Some(source)) = (args.get(1), args.get(2)) else {
                eprintln!("harnessctl: usage: harnessctl llm set-key <profile> <key-file>");
                return ExitCode::from(2);
            };
            let Some(profile) = config["profiles"].get(profile_name) else {
                eprintln!("harnessctl: unknown profile '{profile_name}'");
                return ExitCode::from(2);
            };
            let ephemeral = args.iter().any(|arg| arg == "--ephemeral");
            let encrypted = args.iter().any(|arg| arg == "--encrypted");
            let target = if ephemeral {
                let dir = env::var("HARNESSOS_LLM_KEY_DIR")
                    .unwrap_or_else(|_| "/run/harness/llm".to_string());
                PathBuf::from(dir).join(format!("{profile_name}.key"))
            } else {
                profile["key_file"]
                    .as_str()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| {
                        PathBuf::from(format!("/var/lib/harness/llm/{profile_name}.key"))
                    })
            };
            let key = match fs::read_to_string(source) {
                Ok(key) => key,
                Err(err) => return fail(&format!("cannot read {source}: {err}")),
            };
            let Some(parent) = target.parent() else {
                return fail("invalid key path");
            };
            if let Err(err) = fs::create_dir_all(parent) {
                return fail(&format!("cannot create {}: {err}", parent.display()));
            }
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            let material = if encrypted {
                let pass_file = env::var("HARNESSOS_LLM_PASSPHRASE_FILE")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| PathBuf::from("/run/harness/llm/passphrase"));
                match harnessos_secret::read_passphrase_file(&pass_file)
                    .and_then(|pass| harnessos_secret::encrypt(&pass, key.trim()))
                {
                    Ok(blob) => blob,
                    Err(err) => return fail(&format!("cannot encrypt key: {err}")),
                }
            } else {
                key.trim().to_string()
            };
            let temp = target.with_extension(format!("tmp-{}", std::process::id()));
            if let Err(err) = fs::write(&temp, &material) {
                return fail(&format!("cannot write {}: {err}", temp.display()));
            }
            let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600));
            if let Err(err) = fs::rename(&temp, &target) {
                let _ = fs::remove_file(&temp);
                return fail(&format!("cannot replace {}: {err}", target.display()));
            }
            let stored = target.to_string_lossy().to_string();
            if profile["key_file"].as_str() != Some(stored.as_str()) {
                let mut profiles = llm_overlay_profiles(&config);
                let mut override_profile = profile.clone();
                override_profile["key_file"] = Value::String(stored);
                profiles.insert(profile_name.clone(), override_profile);
                if let Err(err) = llm_write_overlay(&config, &profiles) {
                    return fail(&err);
                }
            }
            if let Ok(audit) =
                harnessos_audit::AuditLog::open(Path::new("/var/lib/harness/audit.jsonl"))
            {
                let _ = audit.append(
                    "llm",
                    "llm.key_set",
                    serde_json::json!({
                        "profile": profile_name,
                        "ephemeral": ephemeral,
                        "encrypted": encrypted,
                    }),
                );
            }
            if !ephemeral && !profile["data_egress"].as_bool().unwrap_or(false) {
                eprintln!("harnessctl: warning: data_egress=false; cloud profile is disabled until enabled (`harnessctl llm enable-egress {profile_name}`)");
            }
            println!(
                "llm: key for {profile_name} stored at {} ({})",
                target.display(),
                if ephemeral {
                    "ephemeral/tmpfs"
                } else {
                    "persistent"
                }
            );
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("harnessctl: unknown llm command '{other}' (list|status|use|set-key|enable-egress|disable-egress|reload)");
            ExitCode::from(2)
        }
    }
}

fn audit_event(args: &[String]) -> ExitCode {
    let kind = args.first().map(String::as_str).unwrap_or("note");
    let detail = args.get(1).cloned().unwrap_or_default();
    match harnessos_audit::AuditLog::open(Path::new("/var/lib/harness/audit.jsonl")) {
        Ok(audit) => match audit.append(
            "auth",
            kind,
            serde_json::json!({"actor": "root", "detail": detail}),
        ) {
            Ok(_) => ExitCode::SUCCESS,
            Err(err) => fail(&format!("audit append failed: {err}")),
        },
        Err(err) => fail(&format!("audit unavailable: {err}")),
    }
}

fn audit_privileged(kind: &str, detail: serde_json::Value) {
    if let Ok(audit) = harnessos_audit::AuditLog::open(Path::new("/var/lib/harness/audit.jsonl")) {
        let _ = audit.append("auth", kind, detail);
    }
}

fn remote(args: &[String]) -> ExitCode {
    let state = env::var("HARNESSOS_STATE_DIR").unwrap_or_else(|_| "/var/lib/harness".to_string());
    let state_dir = Path::new(&state).join("ssh");
    let key_path = state_dir.join("authorized_keys");
    let root_key = PathBuf::from("/root/.ssh/authorized_keys");
    let command = args.first().map(String::as_str).unwrap_or("status");

    match command {
        "status" => {
            let keys = fs::read_to_string(&key_path)
                .map(|text| {
                    text.lines()
                        .filter(|line| {
                            line.trim().starts_with("ssh-") || line.trim().starts_with("ecdsa-")
                        })
                        .count()
                })
                .unwrap_or(0);
            println!(
                "remote: authorized_keys: {keys} key(s) at {}",
                key_path.display()
            );
            println!("remote: password authentication: disabled (dropbear -s)");
            let host_keys = state_dir.join("dropbear");
            let host_key_present = host_keys.is_dir()
                && fs::read_dir(&host_keys)
                    .map(|mut entries| entries.next().is_some())
                    .unwrap_or(false);
            println!(
                "remote: host keys: {} ({})",
                if host_key_present {
                    "present"
                } else {
                    "generated on first sshd start"
                },
                host_keys.display()
            );
            if let Ok(status) = control_call("status") {
                if let Some(service) = status["services"]
                    .as_array()
                    .and_then(|services| services.iter().find(|service| service["name"] == "sshd"))
                {
                    println!(
                        "remote: sshd: {} (pid {})",
                        service["state"].as_str().unwrap_or("unknown"),
                        service["pid"]
                    );
                }
            }
            println!("remote: connect: ssh -p 2222 root@127.0.0.1 (QEMU hostfwd)");
            ExitCode::SUCCESS
        }
        "add-key" => {
            let rest = args[1..].join(" ");
            if rest.trim().is_empty() {
                eprintln!("harnessctl: usage: harnessctl remote add-key \"<ssh public key>\"");
                return ExitCode::from(2);
            }
            let material = if Path::new(rest.trim()).is_file() {
                match fs::read_to_string(rest.trim()) {
                    Ok(text) => text,
                    Err(err) => return fail(&format!("cannot read key file: {err}")),
                }
            } else {
                rest
            };
            let key = material.trim();
            if !(key.starts_with("ssh-") || key.starts_with("ecdsa-") || key.starts_with("sk-")) {
                eprintln!("harnessctl: that does not look like an SSH public key");
                return ExitCode::from(2);
            }
            if let Err(err) = fs::create_dir_all(&state_dir) {
                return fail(&format!("cannot create {}: {err}", state_dir.display()));
            }
            let _ = fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o700));
            let mut existing = fs::read_to_string(&key_path).unwrap_or_default();
            if !existing.lines().any(|line| line.trim() == key) {
                if !existing.is_empty() && !existing.ends_with('\n') {
                    existing.push('\n');
                }
                existing.push_str(key);
                existing.push('\n');
                if let Err(err) = fs::write(&key_path, existing) {
                    return fail(&format!("cannot write authorized_keys: {err}"));
                }
                let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
            }
            if let Ok(text) = fs::read_to_string(&key_path) {
                if let Some(parent) = root_key.parent() {
                    let _ = fs::create_dir_all(parent);
                    let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
                }
                let _ = fs::write(&root_key, text);
                let _ = fs::set_permissions(&root_key, fs::Permissions::from_mode(0o600));
            }
            audit_privileged(
                "ssh_key_added",
                serde_json::json!({"keys_file": key_path.display().to_string()}),
            );
            println!("remote: key added ({})", key_path.display());
            ExitCode::SUCCESS
        }
        "clear" => {
            let _ = fs::remove_file(&key_path);
            let _ = fs::remove_file(&root_key);
            audit_privileged("ssh_keys_cleared", serde_json::json!({}));
            println!("remote: authorized keys cleared");
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("harnessctl: unknown remote command '{other}' (status|add-key|clear)");
            ExitCode::from(2)
        }
    }
}

fn replay(session: &str) -> ExitCode {
    let path = env::var("HARNESSOS_AUDIT_LOG").unwrap_or_else(|_| DEFAULT_AUDIT.to_string());
    match harnessos_audit::verify(std::path::Path::new(&path)) {
        Ok(report) if !report.ok => {
            eprintln!(
                "harnessctl: warning: audit chain is broken: {}",
                report.error.unwrap_or_default()
            );
        }
        Ok(_) => {}
        Err(err) => {
            eprintln!("harnessctl: {err}");
            return ExitCode::FAILURE;
        }
    }
    match harnessos_audit::read_events(std::path::Path::new(&path)) {
        Ok(events) => {
            let timeline: Vec<&Value> = events
                .iter()
                .filter(|event| event["session"] == session)
                .collect();
            if timeline.is_empty() {
                eprintln!("harnessctl: no events for session '{session}'");
                return ExitCode::FAILURE;
            }
            for event in &timeline {
                print_event(event);
            }
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn print_event(event: &Value) {
    println!(
        "#{:<4} {:<16} {:<14} {}",
        event["seq"],
        event["type"].as_str().unwrap_or("?"),
        event["session"].as_str().unwrap_or("?"),
        compact(&event["detail"])
    );
}

fn compact(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() > 160 {
        format!("{}…", text.chars().take(160).collect::<String>())
    } else {
        text
    }
}

fn parse_limit(args: &[String]) -> Option<usize> {
    let position = args.iter().position(|argument| argument == "--limit")?;
    args.get(position + 1).and_then(|value| value.parse().ok())
}

fn agent_call_timeout(method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
    let socket = env::var("HARNESSOS_AGENT_SOCKET").unwrap_or_else(|_| DEFAULT_AGENT.to_string());
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let response = rpc(&socket, &request, timeout)?;
    if let Some(error) = response.get("error") {
        return Err(format!("agentd error: {error}"));
    }
    Ok(response["result"].clone())
}

fn jobs_command(args: &[String]) -> ExitCode {
    let command = args.first().map(String::as_str).unwrap_or("list");
    let (tool, tool_args) = match command {
        "list" => ("job_list", json!({})),
        "kill" => {
            let Some(id) = args.get(1) else {
                eprintln!("harnessctl: usage: jobs kill <job-id>");
                return ExitCode::from(2);
            };
            ("job_kill", json!({ "job_id": id }))
        }
        other => {
            eprintln!("harnessctl: unknown jobs command '{other}' (list|kill)");
            return ExitCode::from(2);
        }
    };
    match toold_call(
        "tools/call",
        json!({ "name": tool, "arguments": tool_args }),
    ) {
        Ok(value) => {
            if let Some(text) = value["content"][0]["text"].as_str() {
                println!("{text}");
            } else {
                println!("{value}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn toold_call(method: &str, params: Value) -> Result<Value, String> {
    let socket = env::var("HARNESSOS_TOOLD_SOCKET").unwrap_or_else(|_| DEFAULT_TOOLD.to_string());
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let response = rpc(&socket, &request, Duration::from_secs(30))?;
    if let Some(error) = response.get("error") {
        return Err(format!("toold error: {error}"));
    }
    Ok(response["result"].clone())
}

/// Streaming ask: prints progress to stderr and the final answer to stdout.
fn stream_ask(text: &str) -> ExitCode {
    let session = match ensure_cli_session(None) {
        Ok(value) => value,
        Err(err) => return fail(&err),
    };
    let socket = env::var("HARNESSOS_AGENT_SOCKET").unwrap_or_else(|_| DEFAULT_AGENT.to_string());
    let stream = match UnixStream::connect(&socket) {
        Ok(stream) => stream,
        Err(err) => {
            eprintln!("harnessctl: cannot connect to {socket}: {err}");
            return ExitCode::from(2);
        }
    };
    let _ = stream.set_read_timeout(Some(AGENT_TIMEOUT));
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(err) => return fail(&format!("socket clone failed: {err}")),
    };
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "chat_stream",
        "params": {
            "message": text,
            "session": session["session"],
            "model": session["profile"],
            "model_source": session["source"],
        },
    });
    if let Err(err) = writer.write_all(format!("{request}\n").as_bytes()) {
        return fail(&format!("write failed: {err}"));
    }
    let _ = writer.flush();

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut streamed_tokens = false;
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => {
                eprintln!("harnessctl: stream ended without a final event");
                return ExitCode::FAILURE;
            }
            Ok(_) => {}
            Err(err) => return fail(&format!("stream read failed: {err}")),
        }
        let Ok(event) = serde_json::from_str::<Value>(line.trim()) else {
            return fail(&format!("invalid stream event: {}", line.trim()));
        };
        match event["event"].as_str().unwrap_or("") {
            "start" => {
                if let Some(session) = event["session"].as_str() {
                    eprintln!("session: {session}");
                }
            }
            "token" => {
                print!("{}", event["text"].as_str().unwrap_or(""));
                let _ = std::io::stdout().flush();
                streamed_tokens = true;
            }
            "step" => eprintln!("[step {}]", event["step"].as_u64().unwrap_or(0)),
            "tool" => eprintln!(
                "[tool {} {}]",
                event["name"].as_str().unwrap_or("?"),
                event["arguments"]
            ),
            "tool_result" => eprintln!(
                "[tool result ok={} {}]",
                event["ok"].as_bool().unwrap_or(false),
                event["observation"].as_str().unwrap_or("")
            ),
            "final" => {
                if streamed_tokens {
                    println!();
                } else {
                    println!("{}", event["answer"].as_str().unwrap_or(""));
                }
                return ExitCode::SUCCESS;
            }
            "approval_required" => {
                eprintln!(
                    "approval required: {} (use harnessctl chat)",
                    event["question"].as_str().unwrap_or("")
                );
                return ExitCode::from(3);
            }
            "error" => {
                eprintln!(
                    "agent error: {}",
                    event["message"].as_str().unwrap_or("unknown")
                );
                return ExitCode::FAILURE;
            }
            other => eprintln!("[stream event {other}]"),
        }
    }
}

fn agent_call(method: &str, params: Value) -> Result<Value, String> {
    let socket = env::var("HARNESSOS_AGENT_SOCKET").unwrap_or_else(|_| DEFAULT_AGENT.to_string());
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let response = rpc(&socket, &request, AGENT_TIMEOUT)?;
    if let Some(error) = response.get("error") {
        return Err(format!("agentd error: {error}"));
    }
    Ok(response["result"].clone())
}

fn rpc(socket: &str, request: &Value, timeout: Duration) -> Result<Value, String> {
    rpc_with_timeout(socket, request, Some(timeout))
}

fn rpc_indefinite(socket: &str, request: &Value) -> Result<Value, String> {
    rpc_with_timeout(socket, request, None)
}

fn rpc_with_timeout(
    socket: &str,
    request: &Value,
    timeout: Option<Duration>,
) -> Result<Value, String> {
    let stream =
        UnixStream::connect(socket).map_err(|err| format!("cannot connect to {socket}: {err}"))?;
    if let Some(timeout) = timeout {
        let _ = stream.set_read_timeout(Some(timeout));
    }
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut writer = stream
        .try_clone()
        .map_err(|err| format!("socket clone failed: {err}"))?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write failed: {err}"))?;
    writer.flush().ok();

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read failed: {err}"))?;
    if line.trim().is_empty() {
        return Err("empty response".to_string());
    }
    serde_json::from_str(line.trim()).map_err(|err| format!("invalid json response: {err}"))
}

fn fail(message: &str) -> ExitCode {
    eprintln!("harnessctl: {message}");
    ExitCode::FAILURE
}

/// Print one line and ignore a closed stdout, so piping into `head` does not
/// panic with `Broken pipe` halfway through a listing.
fn say_line(text: impl std::fmt::Display) {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{text}");
}

const DEFAULT_CHECKPOINT_DIR: &str = "/var/lib/harness/checkpoints";
const DEFAULT_WORK_DIR: &str = "/work";
const CHECKPOINT_MAX_FILES: usize = 50_000;
const CHECKPOINT_MAX_BYTES: u64 = 1 << 30;

/// `harnessctl checkpoint [create [--name NAME] | list | restore NAME --force]`.
/// Checkpoints are plain directory copies of /work under the state partition.
/// `harnessctl trace <session>` — render local OTel-style spans for a session.
fn trace_command(args: &[String]) -> ExitCode {
    let as_json = args.iter().any(|argument| argument == "--json");
    let agent_mode = args.first().map(String::as_str) == Some("--agent");
    let Some(label) = args.get(if agent_mode { 1 } else { 0 }) else {
        eprintln!("harnessctl: usage: trace <session> | trace --agent <id>");
        return ExitCode::from(2);
    };
    let trace_id = harnessos_observability::trace_id_for_agent(label);
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(path) = env::var("HARNESS_OTEL_LOG") {
        files.push(PathBuf::from(path));
    }
    if let Ok(entries) = std::fs::read_dir("/var/lib/harness/agents") {
        for entry in entries.flatten() {
            let path = entry.path().join("otel.jsonl");
            if path.is_file() {
                files.push(path);
            }
        }
    }
    for fallback in [
        PathBuf::from("/var/lib/harness/otel-lifecycle.jsonl"),
        PathBuf::from("/var/log/harness/otel.jsonl"),
    ] {
        if fallback.is_file() {
            files.push(fallback);
        }
    }
    files.sort();
    files.dedup();

    #[derive(Clone)]
    struct Span {
        span_id: String,
        parent: Option<String>,
        name: String,
        start: u128,
        duration: u128,
        attrs: Value,
    }
    let mut spans: Vec<Span> = Vec::new();
    let mut raw_spans: Vec<Value> = Vec::new();
    for path in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if agent_mode {
                if value["trace_id"].as_str() != Some(trace_id.as_str()) {
                    continue;
                }
            } else {
                let conversation = value["attributes"]["gen_ai.conversation.id"].as_str();
                let session = value["attributes"]["harness.session"].as_str();
                if conversation != Some(label) && session != Some(label) {
                    continue;
                }
            }
            let Some(span_id) = value["span_id"].as_str() else {
                continue;
            };
            raw_spans.push(value.clone());
            spans.push(Span {
                span_id: span_id.to_string(),
                parent: value["parent_span_id"].as_str().map(ToString::to_string),
                name: value["name"].as_str().unwrap_or("?").to_string(),
                start: value["start_unix_nano"].as_u64().unwrap_or(0) as u128,
                duration: value["duration_ns"].as_u64().unwrap_or(0) as u128,
                attrs: value["attributes"].clone(),
            });
        }
    }
    if spans.is_empty() {
        if agent_mode {
            eprintln!("trace: no spans for {label} (trace {trace_id})");
        } else {
            eprintln!("trace: no spans for session {label}");
        }
        return ExitCode::FAILURE;
    }
    if as_json {
        let mut payload = json!({
            "label": label,
            "spans": raw_spans
        });
        if agent_mode {
            payload["trace_id"] = json!(trace_id);
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
        );
        return ExitCode::SUCCESS;
    }
    spans.sort_by_key(|span| span.start);
    let by_id: std::collections::HashMap<String, Span> = spans
        .iter()
        .cloned()
        .map(|span| (span.span_id.clone(), span))
        .collect();
    if agent_mode {
        println!("trace {trace_id}  agent={label}");
    } else {
        println!("trace session={label}");
    }
    fn print_span(
        span: &Span,
        by_id: &std::collections::HashMap<String, Span>,
        depth: usize,
        out: &mut Vec<String>,
    ) {
        let indent = "  ".repeat(depth);
        let ms = span.duration as f64 / 1_000_000.0;
        let mut detail = String::new();
        if let Some(model) = span.attrs["gen_ai.request.model"].as_str() {
            detail.push_str(&format!(" model={model}"));
        }
        if let Some(tokens) = span.attrs["gen_ai.usage.input_tokens"].as_u64() {
            detail.push_str(&format!(
                " tokens={}/{}",
                tokens,
                span.attrs["gen_ai.usage.output_tokens"]
                    .as_u64()
                    .unwrap_or(0)
            ));
        }
        if let Some(tool) = span.attrs["harness.tool.name"].as_str() {
            detail.push_str(&format!(" tool={tool}"));
        }
        out.push(format!("{indent}{} ({ms:.2} ms){detail}", span.name));
        let mut children: Vec<&Span> = by_id
            .values()
            .filter(|child| child.parent.as_deref() == Some(span.span_id.as_str()))
            .collect();
        children.sort_by_key(|child| child.start);
        for child in children {
            print_span(child, by_id, depth + 1, out);
        }
    }
    let roots: Vec<&Span> = spans
        .iter()
        .filter(|span| {
            span.parent
                .as_deref()
                .map(|parent| !by_id.contains_key(parent))
                .unwrap_or(true)
        })
        .collect();
    let mut out = Vec::new();
    for root in roots {
        print_span(root, &by_id, 0, &mut out);
    }
    for line in out {
        println!("{line}");
    }
    ExitCode::SUCCESS
}

/// `harnessctl transcript <session> [--json]` — inspect the append-only
/// model-visible session log. `harnessctl transcript --list` lists sessions.
fn transcript_command(args: &[String]) -> ExitCode {
    let root = PathBuf::from(
        env::var("HARNESSOS_TRANSCRIPT_DIR")
            .unwrap_or_else(|_| "/var/lib/harness/agents/a-assistant/transcripts".to_string()),
    );
    if args.first().map(String::as_str) == Some("--list") {
        match std::fs::read_dir(&root) {
            Ok(entries) => {
                let mut names: Vec<String> = entries
                    .filter_map(|entry| entry.ok())
                    .filter_map(|entry| {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        name.strip_suffix(".jsonl").map(str::to_string)
                    })
                    .collect();
                names.sort();
                for name in names {
                    say_line(name);
                }
                return ExitCode::SUCCESS;
            }
            Err(err) => return fail(&format!("transcript list: {err}")),
        }
    }
    let Some(session) = args.first() else {
        eprintln!("harnessctl: usage: transcript <session> [--json] | transcript --list");
        return ExitCode::from(2);
    };
    let raw = args.iter().any(|argument| argument == "--json");
    let path = root.join(format!("{session}.jsonl"));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => return fail(&format!("transcript {}: {err}", path.display())),
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if raw {
            say_line(line);
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(event) => say_line(format!(
                "{:>5} {:16} {}",
                event["seq"].as_u64().unwrap_or(0),
                event["type"].as_str().unwrap_or("?"),
                event["data"]
            )),
            Err(err) => eprintln!("transcript: invalid line: {err}"),
        }
    }
    ExitCode::SUCCESS
}

fn schedule_ctl_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("harnessctl: usage: schedule list|status|run-now [prompt]");
        return ExitCode::from(2);
    };
    match command {
        "list" | "status" => match control_call("schedule.list") {
            Ok(value) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                );
                ExitCode::SUCCESS
            }
            Err(err) => fail(&err),
        },
        "run-now" => {
            let Some(prompt) = args.get(1) else {
                eprintln!("harnessctl: schedule run-now <prompt>");
                return ExitCode::from(2);
            };
            match control_call_params("schedule.run-now", json!({"prompt": prompt})) {
                Ok(value) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&err),
            }
        }
        other => {
            eprintln!("harnessctl: unknown schedule action '{other}'");
            ExitCode::from(2)
        }
    }
}

fn runtime_command(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("status") {
        eprintln!("harnessctl: usage: runtime status");
        return ExitCode::from(2);
    }
    match control_call("runtime.status") {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn storage_command(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!(
            "harnessctl: usage: storage status|list|checkpoint|restore|cleanup [--name NAME | --keep N]"
        );
        return ExitCode::from(2);
    };
    let method = format!("storage.{command}");
    let mut params = serde_json::Map::new();
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--name" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("harnessctl: storage checkpoint --name requires a value");
                    return ExitCode::from(2);
                };
                params.insert("name".to_string(), json!(value));
            }
            "--keep" => {
                index += 1;
                let Some(value) = args.get(index).and_then(|v| v.parse::<u64>().ok()) else {
                    eprintln!("harnessctl: storage cleanup --keep requires a number");
                    return ExitCode::from(2);
                };
                params.insert("keep".to_string(), json!(value));
            }
            other if !other.starts_with("--") && command == "restore" => {
                params.insert("name".to_string(), json!(other));
            }
            other => {
                eprintln!("harnessctl: unknown storage option '{other}'");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }
    match control_call_params_timeout(&method, Value::Object(params), Duration::from_secs(600)) {
        Ok(result) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&result).unwrap_or_else(|_| result.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn checkpoint_command(args: &[String]) -> ExitCode {
    let work = PathBuf::from(
        env::var("HARNESSOS_WORK_DIR").unwrap_or_else(|_| DEFAULT_WORK_DIR.to_string()),
    );
    let root = PathBuf::from(
        env::var("HARNESSOS_CHECKPOINT_DIR").unwrap_or_else(|_| DEFAULT_CHECKPOINT_DIR.to_string()),
    );
    match args.first().map(String::as_str).unwrap_or("create") {
        "create" | "snapshot" => {
            let mut name = format!(
                "checkpoint-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0)
            );
            let mut index = 1;
            while index < args.len() {
                if args[index] == "--name" {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        eprintln!("harnessctl: checkpoint --name requires a value");
                        return ExitCode::from(2);
                    };
                    name = value.clone();
                } else {
                    eprintln!("harnessctl: unknown checkpoint option '{}'", args[index]);
                    return ExitCode::from(2);
                }
                index += 1;
            }
            match create_checkpoint(&work, &root, &name) {
                Ok(path) => {
                    println!("checkpoint: {} -> {}", work.display(), path.display());
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&format!("checkpoint: {err}")),
            }
        }
        "list" => match list_checkpoints(&root) {
            Ok(names) => {
                for name in names {
                    println!("{name}");
                }
                ExitCode::SUCCESS
            }
            Err(err) => fail(&format!("checkpoint list: {err}")),
        },
        "restore" => {
            let Some(name) = args.get(1) else {
                eprintln!("harnessctl: checkpoint restore <name> --force");
                return ExitCode::from(2);
            };
            if !args[2..].iter().any(|argument| argument == "--force") {
                eprintln!("harnessctl: refusing to overwrite {work:?} without --force");
                return ExitCode::from(2);
            }
            match restore_checkpoint(&work, &root, name) {
                Ok(()) => {
                    println!("checkpoint restored: {name} -> {}", work.display());
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&format!("checkpoint restore: {err}")),
            }
        }
        other => {
            eprintln!("harnessctl: unknown checkpoint command '{other}'");
            ExitCode::from(2)
        }
    }
}

fn validate_checkpoint_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || !name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
    {
        return Err(format!("invalid checkpoint name '{name}'"));
    }
    Ok(())
}

fn create_checkpoint(work: &Path, root: &Path, name: &str) -> Result<PathBuf, String> {
    validate_checkpoint_name(name)?;
    if !work.is_dir() {
        return Err(format!("work directory {} does not exist", work.display()));
    }
    std::fs::create_dir_all(root)
        .map_err(|err| format!("cannot create {}: {err}", root.display()))?;
    let dest = root.join(name);
    if dest.exists() {
        return Err(format!("checkpoint {} already exists", dest.display()));
    }
    let tmp = root.join(format!(".{name}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|err| err.to_string())?;
    copy_tree(work, &tmp.join("work"), 0, 0, false)?;
    let meta = json!({
        "name": name,
        "created_at_ms": SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0),
        "source": work.display().to_string(),
    });
    std::fs::write(tmp.join("meta.json"), format!("{meta}\n"))
        .map_err(|err| format!("write meta: {err}"))?;
    std::fs::rename(&tmp, &dest).map_err(|err| format!("publish {}: {err}", dest.display()))?;
    Ok(dest)
}

fn list_checkpoints(root: &Path) -> Result<Vec<String>, String> {
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root).map_err(|err| format!("read {}: {err}", root.display()))? {
        let entry = entry.map_err(|err| err.to_string())?;
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

fn restore_checkpoint(work: &Path, root: &Path, name: &str) -> Result<(), String> {
    validate_checkpoint_name(name)?;
    let source = root.join(name).join("work");
    if !source.is_dir() {
        return Err(format!("checkpoint {name} has no work tree"));
    }
    std::fs::create_dir_all(work).map_err(|err| err.to_string())?;
    copy_tree(&source, work, 0, 0, true)
}

fn copy_tree(
    source: &Path,
    dest: &Path,
    files: usize,
    bytes: u64,
    make_writable: bool,
) -> Result<(), String> {
    let mut files = files;
    let mut bytes = bytes;
    copy_tree_inner(source, dest, &mut files, &mut bytes, make_writable)
}

fn copy_tree_inner(
    source: &Path,
    dest: &Path,
    files: &mut usize,
    bytes: &mut u64,
    make_writable: bool,
) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|err| format!("create {}: {err}", dest.display()))?;
    for entry in
        std::fs::read_dir(source).map_err(|err| format!("read {}: {err}", source.display()))?
    {
        let entry = entry.map_err(|err| err.to_string())?;
        let file_type = entry.file_type().map_err(|err| err.to_string())?;
        let target = dest.join(entry.file_name());
        if file_type.is_symlink() {
            // Do not follow or restore symlinks: a checkpoint must not create
            // links outside the work tree.
            continue;
        }
        if file_type.is_dir() {
            std::fs::create_dir_all(&target).map_err(|err| err.to_string())?;
            copy_tree_inner(&entry.path(), &target, files, bytes, make_writable)?;
        } else if file_type.is_file() {
            *files += 1;
            let size = entry.metadata().map_err(|err| err.to_string())?.len();
            *bytes = bytes.saturating_add(size);
            if *files > CHECKPOINT_MAX_FILES || *bytes > CHECKPOINT_MAX_BYTES {
                return Err("checkpoint exceeds file/size limits".to_string());
            }
            // Root may lack a usable DAC override over another sandbox uid, so
            // replace the inode and make the restored file writable by the
            // shared workspace uid.
            if target.exists() {
                std::fs::remove_file(&target)
                    .map_err(|err| format!("remove {}: {err}", target.display()))?;
            }
            let data = std::fs::read(entry.path())
                .map_err(|err| format!("read {}: {err}", entry.path().display()))?;
            std::fs::write(&target, data)
                .map_err(|err| format!("write {}: {err}", target.display()))?;
            if make_writable {
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o666))
                    .map_err(|err| format!("chmod {}: {err}", target.display()))?;
            }
        }
    }
    Ok(())
}

fn print_help() {
    println!("harnessctl {VERSION} — HarnessOS control CLI");
    println!();
    println!("usage: harnessctl <command>");
    println!("       harnessctl help [command]");
    println!();
    println!("  Команды запускаются как `harnessctl <command>`; подписи групп ниже");
    println!("  (harnessd:, agentd:, audit:, toold:, misc:) — это разделы, а не команды.");
    println!();
    println!("HarnessOS console:");
    println!("  help [command]        this help / details for one command");
    println!("  harnessctl <command>  control CLI (sections below)");
    println!("  toold <command>       tool registry: list | install <pkg> | update <pkg> | rollback <name> | remove <name>");
    println!("  harnessd --check      validate /etc/harness.toml (supervisor)");
    println!("  agentd --check        validate config + sessions DB (agent)");
    println!("  poweroff -f           shut down the guest");
    println!();
    println!("harnessd:");
    println!("  status                services, model, uptime, running count");
    println!("  health                aggregated health (harnessd/agentd/toold/llm)");
    println!("  metrics               Prometheus text metrics");
    println!("  stop                  kill switch: stop llama-server, agentd, toold");
    println!("  start                 start the stopped services again");
    println!();
    println!("agent (registry):");
    println!("  agent list            registered ACBs (assistant/worker)");
    println!("  agent catalog         installed manifest catalog");
    println!("  agent template [--out FILE]   manifest template (zero digest)");
    println!("  agent new <name> --goal TEXT  write a draft manifest from flags");
    println!("  agent validate <file>         digest, caps, admissibility");
    println!("  agent create <file>           sign locally (T3) and install");
    println!("  agent promote <id> --exposure user|ipc|none");
    println!("  agent tools                   tool catalog + effective approval");
    println!("  agent pin <id> <tool...>      pin tools always visible to the model (per-agent)");
    println!("  agent pin <id> --clear        clear per-agent pinned list (use global default)");
    println!("  agent grants [parent] [--revoke parent [digest]]  spawn grants");
    println!("  agent remove <id>             stop and delete a local agent");
    println!("  agent install <file>  verify signature and install manifest");
    println!("  agent use <id>        switch default user agent (persisted)");
    println!("  agent spawn [name]    run an installed agent top-level (no parent)");
    println!("  agent inspect <id>    ACB JSON: state/cgroup/pid/caps/resources");
    println!("  agent ui <id>         installed A2UI/MCP Apps interface contract");
    println!("  agent call <id> \"<task>\"  send a task to a worker over IPC");
    println!("  agent freeze|resume <id>   pause/resume cgroup");
    println!("  agent stop|restart <id>    stop / restart with a new generation");
    println!();
    println!("manifest (offline signer):");
    println!("  manifest keygen [--seed HEX] [--out FILE]  Ed25519 public key from seed");
    println!("  manifest sign <manifest.json> --seed HEX [--out PATH]");
    println!("  manifest verify <manifest.json> [--pubkey HEX]");
    println!();
    println!("packages (signed agent/tool/runtime):");
    println!("  pkg list|search <q>|show <name>    catalog and installed packages");
    println!("  pkg verify <kind> <path>           offline trust-store verification");
    println!("  pkg sign <kind> <path> --key-id ID --seed HEX  write detached signature");
    println!("  pkg pubkey --seed HEX              public key for a signing seed");
    println!("  pkg install|update <path|name>     verify and install agent/tool/runtime");
    println!("  pkg remove|rollback <name> [--kind agent|tool|runtime]");
    println!("  trust status|list                  trust roots, kinds and revocations");
    println!("  trust add <key_id> --pubkey HEX|--file PATH");
    println!("  trust rotate <old> <new> --pubkey HEX|--file PATH [--revoke-old]");
    println!("  trust revoke|unrevoke <key_id>");
    println!();
    println!("agentd:");
    println!("  agent-status          agent pid, sessions, pending approvals");
    println!("  approvals             list pending tool approvals (session, tool, digest)");
    println!("  approve <session> [--deny] [--digest D] [--for-session] [--yes]");
    println!("                        approve/deny pending call; --for-session grants 24h");
    println!("  grants [session]      list active session grants (allow for session)");
    println!("  grants revoke <session> [tool]  revoke one grant or the whole session");
    println!(
        "  ask [--stream] \"<question>\"  one-shot ReAct request (stream: progress on stderr)"
    );
    println!("  run [--json] [--session-id ID] \"<task>\"  one-shot headless task");
    println!("  chat                  interactive chat (approves tools on request)");
    println!("  eval [--limit N]      run the built-in evaluation suite");
    println!();
    println!("audit:");
    println!("  logs [--verify] [--tail N] [--rotate]  show/verify/rotate audit log");
    println!("  replay <session>      print the recorded timeline of a session");
    println!("  trace <session>       render local OTel spans for a session");
    println!("  trace --agent <id>    render lifecycle spans for an agent");
    println!("  trace <session> --json  raw span array");
    println!();
    println!("toold:");
    println!("  tools                 list registered tools");
    println!("  tool-call <name> ['<json>']  call a tool directly (debug)");
    println!();
    println!("Первый запуск:");
    println!(
        "  tutorial              краткий гид и проверка health
  doctor                health + active LLM profile + fallback/key checks"
    );
    println!("  slot status|a|b       A/B-слот в grubenv (гость)");
    println!("  model list|use NAME   локальные/облачные модели и default");
    println!();
    println!("LLM gateway:");
    println!("  llm list [--all]      installed profiles (--all includes unconfigured)");
    println!("  llm status            active profile + gateway status");
    println!("  llm usage             tokens and cost by profile");
    println!("  llm test [profile]    real upstream probe (local/cloud)");
    println!("  llm unlock            read passphrase from stdin into /run (tmpfs)");
    println!("  llm use <profile> [--thinking|--no-thinking]  switch and set thinking");
    println!("  llm add-profile <name> --protocol P --provider LABEL --base-url URL --model M [--key-file F] [--egress] [--use]");
    println!("  llm set-profile <name> [--provider L] [--protocol P] [--base-url URL] [--model M] [--timeout S] [--retries N] [--thinking default|enabled|disabled] [--egress|--no-egress]");
    println!("  llm remove-profile <name> [--purge-key]  delete a user profile");
    println!("  llm set-key <profile> <file>  store a cloud API key (0600)");
    println!("  llm enable-egress <profile>  allow cloud data egress + restart gateway");
    println!("  llm reload                   restart llmgw after config edits");
    println!();
    println!("remote (SSH):");
    println!("  remote status         sshd state, authorized keys, host keys");
    println!("  remote add-key <key>  authorize an SSH public key (key-only login)");
    println!("  remote clear          remove all authorized keys");
    println!();
    println!("misc:");
    println!("  version               print harnessctl version");
    println!("  help [command]        this help");
    println!();
    println!("environment:");
    println!("  HARNESSOS_SOCKET        harnessd control socket ({DEFAULT_CONTROL})");
    println!("  HARNESSOS_AGENT_SOCKET  agentd socket ({DEFAULT_AGENT})");
    println!("  HARNESSOS_TOOLD_SOCKET  toold socket ({DEFAULT_TOOLD})");
    println!("  HARNESSOS_AUDIT_LOG     audit log ({DEFAULT_AUDIT})");
}

fn print_topic_help(topic: &str) {
    match topic {
        "help" | "--help" | "-h" => print_help(),
        "status" => {
            println!("harnessctl status");
            println!("  Запрашивает состояние у harnessd: сервисы, модель, uptime, running.");
            println!("  Сокет: $HARNESSOS_SOCKET (по умолчанию {DEFAULT_CONTROL}).");
        }
        "health" => {
            println!("harnessctl health");
            println!("  Агрегированный health: harnessd, llm, agentd, toold.");
            println!("  overall: ok → exit 0; degraded → exit 1.");
        }
        "metrics" => {
            println!("harnessctl metrics");
            println!("  Prometheus-текст: harnessos_up, services, llm_ready, sessions,");
            println!("  pending approvals, tools, audit events/chain/bytes.");
        }
        "stop" | "start" => {
            println!("harnessctl {topic}");
            println!("  stop — kill switch: останавливает llama-server, agentd и toold,");
            println!("         но harnessd остаётся жив (running: 0).");
            println!("  start — поднимает сервисы обратно (running: 3).");
            println!("  Обратимо; после stop можно снова start.");
        }
        "memory" => {
            println!("harnessctl memory list [agent] [--scope S] [--q TEXT] [--limit N]");
            println!("  Список ячеек иерархической памяти агента (PLAN-MEMORY, P1) + статистика.");
            println!("harnessctl memory show [agent] <cell-id>");
            println!("  Полная ячейка памяти и ссылки на неё.");
            println!("harnessctl memory evict [agent] [scope] [keep]");
            println!(
                "  Вытеснить самые низкоприоритетные ячейки scope до keep (audit memory.evict)."
            );
            println!("harnessctl memory stats [agent]");
            println!("  Счётчики ячеек по типам/областям и артефактов.");
        }
        "agent" => {
            println!("harnessctl agent list|inspect|freeze|resume|stop|restart [id]");
            println!("  Registry ACB (P1): assistant is the only managed agent.");
            println!(
                "  freeze/resume use cgroup.freeze; stop/restart use cgroup.kill + new generation."
            );
            println!("  agent model <id> [<profile>|default] — модель по умолчанию для новых чатов агента;");
            println!("  session create [--agent ID] [--session ID] — создать сессию с моделью по умолчанию;");
            println!(
                "  session model <agent> <session> <profile> — выбрать модель для одной сессии;"
            );
            println!("  без неё агент использует системный активный профиль (llm-active).");
        }
        "agent-status" => {
            println!("harnessctl agent-status");
            println!("  Состояние agentd: pid, модель, сессии, pending approvals, инструменты.");
            println!("  Сокет: $HARNESSOS_AGENT_SOCKET (по умолчанию {DEFAULT_AGENT}).");
        }
        "ask" => {
            println!("harnessctl ask [--stream] \"<question>\"");
            println!("  Один ReAct-запрос к агенту. Печатает финальный ответ,");
            println!("  id сессии — в stderr (для replay).");
            println!("  --stream: прогресс (start/step/tool/tool_result) в stderr,");
            println!("  ответ — в stdout; завершается final-событием.");
            println!("  Если нужен approval, завершается с кодом 3; интерактивно — chat.");
            println!("  Может быть медленным под QEMU TCG.");
        }
        "approvals" | "approve" => {
            println!("harnessctl approvals");
            println!("  Список pending approvals: session, tool, path, state_digest.");
            println!("harnessctl approve <session> [--deny] [--digest D] [--for-session] [--yes]");
            println!("  Подтверждает/отклоняет конкретный pending approval через harnessd");
            println!("  (agent.approve). --for-session разрешает инструмент для сессии (24 ч).");
            println!("  Без --yes спрашивает подтверждение; digest по умолчанию");
            println!("  берётся из pending-файла и проверяется agentd.");
            println!("harnessctl grants [session]");
            println!("  Активные разрешения сессии (fs.*/apply_patch).");
            println!("harnessctl grants revoke <session> [tool]");
            println!("  Отзывает один грант или все гранты сессии (audit: approval.revoke).");
        }
        "chat" => {
            println!("harnessctl chat");
            println!("  Интерактивный диалог с агентом (agentd). Выход: exit / quit.");
            println!("  На инструменты из require_approval спрашивает approve? [y/N/s].");
            println!("  s — «разрешить для сессии» (грант 24 ч на этот инструмент).");
            println!("  История сессии сохраняется в SQLite и переживает рестарт.");
        }
        "eval" => {
            println!("harnessctl eval [--limit N]");
            println!("  Встроенный набор задач через agentd; печатает JSON с pass/fail.");
            println!("  Код 0 — все прошли, 1 — есть провалы. Под TCG медленно.");
        }
        "logs" => {
            println!("harnessctl logs [--verify] [--tail N]");
            println!(
                "  Читает /var/lib/harness/audit.jsonl (переопределяется HARNESSOS_AUDIT_LOG)."
            );
            println!("  --verify проверяет hash-chain; при подмене — код 1.");
            println!("  --tail N — последние N событий (по умолчанию 20).");
        }
        "replay" => {
            println!("harnessctl replay <session>");
            println!("  Печатает записанный таймлайн сессии из аудита.");
            println!("  session id: из stderr `harnessctl ask` или из `logs`.");
            println!("  Сначала проверяет целостность chain (предупреждение при поломке).");
        }
        "tools" => {
            println!("harnessctl tools");
            println!("  Список инструментов из toold (системный и пользовательский слои).");
            println!("  Сокет: $HARNESSOS_TOOLD_SOCKET (по умолчанию {DEFAULT_TOOLD}).");
        }
        "tool-call" => {
            println!("harnessctl tool-call <name> ['<json arguments>']");
            println!("  Прямой вызов инструмента (в обход агента) для отладки и тестов.");
            println!("  Примеры:");
            println!("    harnessctl tool-call calc '{{\"expression\":\"17*23\"}}'");
            println!("    harnessctl tool-call fs.read '{{\"path\":\"/work/ok.txt\"}}'");
        }
        "llm" => {
            println!("harnessctl llm list|status|usage|test [profile]|unlock|lock|use <profile>|set-key <profile> <file>|enable-egress <profile>|reload");
            println!("  Переключение между локальной моделью и облачным профилем.");
            println!("  Конфиг: /etc/llmgw.json (HARNESSOS_LLMGW_CONFIG).");
            println!("  Облако требует data_egress=true и ключ в 0600-файле.");
        }
        "slot" => {
            println!("harnessctl slot status|a|b — A/B-слот в /boot/EFI/BOOT/grubenv.");
            println!("  host-бандл использует ./slot.sh; в установленной ОС — этот command.");
        }
        "tutorial" => {
            println!("harnessctl tutorial — первый запуск: health, чат, инструменты, LLM, логи.");
        }
        "remote" => {
            println!("harnessctl remote status|add-key <pubkey>|clear");
            println!("  SSH-управление через dropbear (порт 22, key-only, пароли отключены).");
            println!("  add-key пишет /var/lib/harness/ssh/authorized_keys и /root/.ssh/authorized_keys.");
            println!("  Ключи переживают перезагрузку и переключение A/B-слота (state-слой).");
            println!("  QEMU: hostfwd tcp:127.0.0.1:2222 -> guest:22.");
        }
        "toold" => {
            println!("toold — реестр и песочница инструментов");
            println!("  toold                 запустить демон (обычно под harnessd)");
            println!("  toold list            список установленных инструментов");
            println!("  toold install <pkg>   установить .tool пакет в пользовательский слой");
            println!("  toold remove <name>   удалить пользовательский инструмент");
            println!("  toold --check         проверить реестр");
        }
        "harnessd" | "agentd" => {
            println!("{topic}");
            println!("  {topic} --check    проверить конфигурацию и выйти");
            println!("  {topic} --version  версия");
            println!("  {topic} --help     полный список аргументов");
        }
        other => {
            println!("harnessctl: нет подробной справки для '{other}'");
            println!();
            print_help();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symlink_name_becomes_a_subcommand() {
        assert_eq!(
            effective_args("version", Vec::new()),
            vec!["version".to_string()]
        );
        assert_eq!(
            effective_args("help", vec!["ask".to_string()]),
            vec!["help".to_string(), "ask".to_string()]
        );
    }

    #[test]
    fn checkpoint_round_trip() {
        let root = std::env::temp_dir().join(format!(
            "harnessos-checkpoint-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let work = root.join("work-src");
        std::fs::create_dir_all(work.join("sub")).unwrap();
        std::fs::write(work.join("a.txt"), "before").unwrap();
        std::fs::write(work.join("sub/b.txt"), "nested").unwrap();

        let store = root.join("checkpoints");
        let created = create_checkpoint(&work, &store, "snap-1").unwrap();
        assert!(created.join("work/a.txt").is_file());
        assert_eq!(
            list_checkpoints(&store).unwrap(),
            vec!["snap-1".to_string()]
        );

        std::fs::write(work.join("a.txt"), "after").unwrap();
        restore_checkpoint(&work, &store, "snap-1").unwrap();
        assert_eq!(
            std::fs::read_to_string(work.join("a.txt")).unwrap(),
            "before"
        );
        assert_eq!(
            std::fs::read_to_string(work.join("sub/b.txt")).unwrap(),
            "nested"
        );

        assert!(validate_checkpoint_name("../escape").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn harnessctl_arguments_are_unchanged() {
        let args = vec!["status".to_string()];
        assert_eq!(effective_args("harnessctl", args.clone()), args);
    }
}

#[cfg(test)]
mod b5_tests {
    use super::*;

    #[test]
    fn metrics_renders_core_gauges() {
        let status = json!({
            "services": [
                {"name": "llama-server", "state": "running", "restarts": 1},
                {"name": "agentd", "state": "stopped", "restarts": 0},
            ],
            "llm": {"ready": true},
        });
        let agent = json!({"sessions": 3, "pending": 1});
        let tools = json!({"tools": [{}, {}]});
        let audit = harnessos_audit::VerifyReport {
            events: 5,
            ok: true,
            error: None,
        };
        let text = metrics_text(Some(&status), Some(&agent), Some(&tools), Some(&audit), 512);
        assert!(text.contains("harnessos_up 1"));
        assert!(text.contains("harnessos_service_running{service=\"llama-server\"} 1"));
        assert!(text.contains("harnessos_service_running{service=\"agentd\"} 0"));
        assert!(text.contains("harnessos_service_restarts_total{service=\"llama-server\"} 1"));
        assert!(text.contains("harnessos_llm_ready 1"));
        assert!(text.contains("harnessos_agent_sessions_total 3"));
        assert!(text.contains("harnessos_agent_pending_approvals 1"));
        assert!(text.contains("harnessos_tools_total 2"));
        assert!(text.contains("harnessos_audit_events_total 5"));
        assert!(text.contains("harnessos_audit_chain_ok 1"));
        assert!(text.contains("harnessos_audit_bytes 512"));
    }

    #[test]
    fn metrics_handle_unreachable_components() {
        let text = metrics_text(None, None, None, None, 0);
        assert!(text.contains("harnessos_up 0"));
        assert!(text.contains("harnessos_llm_ready 0"));
        assert!(text.contains("harnessos_audit_chain_ok 0"));
        assert!(text.contains("harnessos_tools_total 0"));
    }

    #[test]
    fn rotate_moves_log_and_creates_new_chain_file() {
        let dir = std::env::temp_dir().join(format!(
            "harnessos-rotate-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("audit.jsonl");
        std::fs::write(&path, b"{\"seq\":1}\n").unwrap();

        let rotated = rotate_audit(&path).unwrap();
        assert!(rotated.exists());
        assert_eq!(std::fs::read(&path).unwrap(), b"");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| {
                entry
                    .ok()
                    .map(|e| e.file_name().to_string_lossy().to_string())
            })
            .collect();
        assert!(names.iter().any(|name| name.starts_with("audit-")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod local_model_tests {
    use super::*;

    #[test]
    fn model_toml_roundtrip_and_inserts_extended_settings() {
        let path = std::env::temp_dir().join(format!(
            "harnessos-model-toml-{}-{}.toml",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(
            &path,
            "[system]\nhostname = \"harnessos\"\n\n[model]\nname = \"old\"\npath = \"/models/model.gguf\"\nctx = 4096\nthreads = 2\nmem_budget_mb = 1536\n\n[agent]\nmax_steps = 40\n",
        )
        .unwrap();
        let mut settings = read_model_toml(&path);
        settings.ctx = 8192;
        settings.local_url = "http://10.0.2.2:8081".to_string();
        settings.external = true;
        settings.batch_size = 1024;
        settings.ubatch_size = 256;
        settings.parallel = 2;
        settings.threads_batch = 4;
        settings.flash_attn = "on".to_string();
        settings.load_mode = "mmap+mlock".to_string();
        settings.seed = -7;
        settings.temperature = 0.25;
        settings.top_p = 0.9;
        settings.top_k = 80;
        settings.repeat_penalty = 1.2;
        settings.repeat_last_n = 64;
        set_model_toml(&path, &settings).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("ctx = 8192"));
        assert!(text.contains("local_url = \"http://10.0.2.2:8081\""));
        assert!(text.contains("external = true"));
        assert!(text.contains("batch_size = 1024"));
        assert!(text.contains("temperature = 0.25"));
        assert!(text.contains("seed = -7"));
        assert!(text.contains("flash_attn = \"on\""));
        assert!(text.contains("load_mode = \"mmap+mlock\""));
        assert!(text.contains("[agent]\nmax_steps = 40"));
        let read = read_model_toml(&path);
        assert_eq!(read.ctx, 8192);
        assert_eq!(read.local_url, "http://10.0.2.2:8081");
        assert!(read.external);
        assert_eq!(read.batch_size, 1024);
        assert_eq!(read.ubatch_size, 256);
        assert_eq!(read.parallel, 2);
        assert_eq!(read.threads_batch, 4);
        assert_eq!(read.flash_attn, "on");
        assert_eq!(read.load_mode, "mmap+mlock");
        assert_eq!(read.seed, -7);
        assert_eq!(read.temperature, 0.25);
        assert_eq!(read.top_p, 0.9);
        assert_eq!(read.top_k, 80);
        assert_eq!(read.repeat_penalty, 1.2);
        assert_eq!(read.repeat_last_n, 64);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn thinking_override_persists_global_flag() {
        let dir = std::env::temp_dir().join(format!(
            "harnessos-thinking-overlay-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profiles.json");
        let config = json!({"profiles_file": path, "thinking": false});
        let profiles = std::collections::BTreeMap::new();
        llm_write_overlay_with_thinking(&config, &profiles, Some(true)).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["thinking"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod manifest_signer_tests {
    use super::*;

    const TEST_SEED: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const OTHER_SEED: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    fn seed(hex: &str) -> [u8; 32] {
        harnessos_oci::seed_from_hex(hex).unwrap()
    }

    fn pubkey(hex: &str) -> String {
        hex_lower(&harnessos_oci::public_key_from_seed(&seed(hex)))
    }

    fn unsigned_worker_manifest() -> Value {
        let mut value = harnessos_agent_core::worker_coder_manifest()
            .unwrap()
            .to_json();
        value.as_object_mut().unwrap().remove("signature");
        value
    }

    #[test]
    fn keygen_is_deterministic_and_seed_sensitive() {
        let first = pubkey(TEST_SEED);
        assert_eq!(first.len(), 64);
        assert_eq!(first, pubkey(TEST_SEED));
        assert_ne!(first, pubkey(OTHER_SEED));
    }

    #[test]
    fn sign_then_verify_roundtrip_accepts_and_rejects() {
        let mut value = unsigned_worker_manifest();
        let expected_digest = harnessos_agent_core::worker_coder_manifest()
            .unwrap()
            .metadata
            .digest
            .as_str()
            .to_string();
        let (digest, signature) = sign_manifest_value(&mut value, TEST_SEED).unwrap();
        assert_eq!(digest, expected_digest);
        assert!(digest.starts_with("sha256:"));
        assert_eq!(value["signature"], Value::String(signature));
        assert_eq!(value["metadata"]["digest"], Value::String(digest.clone()));

        let key = pubkey(TEST_SEED);
        assert_eq!(verify_manifest_value(&value, Some(&key)).unwrap(), digest);

        // A different key must not verify the same signature.
        assert!(verify_manifest_value(&value, Some(&pubkey(OTHER_SEED))).is_err());

        // A tampered body changes the digest, so the signature is rejected.
        let mut tampered = value.clone();
        tampered["spec"]["goal"] = json!("evil");
        assert!(verify_manifest_value(&tampered, Some(&key)).is_err());

        // A tampered signature is rejected even with a matching digest.
        let mut bad_signature = value.clone();
        bad_signature["signature"] = Value::String("00".repeat(64));
        assert!(verify_manifest_value(&bad_signature, Some(&key)).is_err());

        // An unsigned manifest is rejected.
        let mut unsigned = value.clone();
        unsigned.as_object_mut().unwrap().remove("signature");
        assert!(verify_manifest_value(&unsigned, Some(&key)).is_err());
    }

    #[test]
    fn sign_fills_missing_or_invalid_digest() {
        for mode in ["missing", "invalid"] {
            let mut value = unsigned_worker_manifest();
            let metadata = value["metadata"].as_object_mut().unwrap();
            if mode == "missing" {
                metadata.remove("digest");
            } else {
                metadata.insert("digest".to_string(), json!("not-a-digest"));
            }
            let (digest, _) = sign_manifest_value(&mut value, TEST_SEED).unwrap();
            assert_eq!(value["metadata"]["digest"], Value::String(digest.clone()));
            assert_eq!(
                verify_manifest_value(&value, Some(&pubkey(TEST_SEED))).unwrap(),
                digest
            );
        }
    }

    #[test]
    fn wrong_seed_length_is_rejected() {
        let mut value = unsigned_worker_manifest();
        assert!(sign_manifest_value(&mut value, "0011").is_err());
        assert!(value.get("signature").is_none());
    }

    #[test]
    fn positional_arg_skips_flag_values() {
        let args = |parts: &[&str]| {
            parts
                .iter()
                .map(|part| part.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            positional_arg(&args(&["m.json", "--seed", "aa"])),
            Some("m.json")
        );
        assert_eq!(
            positional_arg(&args(&["--pubkey", "aa", "m.json"])),
            Some("m.json")
        );
        assert_eq!(
            positional_arg(&args(&["--out", "/tmp/x", "m.json"])),
            Some("m.json")
        );
        assert_eq!(positional_arg(&args(&["--pubkey", "aa"])), None);
    }
    #[test]
    fn embedding_model_file_is_never_a_chat_model() {
        assert!(is_embedding_model("embedding.gguf"));
        assert!(!is_embedding_model("model.gguf"));
    }
}
