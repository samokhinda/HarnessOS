//! fs.read — example HarnessOS tool server.
//!
//! Transport: newline-delimited JSON-RPC 2.0 over stdin/stdout (one JSON object
//! per line). Methods: `initialize`, `tools/list`, `tools/call`.
//!
//! Security: the requested path is canonicalized and must stay under
//! `ALLOWED_ROOT`; regular files only; hard size cap. The real enforcement is
//! duplicated by landlock/seccomp in the sandbox — this check is defence in
//! depth for development runs outside the OS.

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

const ALLOWED_ROOT: &str = "/work";
/// Read-only spill files produced by toold for oversized tool output.
const SPILL_ROOT: &str = "/run/harness/spill";
const MAX_BYTES: u64 = 1024 * 1024;
const DEFAULT_LIMIT: usize = 2000;
const MAX_LIMIT: usize = 2000;
const MAX_LINE_CHARS: usize = 2000;

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }

        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(err) => {
                let _ = writeln!(
                    out,
                    "{}",
                    error_response(Value::Null, -32700, format!("parse error: {err}"))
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
                "serverInfo": { "name": "fs.read", "version": env!("CARGO_PKG_VERSION") }
            })),
            "tools/list" => Ok(json!({ "tools": [tool_descriptor()] })),
            "tools/call" => handle_call(request.get("params").cloned().unwrap_or(Value::Null)),
            other => Err((-32601, format!("method not found: {other}"))),
        };

        let payload = match response {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error_response(id, code, message),
        };

        if writeln!(out, "{payload}").is_err() {
            break;
        }
        let _ = out.flush();
    }
}

fn error_response(id: Value, code: i32, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn tool_descriptor() -> Value {
    json!({
        "name": "fs.read",
        "description": "Read a UTF-8 text file under /work or /run/harness/spill",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Absolute path under /work or /run/harness/spill"
                },
                "offset": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "1-based first line (default 1)"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 2000,
                    "description": "maximum lines (default 2000)"
                }
            },
            "required": ["path"],
            "additionalProperties": false
        }
    })
}

fn handle_call(params: Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "fs.read" {
        return Err((-32602, format!("unknown tool '{name}'")));
    }

    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing required argument 'path'".to_string()))?;

    let offset = args
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(1) as usize;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_LIMIT as u64) as usize;
    if offset == 0 {
        return Err((-32602, "'offset' must be >= 1".to_string()));
    }
    if limit == 0 || limit > MAX_LIMIT {
        return Err((-32602, format!("'limit' must be between 1 and {MAX_LIMIT}")));
    }
    let (text, shown, total) = read_scoped(raw_path, offset, limit)?;
    let mut rendered = text;
    if shown != total {
        rendered.push_str(&format!(
            "\n[showing lines {offset}-{} of {total}]",
            offset + shown.saturating_sub(1)
        ));
    }
    Ok(json!({
        "content": [{ "type": "text", "text": rendered }],
        "isError": false
    }))
}

fn read_scoped(
    raw_path: &str,
    offset: usize,
    limit: usize,
) -> Result<(String, usize, usize), (i32, String)> {
    let candidate = Path::new(raw_path);
    if !candidate.is_absolute() {
        return Err((-32602, format!("path must be absolute: {raw_path}")));
    }

    let canonical = candidate
        .canonicalize()
        .map_err(|err| (-32000, format!("cannot resolve {raw_path}: {err}")))?;

    let root = PathBuf::from(ALLOWED_ROOT);
    let spill = PathBuf::from(SPILL_ROOT);
    if !canonical.starts_with(&root) && !canonical.starts_with(&spill) {
        return Err((
            -32001,
            format!("path escapes {ALLOWED_ROOT}: {}", canonical.display()),
        ));
    }

    let meta = std::fs::metadata(&canonical)
        .map_err(|err| (-32000, format!("stat failed for {}: {err}", canonical.display())))?;
    if !meta.is_file() {
        return Err((-32000, "not a regular file".to_string()));
    }
    if meta.len() > MAX_BYTES {
        return Err((-32000, format!("file too large: {} bytes", meta.len())));
    }

    let text = std::fs::read_to_string(&canonical)
        .map_err(|err| (-32000, format!("read failed for {}: {err}", canonical.display())))?;
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    let start = (offset - 1).min(total);
    let end = start.saturating_add(limit).min(total);
    let mut rendered = String::new();
    for (index, line) in lines[start..end].iter().enumerate() {
        let line: String = line.chars().take(MAX_LINE_CHARS).collect();
        if !rendered.is_empty() {
            rendered.push('\n');
        }
        rendered.push_str(&format!("{:>6}: {}", start + index + 1, line));
    }
    Ok((rendered, end - start, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_path() {
        assert!(read_scoped("work/a.txt", 1, 10).is_err());
    }

    #[test]
    fn rejects_missing_file() {
        assert!(read_scoped("/work/definitely-missing-harnessos.txt", 1, 10).is_err());
    }

    #[test]
    fn reads_line_windows() {
        let _ = std::fs::create_dir_all(ALLOWED_ROOT);
        let path = PathBuf::from(ALLOWED_ROOT).join("fs-read-window.txt");
        std::fs::write(&path, "alpha\nbeta\ngamma\n").unwrap();
        let (text, shown, total) = read_scoped(path.to_str().unwrap(), 2, 1).unwrap();
        assert_eq!(shown, 1);
        assert_eq!(total, 3);
        assert!(text.contains("2: beta"));
        let _ = std::fs::remove_file(&path);
    }
}
