//! Storage tools backed by the existing checkpoint CLI.
//!
//! This is the operational MVP for the `stored` phase: status/list and
//! checkpoint/restore. Destructive restore is approval-gated in `harness.toml`;
//! the system-agent wrapper (caps/reflex loop) remains a later phase.

use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

const CHECKPOINT_DIR: &str = "/var/lib/harness/checkpoints";

fn harnessctl(args: &[&str]) -> Result<String, String> {
    let output = Command::new("/usr/bin/harnessctl")
        .args(args)
        .output()
        .map_err(|err| format!("run harnessctl: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn checkpoints() -> Vec<String> {
    std::fs::read_dir(CHECKPOINT_DIR)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .filter_map(|entry| entry.file_name().to_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn status() -> Result<String, String> {
    let work = Path::new("/work");
    let size = dir_size(work);
    let list = checkpoints();
    Ok(json!({
        "checkpoint_dir": CHECKPOINT_DIR,
        "checkpoints": list.len(),
        "work_bytes": size,
        "degraded": false,
    })
    .to_string())
}

pub fn list() -> Result<String, String> {
    Ok(json!({"checkpoints": checkpoints()}).to_string())
}

pub fn checkpoint(name: Option<&str>) -> Result<String, String> {
    let mut args = vec!["checkpoint", "create"];
    if let Some(name) = name {
        validate_name(name)?;
        args.push("--name");
        args.push(name);
    }
    let output = harnessctl(&args)?;
    Ok(output.trim().to_string())
}

pub fn cleanup(arguments: &Value) -> Result<String, String> {
    let keep = arguments
        .get("keep")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(0, 100) as usize;
    let mut entries: Vec<(std::time::SystemTime, std::path::PathBuf)> =
        std::fs::read_dir(CHECKPOINT_DIR)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.path().is_dir())
                    .filter_map(|entry| {
                        let modified = entry.metadata().ok()?.modified().ok()?;
                        Some((modified, entry.path()))
                    })
                    .collect()
            })
            .unwrap_or_default();
    entries.sort_by_key(|(modified, _)| *modified);
    let remove_count = entries.len().saturating_sub(keep);
    let mut removed = Vec::new();
    for (_, path) in entries.into_iter().take(remove_count) {
        if std::fs::remove_dir_all(&path).is_ok() {
            if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                removed.push(name.to_string());
            }
        }
    }
    Ok(json!({"removed": removed, "kept": keep}).to_string())
}

pub fn restore(name: &str) -> Result<String, String> {
    validate_name(name)?;
    let output = harnessctl(&["checkpoint", "restore", name, "--force"])?;
    Ok(output.trim().to_string())
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("invalid checkpoint name".to_string());
    }
    Ok(())
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            total = total.saturating_add(dir_size(&entry.path()));
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

#[allow(dead_code)]
fn _unused(_: &Value) {}
