//! Storage tools implemented by the harnessd storage manager.
//!
//! The `storage.*` tools run in the toold daemon but delegate to the control
//! socket so that checkpoints, quotas and paths stay under one authority
//! (harnessd). Restore/cleanup remain approval-gated in the agentd pipeline.

use serde_json::Value;
use std::process::Command;

fn harnessctl(args: &[&str]) -> Result<String, String> {
    let output = Command::new("/usr/bin/harnessctl")
        .args(["storage"])
        .args(args)
        .output()
        .map_err(|err| format!("run harnessctl storage: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn status() -> Result<String, String> {
    harnessctl(&["status"])
}

pub fn list() -> Result<String, String> {
    harnessctl(&["list"])
}

pub fn checkpoint(name: Option<&str>) -> Result<String, String> {
    if let Some(name) = name {
        validate_name(name)?;
        harnessctl(&["checkpoint", "--name", name])
    } else {
        harnessctl(&["checkpoint"])
    }
}

pub fn cleanup(arguments: &Value) -> Result<String, String> {
    let keep = arguments
        .get("keep")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(0, 100)
        .to_string();
    harnessctl(&["cleanup", "--keep", &keep])
}

pub fn restore(name: &str) -> Result<String, String> {
    validate_name(name)?;
    harnessctl(&["restore", name])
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
