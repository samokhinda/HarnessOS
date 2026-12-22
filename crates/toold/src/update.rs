//! Read-only update staging tools (P6 MVP).
//!
//! Full A/B apply/rollback needs the signed update media and bootloader
//! integration; this module exposes status, staged artifacts and digest
//! verification without touching the active slot.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

const UPDATE_DIR: &str = "/var/lib/harness/updates";
const MAX_VERIFY_BYTES: u64 = 512 * 1024 * 1024;

pub fn status() -> Result<String, String> {
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let root = cmdline
        .split_whitespace()
        .find_map(|item| item.strip_prefix("root="))
        .unwrap_or("unknown");
    let staged = staged();
    Ok(json!({
        "root": root,
        "cmdline": cmdline.trim(),
        "kernel": std::fs::read_to_string("/proc/version").unwrap_or_default().trim(),
        "staged": staged,
    })
    .to_string())
}

pub fn list() -> Result<String, String> {
    Ok(json!({"staged": staged()}).to_string())
}

pub fn verify(arguments: &Value) -> Result<String, String> {
    let path = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "update.verify requires 'path'".to_string())?;
    let path = Path::new(path);
    if !path.starts_with("/work") {
        return Err("update.verify path must be under /work".to_string());
    }
    let meta = std::fs::metadata(path).map_err(|err| format!("stat {path:?}: {err}"))?;
    if !meta.is_file() {
        return Err("update.verify expects a regular file".to_string());
    }
    if meta.len() > MAX_VERIFY_BYTES {
        return Err("update artifact is too large".to_string());
    }
    let bytes = std::fs::read(path).map_err(|err| format!("read {path:?}: {err}"))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(json!({
        "path": path.display().to_string(),
        "bytes": bytes.len(),
        "sha256": hex_lower(&hasher.finalize()),
    })
    .to_string())
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn staged() -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(UPDATE_DIR) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        items.push(json!({
            "name": entry.file_name().to_string_lossy(),
            "bytes": meta.len(),
        }));
    }
    items
}
