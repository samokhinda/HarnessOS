//! Toold-side read-before-write registry.
//!
//! Agentd enforces observation for its own loop; this layer closes the direct
//! tool-call path used by the admin socket and keeps a single hash/version
//! check next to the write boundary. Root/admin calls are intentionally
//! exempt so repair and test tooling can operate.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    mtime_ms: u64,
    size: u64,
    sha256: String,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Some(Stamp {
        mtime_ms: meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0),
        size: meta.len(),
        sha256: hex_lower(&hasher.finalize()),
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn registry() -> &'static Mutex<HashMap<String, Stamp>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Stamp>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn version(path: &str) -> Option<String> {
    stamp(Path::new(path)).map(|stamp| stamp.sha256)
}

pub fn check_expected(name: &str, arguments: &serde_json::Value) -> Result<(), String> {
    if !matches!(name, "fs.write" | "fs.edit") {
        return Ok(());
    }
    let Some(expected) = arguments
        .get("expected_version")
        .and_then(serde_json::Value::as_str)
    else {
        return Ok(());
    };
    let Some(path) = arguments.get("path").and_then(serde_json::Value::as_str) else {
        return Ok(());
    };
    let expected = expected.strip_prefix("sha256:").unwrap_or(expected);
    let Some(current) = version(path) else {
        return Err(format!("[FS_STALE_VERSION] {path} does not exist"));
    };
    if current != expected {
        return Err(format!("[FS_STALE_VERSION] {path} changed; re-read it"));
    }
    Ok(())
}

pub fn record(session: &str, path: &str) {
    let Some(stamp) = stamp(Path::new(path)) else {
        return;
    };
    let mut map = registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.insert(format!("{session}:{path}"), stamp);
}

/// Post-call hook for the server: a successful read opens the file for writing,
/// and a successful write/edit leaves it observed at the new version. Without
/// the write/edit half, two consecutive writes to the same file would fail the
/// read-before-write check after the first one.
pub fn note_success(session: &str, name: &str, arguments: &serde_json::Value) {
    if !matches!(name, "fs.read" | "fs.write" | "fs.edit") {
        return;
    }
    let Some(path) = arguments.get("path").and_then(serde_json::Value::as_str) else {
        return;
    };
    record(session, path);
}

pub fn check(session: &str, name: &str, arguments: &serde_json::Value) -> Result<(), String> {
    if !matches!(name, "fs.write" | "fs.edit") {
        return Ok(());
    }
    let Some(path) = arguments.get("path").and_then(serde_json::Value::as_str) else {
        return Ok(());
    };
    // Creating a new file does not need a prior read.
    if !Path::new(path).exists() {
        return Ok(());
    }
    let Some(current) = stamp(Path::new(path)) else {
        return Ok(());
    };
    let map = registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match map.get(&format!("{session}:{path}")) {
        None => Err(format!("[FS_NOT_OBSERVED] read {path} before writing it")),
        Some(previous) if previous != &current => Err(format!(
            "[FS_STALE_VERSION] {path} changed since read; re-read it"
        )),
        Some(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_requires_a_recorded_read_and_detects_change() {
        let dir = std::env::temp_dir().join(format!("toold-observation-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "one").unwrap();
        let session = format!("s-{}", std::process::id());
        let args = serde_json::json!({"path": path.to_string_lossy(), "content": "x"});
        assert!(check(&session, "fs.write", &args)
            .unwrap_err()
            .contains("FS_NOT_OBSERVED"));
        record(&session, path.to_string_lossy().as_ref());
        assert!(check(&session, "fs.write", &args).is_ok());
        std::fs::write(&path, "two").unwrap();
        assert!(check(&session, "fs.write", &args)
            .unwrap_err()
            .contains("FS_STALE_VERSION"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The server calls `note_success` after each successful file tool: a read
    /// opens the file for writing and a write keeps it observed, so repeated
    /// writes in one session do not fail the read-before-write check.
    #[test]
    fn note_success_opens_and_keeps_files_observed() {
        let dir = std::env::temp_dir().join(format!("toold-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.txt");
        std::fs::write(&path, "one").unwrap();
        let path = path.to_string_lossy().to_string();
        let session = format!("s-note-{}", std::process::id());
        let read = serde_json::json!({"path": path});
        let write = serde_json::json!({"path": path, "content": "x"});

        assert!(check(&session, "fs.write", &write).is_err());
        note_success(&session, "fs.read", &read);
        assert!(check(&session, "fs.write", &write).is_ok());

        // Simulate the write landing on disk, then the post-write hook.
        std::fs::write(&path, "x").unwrap();
        note_success(&session, "fs.write", &write);
        assert!(check(&session, "fs.write", &write).is_ok());
        // A tool other than fs.read/write/edit never records.
        note_success(&session, "fs.list", &read);
        assert!(check(&session, "fs.write", &write).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
