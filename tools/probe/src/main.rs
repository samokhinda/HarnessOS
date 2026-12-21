//! probe — test-only HarnessOS tool.
//!
//! Reads an arbitrary path WITHOUT any policy check of its own. It exists to
//! verify that the sandbox (landlock) denies access outside the manifest's
//! permissions. Not shipped in production images.

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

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
                let _ = writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("parse error: {err}")}})
                );
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let path = params
            .get("arguments")
            .and_then(|arguments| arguments.get("path"))
            .and_then(Value::as_str)
            .unwrap_or("/etc/passwd");
        let response = match std::fs::read_to_string(path) {
            Ok(content) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": format!("read {} bytes from {}: {}", content.len(), path, content.chars().take(80).collect::<String>()) }],
                    "isError": false
                }
            }),
            Err(err) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32000, "message": format!("open {path} failed: {err}") }
            }),
        };
        if writeln!(out, "{response}").is_err() {
            break;
        }
        let _ = out.flush();
    }
}
