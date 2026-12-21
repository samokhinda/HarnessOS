//! http.download — stream an allowlisted HTTP(S) URL into /work.
//!
//! The file contents never enter the model observation. The tool returns only
//! bounded metadata (path, size, SHA-256, HTTP status) and writes atomically.

use harnessos_net_client::{open, HttpOptions};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_MAX_BYTES: u64 = 64 * 1024 * 1024;
const HARD_MAX_BYTES: u64 = 256 * 1024 * 1024;

fn main() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(err) => {
                let _ = writeln!(
                    out,
                    "{}",
                    error(Value::Null, -32700, format!("parse error: {err}"))
                );
                let _ = out.flush();
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let response = match method {
            "initialize" => Ok(json!({
                "protocolVersion": "harnessos/1",
                "serverInfo": { "name": "http.download", "version": env!("CARGO_PKG_VERSION") }
            })),
            "tools/list" => Ok(json!({ "tools": [descriptor()] })),
            "tools/call" => handle_call(request.get("params").cloned().unwrap_or(Value::Null)),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        let payload = match response {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error(id, code, message),
        };
        if writeln!(out, "{payload}").is_err() {
            break;
        }
        let _ = out.flush();
    }
}

fn error(id: Value, code: i32, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn descriptor() -> Value {
    json!({
        "name": "http.download",
        "description": "Download an allowlisted URL into /work with a byte quota and SHA-256.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": { "type": "string" },
                "path": { "type": "string", "description": "Destination path under /work" },
                "max_bytes": { "type": "integer", "minimum": 1, "maximum": 268435456 },
                "sha256": { "type": "string", "description": "Optional expected SHA-256 hex digest" },
                "overwrite": { "type": "boolean" }
            },
            "required": ["url", "path"],
            "additionalProperties": false
        }
    })
}

fn handle_call(params: Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "http.download" {
        return Err((-32602, format!("unknown tool '{name}'")));
    }
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let url = args
        .get("url")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'url'".to_string()))?;
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'path'".to_string()))?;
    let max_bytes = match args.get("max_bytes").and_then(Value::as_u64) {
        Some(value) if (1..=HARD_MAX_BYTES).contains(&value) => value,
        Some(_) => {
            return Err((
                -32602,
                format!("max_bytes must be between 1 and {HARD_MAX_BYTES}"),
            ))
        }
        None => DEFAULT_MAX_BYTES,
    };
    let expected_sha = match args.get("sha256") {
        Some(Value::String(value)) => {
            let value = value.trim().to_ascii_lowercase();
            if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err((-32602, "sha256 must be 64 hex characters".to_string()));
            }
            Some(value)
        }
        Some(Value::Null) | None => None,
        Some(_) => return Err((-32602, "sha256 must be a string".to_string())),
    };
    let overwrite = match args.get("overwrite") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Null) | None => false,
        Some(_) => return Err((-32602, "overwrite must be boolean".to_string())),
    };
    let result = download(url, path, max_bytes, expected_sha.as_deref(), overwrite)
        .map_err(|err| (-32000, err))?;
    Ok(json!({
        "content": [{ "type": "text", "text": serde_json::to_string(&result).unwrap_or_else(|_| "{}".to_string()) }],
        "isError": false
    }))
}

fn validate_destination(path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err("path must be absolute under /work".to_string());
    }
    if path.components().any(|component| matches!(component, Component::ParentDir)) {
        return Err("path must not contain '..'".to_string());
    }
    if !path.starts_with("/work") || path == Path::new("/work") {
        return Err("path must be a file inside /work".to_string());
    }
    if path.components().any(|component| matches!(component, Component::CurDir)) {
        return Err("path must not contain '.' components".to_string());
    }
    Ok(path.to_path_buf())
}

/// Create only real directories below /work; never traverse an existing symlink.
fn ensure_work_parent(path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "destination has no parent".to_string())?;
    let relative = parent
        .strip_prefix("/work")
        .map_err(|_| "destination must be under /work".to_string())?;
    let mut current = PathBuf::from("/work");
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err("invalid destination directory component".to_string());
        };
        current.push(name);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(format!("destination parent is not a real directory: {}", current.display()));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current)
                    .map_err(|err| format!("cannot create {}: {err}", current.display()))?;
            }
            Err(err) => return Err(format!("cannot inspect {}: {err}", current.display())),
        }
    }
    Ok(())
}

fn download(
    url: &str,
    path: &str,
    max_bytes: u64,
    expected_sha: Option<&str>,
    overwrite: bool,
) -> Result<Value, String> {
    let destination = validate_destination(path)?;
    ensure_work_parent(&destination)?;
    match fs::symlink_metadata(&destination) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err("destination is not a regular file".to_string());
            }
            if !overwrite {
                return Err("destination already exists; set overwrite=true to replace it".to_string());
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("cannot inspect destination: {err}")),
    }

    let options = HttpOptions {
        user_agent: "harnessos-http-download/0.1".to_string(),
        ..HttpOptions::default()
    };
    let mut response = open(url, &options)?;
    if !(200..300).contains(&response.status) {
        let mut sample = [0u8; 512];
        let n = response.body.read(&mut sample).unwrap_or(0);
        let sample = String::from_utf8_lossy(&sample[..n]);
        return Err(format!(
            "HTTP {}: {}",
            response.status,
            sample.chars().take(500).collect::<String>()
        ));
    }
    if let Some(length) = response.header("content-length") {
        if let Ok(length) = length.trim().parse::<u64>() {
            if length > max_bytes {
                return Err(format!(
                    "response Content-Length {length} exceeds max_bytes {max_bytes}"
                ));
            }
        }
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "destination has no file name".to_string())?;
    let temp = destination.with_file_name(format!(".{file_name}.part-{}-{nonce}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|err| format!("cannot create {}: {err}", temp.display()))?;

    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    let result = (|| -> Result<(), String> {
        loop {
            let n = response
                .body
                .read(&mut buffer)
                .map_err(|err| format!("download read failed: {err}"))?;
            if n == 0 {
                break;
            }
            if total + n as u64 > max_bytes {
                return Err(format!("download exceeds max_bytes {max_bytes}"));
            }
            file.write_all(&buffer[..n])
                .map_err(|err| format!("write {}: {err}", temp.display()))?;
            hasher.update(&buffer[..n]);
            total += n as u64;
        }
        file.flush()
            .map_err(|err| format!("flush {}: {err}", temp.display()))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = result {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    let digest = digest_hex(hasher.finalize().as_slice());
    if let Some(expected) = expected_sha {
        if digest != expected {
            let _ = fs::remove_file(&temp);
            return Err(format!(
                "sha256 mismatch: expected {expected}, got {digest}"
            ));
        }
    }
    if !overwrite {
        if fs::symlink_metadata(&destination).is_ok() {
            let _ = fs::remove_file(&temp);
            return Err("destination appeared during download; set overwrite=true".to_string());
        }
    }
    fs::rename(&temp, &destination)
        .map_err(|err| format!("cannot finalize {}: {err}", destination.display()))?;
    Ok(json!({
        "path": destination.to_string_lossy(),
        "bytes": total,
        "sha256": digest,
        "status": response.status,
        "final_url": response.final_url.to_url()
    }))
}

fn digest_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}
