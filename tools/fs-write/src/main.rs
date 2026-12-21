//! fs.write — example HarnessOS tool server.
//!
//! Newline-delimited JSON-RPC 2.0 over stdin/stdout; writes only under
//! `/work`. The real fs enforcement is landlock in the sandbox — this check is
//! defence in depth for development runs.

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::{Component, Path, PathBuf};

const ALLOWED_ROOT: &str = "/work";
const MAX_BYTES: usize = 1024 * 1024;

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(err) => {
                let _ = writeln!(out, "{}", error(Value::Null, -32700, format!("parse error: {err}")));
                let _ = out.flush();
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let response = match method {
            "initialize" => Ok(json!({
                "protocolVersion": "harnessos/1",
                "serverInfo": { "name": "fs.write", "version": env!("CARGO_PKG_VERSION") }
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
        "name": "fs.write",
        "description": "Write a UTF-8 text file under /work",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "content": { "type": "string" },
                "expected_version": { "type": "string" }
            },
            "required": ["path", "content"],
            "additionalProperties": false
        }
    })
}

fn handle_call(params: Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "fs.write" {
        return Err((-32602, format!("unknown tool '{name}'")));
    }
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'path'".to_string()))?;
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'content'".to_string()))?;
    if content.len() > MAX_BYTES {
        return Err((-32602, "content too large".to_string()));
    }
    let written = write_scoped(raw_path, content)?;
    Ok(json!({
        "content": [{ "type": "text", "text": format!("wrote {} bytes to {}", content.len(), written.display()) }],
        "isError": false
    }))
}

fn write_scoped(raw_path: &str, content: &str) -> Result<PathBuf, (i32, String)> {
    let candidate = Path::new(raw_path);
    if !candidate.is_absolute() || candidate.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err((-32602, format!("invalid path: {raw_path}")));
    }

    let root = PathBuf::from(ALLOWED_ROOT);
    let canonical_root = root.canonicalize().unwrap_or(root.clone());
    // Resolve the parent (the file itself may not exist yet).
    let parent = candidate.parent().ok_or((-32602, "path has no parent".to_string()))?;
    let canonical_parent = parent
        .canonicalize()
        .map_err(|err| (-32000, format!("cannot resolve {}: {err}", parent.display())))?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err((-32001, format!("path escapes {}", ALLOWED_ROOT)));
    }

    let target = canonical_parent.join(
        candidate
            .file_name()
            .ok_or((-32602, "path has no file name".to_string()))?,
    );
    let tmp = target.with_file_name(format!(
        ".{}.write-{}.tmp",
        target
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file"),
        std::process::id()
    ));
    std::fs::write(&tmp, content)
        .map_err(|err| (-32000, format!("write failed for {}: {err}", tmp.display())))?;
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err((-32000, format!("rename failed for {}: {err}", target.display())));
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_and_traversal_paths() {
        assert!(write_scoped("work/a.txt", "x").is_err());
        assert!(write_scoped("/work/../etc/x", "x").is_err());
    }

    #[test]
    fn writes_under_work_when_present() {
        let _ = std::fs::create_dir_all("/work");
        let path = write_scoped("/work/harnessos-test.txt", "hello").expect("write");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "hello");
        let _ = std::fs::remove_file("/work/harnessos-test.txt");
    }
}
