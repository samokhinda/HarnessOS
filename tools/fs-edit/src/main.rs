//! fs.edit — exact substring replacement in a UTF-8 file under `/work`.
//!
//! Contract: `old_string` must occur exactly once unless `replace_all=true`.
//! This is the Stage-1 edit primitive: no line numbers, no fuzzy matching yet.
//! The real filesystem boundary is enforced by landlock; these checks are
//! defence in depth.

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
                "serverInfo": { "name": "fs.edit", "version": env!("CARGO_PKG_VERSION") }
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
        "name": "fs.edit",
        "description": "Replace an exact substring in a UTF-8 file under /work",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "old_string": { "type": "string" },
                "new_string": { "type": "string" },
                "expected_version": { "type": "string" },
                "replace_all": { "type": "boolean" }
            },
            "required": ["path", "old_string", "new_string"],
            "additionalProperties": false
        }
    })
}

fn handle_call(params: Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "fs.edit" {
        return Err((-32602, format!("unknown tool '{name}'")));
    }
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'path'".to_string()))?;
    let old_string = args
        .get("old_string")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'old_string'".to_string()))?;
    let new_string = args
        .get("new_string")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'new_string'".to_string()))?;
    let replace_all = args
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if old_string.is_empty() {
        return Err((-32602, "'old_string' must not be empty".to_string()));
    }
    if old_string.len() > MAX_BYTES || new_string.len() > MAX_BYTES {
        return Err((-32602, "replacement strings are too large".to_string()));
    }

    let (target, replacements) = edit_scoped(path, old_string, new_string, replace_all)?;
    Ok(json!({
        "content": [{
            "type": "text",
            "text": format!(
                "edited {}: {} replacement{}",
                target.display(),
                replacements,
                if replacements == 1 { "" } else { "s" }
            )
        }],
        "isError": false
    }))
}

fn edit_scoped(
    raw_path: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
) -> Result<(PathBuf, usize), (i32, String)> {
    let candidate = Path::new(raw_path);
    if !candidate.is_absolute()
        || candidate
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err((-32602, format!("invalid path: {raw_path}")));
    }

    let root = PathBuf::from(ALLOWED_ROOT);
    let canonical_root = root.canonicalize().unwrap_or(root.clone());
    let parent = candidate
        .parent()
        .ok_or((-32602, "path has no parent".to_string()))?;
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
    if let Ok(canonical_target) = target.canonicalize() {
        if !canonical_target.starts_with(&canonical_root) {
            return Err((-32001, format!("path escapes {}", ALLOWED_ROOT)));
        }
    }

    let text = std::fs::read_to_string(&target)
        .map_err(|err| (-32000, format!("read {}: {err}", target.display())))?;
    if text.len() > MAX_BYTES {
        return Err((-32000, format!("{} is larger than {MAX_BYTES} bytes", target.display())));
    }
    let matches = text.matches(old_string).count();
    if matches == 0 {
        return Err((-32000, format!("old_string not found in {}", target.display())));
    }
    if matches > 1 && !replace_all {
        return Err((
            -32000,
            format!(
                "old_string occurs {matches} times in {}; make it unique or set replace_all=true",
                target.display()
            ),
        ));
    }

    let updated = if replace_all {
        text.replace(old_string, new_string)
    } else {
        text.replacen(old_string, new_string, 1)
    };
    let applied = if replace_all { matches } else { 1 };

    // Atomic replacement within the same directory. The sandbox grants
    // LANDLOCK ACCESS_REFER on write roots so rename is permitted.
    let tmp = target.with_file_name(format!(
        ".{}.edit-{}.tmp",
        target
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file"),
        std::process::id()
    ));
    std::fs::write(&tmp, updated)
        .map_err(|err| (-32000, format!("write {}: {err}", tmp.display())))?;
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err((-32000, format!("rename {}: {err}", target.display())));
    }
    Ok((target, applied))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_path(name: &str) -> PathBuf {
        let _ = std::fs::create_dir_all(ALLOWED_ROOT);
        PathBuf::from(ALLOWED_ROOT).join(name)
    }

    #[test]
    fn replaces_unique_substring() {
        let path = test_path("fs-edit-unique.txt");
        std::fs::write(&path, "alpha beta gamma").unwrap();
        let (_, count) = edit_scoped(path.to_str().unwrap(), "beta", "BETA", false).unwrap();
        assert_eq!(count, 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "alpha BETA gamma");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejects_duplicate_without_replace_all() {
        let path = test_path("fs-edit-duplicate.txt");
        std::fs::write(&path, "x x").unwrap();
        assert!(edit_scoped(path.to_str().unwrap(), "x", "y", false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x x");
        let (_, count) = edit_scoped(path.to_str().unwrap(), "x", "y", true).unwrap();
        assert_eq!(count, 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "y y");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejects_missing_and_traversal() {
        let path = test_path("fs-edit-missing.txt");
        let _ = std::fs::remove_file(&path);
        assert!(edit_scoped(path.to_str().unwrap(), "a", "b", false).is_err());
        assert!(edit_scoped("/work/../etc/passwd", "a", "b", false).is_err());
        assert!(edit_scoped("work/a.txt", "a", "b", false).is_err());
    }
}
