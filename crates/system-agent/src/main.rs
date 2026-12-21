//! Privileged system-agent runtime (stored/logd/guardd/updated/netd/memd).
//!
//! No model, no shell, no arbitrary network. One JSON-RPC method allowlist per
//! role over `/run/harness/system/<role>.sock`; the harnessd supervisor owns
//! lifecycle/cgroups.

// Logging must never panic: the runtime is built with `panic = "abort"` and a
// full filesystem turns `println!`/`eprintln!` into ENOSPC -> abort. These
// macros ignore write errors so system roles keep serving.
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

use harnessos_cap_token::TokenCapability;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// cap-token HMAC key; read by root (or by the role when running as root in
/// tests). Roles run as uid 60051-60055 and cannot read a 0600 root file, so
/// harnessd also injects the same key via `HARNESSOS_SYSTEM_CAP_KEY`.
const CAP_KEY_PATH: &str = "/run/harness/cap.key";
const CAP_KEY_ENV: &str = "HARNESSOS_SYSTEM_CAP_KEY";

#[repr(C)]
struct PeerCred {
    pid: libc::pid_t,
    uid: libc::uid_t,
    gid: libc::gid_t,
}

const SO_PEERCRED: libc::c_int = 17;

/// `SO_PEERCRED` of the connecting process; `None` means the kernel refused to
/// report credentials and the call must be denied (fail closed).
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

/// Load the token verification key: env first (harnessd-injected, root-owned
/// process), then the root-only key file for direct root runs and tests.
fn load_cap_key() -> Option<Vec<u8>> {
    if let Ok(text) = std::env::var(CAP_KEY_ENV) {
        if let Some(key) = parse_hex(text.trim().as_bytes()).filter(|key| key.len() == 32) {
            return Some(key);
        }
        eprintln!("system-agent: {CAP_KEY_ENV} must be 64 hex characters; ignoring");
    }
    harnessos_cap_token::read_key(Path::new(CAP_KEY_PATH)).ok()
}

/// Methods a non-root caller may invoke with a valid cap-token. Everything
/// else (checkpoint/restore/cleanup, rotate, freeze/resume/revoke,
/// stage/apply/rollback, reconnect) stays root/console-only.
fn is_read_only(method: &str) -> bool {
    matches!(
        method,
        "ping"
            | "status"
            | "storage.status"
            | "storage.list"
            | "audit.verify"
            | "audit.tail"
            | "audit.export"
            | "security.status"
            | "update.status"
            | "update.list"
            | "update.verify"
            | "net.status"
            | "net.ensure_online"
            | "memory.stats"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Stored,
    Logd,
    Guardd,
    Updated,
    Netd,
    Memd,
}

impl Role {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "stored" => Some(Self::Stored),
            "logd" => Some(Self::Logd),
            "guardd" => Some(Self::Guardd),
            "updated" => Some(Self::Updated),
            "netd" => Some(Self::Netd),
            "memd" => Some(Self::Memd),
            _ => None,
        }
    }

    fn allows(self, method: &str) -> bool {
        if matches!(method, "ping" | "status") {
            return true;
        }
        match self {
            Self::Stored => method.starts_with("storage."),
            Self::Logd => method.starts_with("audit."),
            Self::Guardd => method.starts_with("security."),
            Self::Updated => method.starts_with("update."),
            Self::Netd => method.starts_with("net."),
            Self::Memd => method.starts_with("memory."),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Logd => "logd",
            Self::Guardd => "guardd",
            Self::Updated => "updated",
            Self::Netd => "netd",
            Self::Memd => "memd",
        }
    }
}

struct Agent {
    role: Role,
    state_dir: PathBuf,
    cap_key: Option<Vec<u8>>,
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut role = None;
    let mut socket = PathBuf::from("/run/harness/system/stored.sock");
    let mut state_dir = PathBuf::from("/var/lib/harness/system/stored");
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--role" => {
                index += 1;
                role = args.get(index).and_then(|value| Role::parse(value));
            }
            "--socket" => {
                index += 1;
                if let Some(value) = args.get(index) {
                    socket = PathBuf::from(value);
                }
            }
            "--state-dir" => {
                index += 1;
                if let Some(value) = args.get(index) {
                    state_dir = PathBuf::from(value);
                }
            }
            "--version" | "-V" => {
                println!("system-agent {VERSION}");
                return std::process::ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("system-agent: unknown argument '{}'", args[index]);
                return std::process::ExitCode::from(2);
            }
        }
        index += 1;
    }
    let Some(role) = role else {
        eprintln!("system-agent: --role stored|logd|guardd|updated|netd|memd is required");
        return std::process::ExitCode::from(2);
    };
    if let Some(parent) = socket.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("system-agent: bind {}: {err}", socket.display());
            return std::process::ExitCode::FAILURE;
        }
    };
    let _ = std::fs::set_permissions(&socket, std::os::unix::fs::PermissionsExt::from_mode(0o660));
    let _ = std::fs::create_dir_all(&state_dir);
    let cap_key = load_cap_key();
    let agent = Agent {
        role,
        state_dir: state_dir.clone(),
        cap_key,
    };
    write_health(role, &state_dir);
    println!(
        "system-agent {VERSION} role={:?} socket={} token_enforcement={}",
        role,
        socket.display(),
        if agent.cap_key.is_some() {
            "on"
        } else {
            "root-only"
        }
    );
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => handle_client(stream, &agent),
            Err(err) => eprintln!("system-agent: accept: {err}"),
        }
    }
    std::process::ExitCode::SUCCESS
}

fn handle_client(stream: UnixStream, agent: &Agent) {
    let caller_uid = peer_uid(&stream);
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let response = handle_line(line.trim(), agent, caller_uid);
    let mut writer = stream;
    let _ = writer.write_all(response.as_bytes());
    let _ = writer.write_all(b"\n");
    let _ = writer.flush();
}

fn handle_line(line: &str, agent: &Agent, caller_uid: Option<u32>) -> String {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => return error(Value::Null, -32700, format!("parse error: {err}")),
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    if !agent.role.allows(method) {
        return error(id, -32601, format!("method not allowed for role: {method}"));
    }
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    if let Err((code, message)) = authorize(agent, caller_uid, method, &params) {
        return error(id, code, message);
    }
    let result = match method {
        "ping" => Ok(json!({"pong": true, "role": format!("{:?}", agent.role)})),
        "status" => Ok(agent.status()),
        method if method.starts_with("storage.") => storage(method, &params),
        method if method.starts_with("audit.") => audit(method, &params),
        method if method.starts_with("security.") => security(method, &params),
        method if method.starts_with("update.") => update(method, &params),
        method if method.starts_with("net.") => net(method),
        method if method.starts_with("memory.") => memory(method, &params),
        other => Err((-32601, format!("method not found: {other}"))),
    };
    match result {
        Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}).to_string(),
        Err((code, message)) => error(id, code, message),
    }
}

/// Caller authentication for a role socket.
///
/// * uid 0 (root / harnessctl / console) keeps full access, including mutating
///   methods and approval-gated flows — unchanged from pre-S1 behaviour.
/// * any other uid must present `params.cap_token`, a cap-token signed with
///   `/run/harness/cap.key`, unexpired, covering this role+method, and the
///   method must be read-only.
/// * unknown peer credentials are denied (fail closed).
fn authorize(
    agent: &Agent,
    caller_uid: Option<u32>,
    method: &str,
    params: &Value,
) -> Result<(), (i64, String)> {
    match caller_uid {
        Some(0) => return Ok(()),
        None => {
            return Err((
                -32003,
                "peer credentials unavailable; access denied".to_string(),
            ))
        }
        Some(_) => {}
    }
    if !is_read_only(method) {
        return Err((-32003, format!("{method} requires root/console approval")));
    }
    let token = params
        .get("cap_token")
        .and_then(Value::as_str)
        .ok_or((-32003, format!("{method} requires a capability token")))?;
    let Some(key) = agent.cap_key.as_deref() else {
        return Err((-32003, "system capability key is unavailable".to_string()));
    };
    let payload = harnessos_cap_token::verify(key, token, harnessos_cap_token::now_ms())
        .map_err(|err| (-32003, format!("invalid capability token: {err}")))?;
    if !capability_covers(&payload, agent.role, method) {
        return Err((
            -32003,
            format!(
                "agent {} lacks system cap for {method} on {}",
                payload.agent,
                agent.role.name()
            ),
        ));
    }
    Ok(())
}

/// A token authorises `method` on `role` when it carries any of:
///
/// * `tool` cap named exactly the method (`storage.list`) — the same cap that
///   authorises the matching toold read-only tool;
/// * `tool` cap `system.<role>` — role-wide read access;
/// * `tool` cap `system.<role>.<method>` — one explicit method.
fn capability_covers(
    payload: &harnessos_cap_token::CapabilityToken,
    role: Role,
    method: &str,
) -> bool {
    let role_wide = format!("system.{}", role.name());
    let scoped = format!("system.{}.{}", role.name(), method);
    payload.caps.as_slice().iter().any(|cap| match cap {
        TokenCapability::Tool { name } => name == method || *name == role_wide || *name == scoped,
        _ => false,
    })
}

impl Agent {
    fn status(&self) -> Value {
        json!({
            "role": format!("{:?}", self.role),
            "version": VERSION,
            "pid": std::process::id(),
            "state_dir": self.state_dir.display().to_string(),
            "llm": false,
            "network": false,
        })
    }
}

fn storage(method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "storage.status" => {
            let (free, total) = disk_usage("/var/lib/harness");
            let checkpoints = checkpoint_names();
            let degraded = total > 0 && free.saturating_mul(100) / total < 10;
            Ok(json!({
                "checkpoint_dir":"/var/lib/harness/checkpoints",
                "checkpoints": checkpoints.len(),
                "disk_free_bytes": free,
                "disk_total_bytes": total,
                "degraded": degraded,
            }))
        }
        "storage.list" => Ok(json!({"checkpoints": checkpoint_names()})),
        "storage.checkpoint" => {
            let name = params.get("name").and_then(Value::as_str);
            let mut args = vec!["checkpoint", "create"];
            if let Some(name) = name {
                validate_name(name)?;
                args.push("--name");
                args.push(name);
            }
            harnessctl(&args)
        }
        "storage.restore" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or((-32602, "storage.restore requires name".to_string()))?;
            validate_name(name)?;
            harnessctl(&["checkpoint", "restore", name, "--force"])
        }
        "storage.cleanup" => {
            let keep = params
                .get("keep")
                .and_then(Value::as_u64)
                .unwrap_or(5)
                .clamp(0, 100) as usize;
            cleanup(keep)
        }
        other => Err((-32601, format!("unknown method {other}"))),
    }
}

fn validate_name(name: &str) -> Result<(), (i64, String)> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err((-32602, "invalid checkpoint name".to_string()));
    }
    Ok(())
}

fn checkpoint_names() -> Vec<String> {
    std::fs::read_dir("/var/lib/harness/checkpoints")
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .filter_map(|entry| entry.file_name().to_str().map(ToString::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

fn cleanup(keep: usize) -> Result<Value, (i64, String)> {
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> =
        std::fs::read_dir("/var/lib/harness/checkpoints")
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| {
                        let modified = entry.metadata().ok()?.modified().ok()?;
                        Some((modified, entry.path()))
                    })
                    .collect()
            })
            .unwrap_or_default();
    entries.sort_by_key(|(modified, _)| *modified);
    let remove = entries.len().saturating_sub(keep);
    let mut removed = Vec::new();
    for (_, path) in entries.into_iter().take(remove) {
        if std::fs::remove_dir_all(&path).is_ok() {
            if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                removed.push(name.to_string());
            }
        }
    }
    Ok(json!({"removed": removed, "kept": keep}))
}

fn disk_usage(path: &str) -> (u64, u64) {
    let c = match std::ffi::CString::new(path) {
        Ok(c) => c,
        Err(_) => return (0, 0),
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return (0, 0);
    }
    let free = stat.f_bavail.saturating_mul(stat.f_frsize);
    let total = stat.f_blocks.saturating_mul(stat.f_frsize);
    (free, total)
}

fn audit(method: &str, _params: &Value) -> Result<Value, (i64, String)> {
    let path = Path::new("/var/lib/harness/audit.jsonl");
    match method {
        "audit.verify" => {
            let report = harnessos_audit::verify(path).map_err(|err| (-32000, err))?;
            Ok(json!({"ok": report.ok, "events": report.events, "error": report.error}))
        }
        "audit.tail" => {
            let limit = _params
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, 200) as usize;
            let events = harnessos_audit::read_events(path).map_err(|err| (-32000, err))?;
            let start = events.len().saturating_sub(limit);
            Ok(json!({"events": events[start..].to_vec()}))
        }
        "audit.export" => {
            let events = harnessos_audit::read_events(path).map_err(|err| (-32000, err))?;
            Ok(json!({"events": events}))
        }
        "audit.rotate" => Err((-32003, "audit.rotate requires root/approval".to_string())),
        other => Err((-32601, format!("unknown method {other}"))),
    }
}

fn security(method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "security.status" => {
            let mut agents = Vec::new();
            if let Ok(text) = std::fs::read_to_string("/var/lib/harness/agents/agents.jsonl") {
                for line in text.lines() {
                    if let Ok(value) = serde_json::from_str::<Value>(line) {
                        agents.push(json!({
                            "id": value.pointer("/acb/id").and_then(Value::as_str).unwrap_or(""),
                            "state": value.pointer("/acb/state").and_then(Value::as_str).unwrap_or("unknown"),
                            "generation": value.pointer("/acb/generation").cloned().unwrap_or(Value::Null),
                        }));
                    }
                }
            }
            Ok(json!({"agents": agents, "caps_enforced": true}))
        }
        "security.freeze" | "security.resume" | "security.revoke" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or((-32602, "security action requires id".to_string()))?;
            let action = method.strip_prefix("security.").unwrap_or("");
            let mut command = Command::new("/usr/bin/harnessctl");
            command.args(["agent", action, id]);
            let output = command
                .output()
                .map_err(|err| (-32000, format!("harnessctl: {err}")))?;
            if !output.status.success() {
                return Err((
                    -32003,
                    String::from_utf8_lossy(&output.stderr).trim().to_string(),
                ));
            }
            Ok(json!({"id": id, "action": action, "ok": true}))
        }
        other => Err((-32601, format!("unknown method {other}"))),
    }
}

fn update(method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "update.status" => {
            let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
            let root = cmdline
                .split_whitespace()
                .find_map(|item| item.strip_prefix("root="))
                .unwrap_or("unknown");
            Ok(json!({
                "root": root,
                "cmdline": cmdline.trim(),
                "kernel": std::fs::read_to_string("/proc/version").unwrap_or_default().trim(),
                "staged": staged_updates(),
                "security_version": current_security_version(),
            }))
        }
        "update.list" => Ok(json!({"staged": staged_updates()})),
        "update.verify" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or((-32602, "update.verify requires path".to_string()))?;
            Ok(verify_ota(path)?)
        }
        "update.stage" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or((-32602, "update.stage requires path".to_string()))?;
            let verified = verify_ota(path)?;
            let payload = tar_member(path, "payload/rootfs.ext4.zst")?;
            let dir = Path::new("/var/lib/harness/updates");
            std::fs::create_dir_all(dir).map_err(|err| (-32000, err.to_string()))?;
            let target = dir.join("staged.ota");
            std::fs::copy(path, &target).map_err(|err| (-32000, err.to_string()))?;
            let _ = payload;
            Ok(json!({"staged": target.display().to_string(), "manifest": verified}))
        }
        "update.apply" => {
            let staged = "/var/lib/harness/updates/staged.ota";
            if !Path::new(staged).is_file() {
                return Err((-32004, "no staged OTA; run update.stage first".to_string()));
            }
            helper(&["--tar", staged])
        }
        "update.rollback" => helper(&["--rollback"]),
        other => Err((-32601, format!("unknown method {other}"))),
    }
}

fn staged_updates() -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir("/var/lib/harness/updates") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some(json!({"name": entry.file_name().to_string_lossy(), "bytes": meta.len()}))
        })
        .collect()
}

fn tar_member(path: &str, member: &str) -> Result<Vec<u8>, (i64, String)> {
    let output = Command::new("/bin/tar")
        .args(["-xOf", path, member])
        .output()
        .map_err(|err| (-32000, format!("tar: {err}")))?;
    if !output.status.success() {
        return Err((
            -32000,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(output.stdout)
}

fn verify_ota(path: &str) -> Result<Value, (i64, String)> {
    let manifest = tar_member(path, "manifest.json")?;
    let sig = tar_member(path, "manifest.sig")?;
    let value: Value = serde_json::from_slice(&manifest)
        .map_err(|err| (-32002, format!("manifest json: {err}")))?;
    if value.get("format").and_then(Value::as_str) != Some("harnessos.ota/v1") {
        return Err((-32002, "unsupported OTA format".to_string()));
    }
    // Key selection is by manifest key_id against a fixed allowlist; the
    // manifest never chooses a file path. Mirrors update-apply's verify.
    let key_id = value
        .get("key_id")
        .and_then(Value::as_str)
        .ok_or((-32002, "manifest has no key_id".to_string()))?;
    let key_file = match key_id {
        "update" => "/etc/harness/trust/update.pub",
        "update-next" => "/etc/harness/trust/update-next.pub",
        other => return Err((-32003, format!("unknown key_id {other:?}"))),
    };
    let key = std::fs::read(key_file)
        .map_err(|err| (-32003, format!("update trust key {key_id}: {err}")))?;
    let key = parse_hex(&key).ok_or((-32003, format!("invalid {key_file}")))?;
    let signature = parse_hex(&sig).ok_or((-32003, "invalid manifest.sig".to_string()))?;
    let public = ed25519_compact::PublicKey::from_slice(&key)
        .map_err(|err| (-32003, format!("update key: {err:?}")))?;
    let signature = ed25519_compact::Signature::from_slice(&signature)
        .map_err(|err| (-32003, format!("signature: {err:?}")))?;
    public
        .verify(&manifest, &signature)
        .map_err(|_| (-32003, "OTA signature rejected".to_string()))?;
    let payload_path = value
        .pointer("/payload/path")
        .and_then(Value::as_str)
        .unwrap_or("");
    if payload_path != "payload/rootfs.ext4.zst" {
        return Err((-32002, "unexpected payload path".to_string()));
    }
    let expected = value
        .pointer("/payload/sha256")
        .and_then(Value::as_str)
        .unwrap_or("");
    let payload = tar_member(path, payload_path)?;
    let mut hasher = Sha256::new();
    hasher.update(&payload);
    let actual = format!("sha256:{}", hex_lower(&hasher.finalize()));
    if actual != expected {
        return Err((-32003, format!("payload digest mismatch: {actual}")));
    }
    // Anti-rollback: mandatory field, fail closed when missing (no 0
    // default). Upper bound matches the u32 UEFI counter (mirrors
    // update-apply's verify).
    let security = value
        .get("security_version")
        .and_then(Value::as_u64)
        .filter(|v| (1..=u32::MAX as u64).contains(v))
        .ok_or((
            -32002,
            "manifest has no valid security_version (1..=4294967295)".to_string(),
        ))?;
    let current = current_security_version();
    if security < current {
        return Err((
            -32003,
            format!("security_version {security} < current {current}"),
        ));
    }
    Ok(value)
}

/// Mirrors update-apply: effective counter is max(state file, UEFI NVRAM
/// variable). Wiping the state partition must not reset anti-rollback.
fn current_security_version() -> u64 {
    let state = std::fs::read_to_string("/var/lib/harness/update/security_version")
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let uefi = read_uefi_security_version().unwrap_or(0);
    state.max(uefi)
}

fn read_uefi_security_version() -> Option<u64> {
    const VAR: &str =
        "/sys/firmware/efi/efivars/HarnessSecurityVersion-7f4c2a10-6d4e-4f4a-9c2a-4841524e4553";
    const ATTRS: u32 = 0x0000_0007; // NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS
    let bytes = std::fs::read(VAR).ok()?;
    if bytes.len() != 8 {
        return None;
    }
    let attrs = u32::from_le_bytes(bytes[..4].try_into().ok()?);
    if attrs != ATTRS {
        return None;
    }
    Some(u32::from_le_bytes(bytes[4..8].try_into().ok()?) as u64)
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_hex(bytes: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn memory(method: &str, params: &Value) -> Result<Value, (i64, String)> {
    let agents_dir = std::env::var("HARNESSOS_AGENTS_DIR")
        .unwrap_or_else(|_| "/var/lib/harness/agents".to_string());
    match method {
        "memory.stats" => {
            let mut agents = Vec::new();
            let mut total_cells = 0usize;
            let mut total_bytes = 0usize;
            let mut total_artifacts = 0usize;
            let mut total_artifact_bytes = 0u64;
            let dir = Path::new(&agents_dir);
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let memory_dir = entry.path().join("memory");
                    if !memory_dir.join("cells.sqlite").is_file() {
                        continue;
                    }
                    match harnessos_memory::MemoryStore::open(&memory_dir) {
                        Ok(store) => match store.stats() {
                            Ok(stats) => {
                                total_cells += stats.cells;
                                total_bytes += stats.content_bytes;
                                total_artifacts += stats.artifacts;
                                total_artifact_bytes += stats.artifact_bytes;
                                agents.push(json!({ "agent": name, "stats": stats }));
                            }
                            Err(err) => agents.push(json!({ "agent": name, "error": err })),
                        },
                        Err(err) => agents.push(json!({ "agent": name, "error": err })),
                    }
                }
            }
            Ok(json!({
                "agents": agents,
                "total": {
                    "cells": total_cells,
                    "content_bytes": total_bytes,
                    "artifacts": total_artifacts,
                    "artifact_bytes": total_artifact_bytes,
                }
            }))
        }
        "memory.evict" => {
            let agent = params
                .get("agent")
                .and_then(Value::as_str)
                .ok_or((-32602, "memory.evict requires params.agent".to_string()))?;
            if !agent.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            }) {
                return Err((-32602, "invalid agent id".to_string()));
            }
            let scope = params
                .get("scope")
                .and_then(Value::as_str)
                .unwrap_or("session");
            if !harnessos_memory::SCOPES.contains(&scope) {
                return Err((-32602, format!("unknown memory scope '{scope}'")));
            }
            let keep = params.get("keep").and_then(Value::as_u64).unwrap_or(50) as usize;
            let memory_dir = Path::new(&agents_dir).join(agent).join("memory");
            let store =
                harnessos_memory::MemoryStore::open(&memory_dir).map_err(|err| (-32000, err))?;
            let removed = store.evict(scope, keep).map_err(|err| (-32000, err))?;
            Ok(json!({ "agent": agent, "scope": scope, "removed": removed }))
        }
        other => Err((-32601, format!("method not found: {other}"))),
    }
}

fn net(method: &str) -> Result<Value, (i64, String)> {
    let interfaces = std::fs::read_dir("/sys/class/net")
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().to_str().map(ToString::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let default = routes.lines().skip(1).find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        (fields.len() > 2 && fields[1] == "00000000").then(|| fields[0].to_string())
    });
    match method {
        "net.status" | "net.ensure_online" => Ok(
            json!({"interfaces": interfaces, "default_route": default, "online": default.is_some()}),
        ),
        "net.reconnect" => Ok(json!({"reconnect": "deferred", "default_route": default})),
        other => Err((-32601, format!("unknown method {other}"))),
    }
}

fn helper(args: &[&str]) -> Result<Value, (i64, String)> {
    let output = Command::new("/usr/lib/harness/update-apply")
        .args(args)
        .output()
        .map_err(|err| (-32000, format!("update-apply: {err}")))?;
    if !output.status.success() {
        return Err((
            -32000,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(json!({"ok": true, "output": String::from_utf8_lossy(&output.stdout).trim()}))
}

fn harnessctl(args: &[&str]) -> Result<Value, (i64, String)> {
    let mut command = Command::new("/usr/bin/harnessctl");
    command.args(args);
    let output = command
        .output()
        .map_err(|err| (-32000, format!("harnessctl: {err}")))?;
    if !output.status.success() {
        return Err((
            -32000,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(json!({"ok": true, "output": String::from_utf8_lossy(&output.stdout).trim()}))
}

fn write_health(role: Role, state_dir: &Path) {
    let (free, total) = disk_usage("/var/lib/harness");
    let degraded = total > 0 && free.saturating_mul(100) / total < 10;
    let health = json!({"role": format!("{:?}", role), "free_bytes": free, "total_bytes": total, "degraded": degraded, "updated_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)});
    if let Err(err) = std::fs::create_dir_all(state_dir) {
        eprintln!("system-agent: health dir {}: {err}", state_dir.display());
        return;
    }
    if let Err(err) = std::fs::write(state_dir.join("health.json"), health.to_string()) {
        eprintln!("system-agent: health write {}: {err}", state_dir.display());
    }
}

fn error(id: Value, code: i64, message: String) -> String {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnessos_cap_token::{mint, now_ms, CapabilityToken, TokenCapabilitySet};

    const KEY: [u8; 32] = [9u8; 32];
    const AGENT_UID: u32 = 60_042;

    fn role_agent(cap_key: Option<Vec<u8>>) -> Agent {
        Agent {
            role: Role::Stored,
            state_dir: PathBuf::from("/tmp/harness-system-test"),
            cap_key,
        }
    }

    fn token_with(key: &[u8], caps: &[&str], expires_ms: u64) -> String {
        let items: Vec<TokenCapability> = caps
            .iter()
            .map(|name| TokenCapability::Tool {
                name: (*name).to_string(),
            })
            .collect();
        let payload =
            CapabilityToken::new("a-test-1", 1, expires_ms, TokenCapabilitySet::new(items))
                .expect("token");
        mint(key, &payload).expect("mint")
    }

    fn request(method: &str, params: Value) -> String {
        json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string()
    }

    fn call(method: &str, params: Value, uid: Option<u32>) -> String {
        handle_line(
            &request(method, params),
            &role_agent(Some(KEY.to_vec())),
            uid,
        )
    }

    #[test]
    fn root_is_exempt_from_tokens() {
        let response = call("storage.list", json!({}), Some(0));
        assert!(response.contains("\"result\""), "{response}");
    }

    #[test]
    fn non_root_without_token_is_denied() {
        let response = call("storage.list", json!({}), Some(AGENT_UID));
        assert!(response.contains("-32003"), "{response}");
        assert!(response.contains("capability token"), "{response}");
    }

    #[test]
    fn missing_peer_credentials_are_denied() {
        let response = call("storage.list", json!({}), None);
        assert!(response.contains("-32003"), "{response}");
    }

    #[test]
    fn forged_token_is_denied() {
        let forged = token_with(&[3u8; 32], &["system.stored"], now_ms() + 60_000);
        let response = call(
            "storage.list",
            json!({ "cap_token": forged }),
            Some(AGENT_UID),
        );
        assert!(response.contains("-32003"), "{response}");
        assert!(response.contains("invalid capability token"), "{response}");
    }

    #[test]
    fn expired_token_is_denied() {
        let expired = token_with(&KEY, &["system.stored"], now_ms().saturating_sub(1_000));
        let response = call(
            "storage.list",
            json!({ "cap_token": expired }),
            Some(AGENT_UID),
        );
        assert!(response.contains("-32003"), "{response}");
        assert!(response.contains("expired"), "{response}");
    }

    #[test]
    fn wrong_scope_token_is_denied() {
        let other_role = token_with(&KEY, &["system.logd"], now_ms() + 60_000);
        let response = call(
            "storage.list",
            json!({ "cap_token": other_role }),
            Some(AGENT_UID),
        );
        assert!(response.contains("-32003"), "{response}");
        assert!(response.contains("lacks system cap"), "{response}");
    }

    #[test]
    fn valid_read_only_token_is_allowed() {
        let valid = token_with(&KEY, &["system.stored"], now_ms() + 60_000);
        let response = call(
            "storage.list",
            json!({ "cap_token": valid }),
            Some(AGENT_UID),
        );
        assert!(response.contains("\"result\""), "{response}");
        assert!(response.contains("checkpoints"), "{response}");
    }

    #[test]
    fn method_named_cap_is_accepted() {
        let valid = token_with(&KEY, &["storage.list"], now_ms() + 60_000);
        let response = call(
            "storage.list",
            json!({ "cap_token": valid }),
            Some(AGENT_UID),
        );
        assert!(response.contains("\"result\""), "{response}");
    }

    #[test]
    fn scoped_cap_is_accepted() {
        let valid = token_with(&KEY, &["system.stored.storage.list"], now_ms() + 60_000);
        let response = call(
            "storage.list",
            json!({ "cap_token": valid }),
            Some(AGENT_UID),
        );
        assert!(response.contains("\"result\""), "{response}");
    }

    #[test]
    fn mutating_method_requires_root_even_with_token() {
        let valid = token_with(&KEY, &["system.stored"], now_ms() + 60_000);
        for method in ["storage.checkpoint", "storage.restore", "storage.cleanup"] {
            let response = call(
                method,
                json!({ "cap_token": valid, "name": "gate" }),
                Some(AGENT_UID),
            );
            assert!(response.contains("-32003"), "{method}: {response}");
            assert!(
                response.contains("requires root/console approval"),
                "{method}: {response}"
            );
        }
    }

    #[test]
    fn no_key_denies_non_root() {
        let valid = token_with(&KEY, &["system.stored"], now_ms() + 60_000);
        let response = handle_line(
            &request("storage.list", json!({ "cap_token": valid })),
            &role_agent(None),
            Some(AGENT_UID),
        );
        assert!(response.contains("-32003"), "{response}");
        assert!(response.contains("key is unavailable"), "{response}");
    }

    #[test]
    fn cross_role_method_still_hits_allowlist() {
        let valid = token_with(&KEY, &["system.stored"], now_ms() + 60_000);
        let response = call(
            "audit.verify",
            json!({ "cap_token": valid }),
            Some(AGENT_UID),
        );
        assert!(response.contains("-32601"), "{response}");
        assert!(response.contains("not allowed for role"), "{response}");
    }
    #[test]
    fn memd_role_allows_only_memory_methods() {
        assert!(Role::Memd.allows("memory.stats"));
        assert!(Role::Memd.allows("memory.evict"));
        assert!(!Role::Memd.allows("storage.status"));
        assert_eq!(Role::Memd.name(), "memd");
        assert_eq!(Role::parse("memd"), Some(Role::Memd));
    }
}
