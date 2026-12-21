//! Read-only audit tools (logd MVP).

use serde_json::{json, Value};

const AUDIT_FILE: &str = "/var/lib/harness/audit.jsonl";

pub fn verify() -> Result<String, String> {
    let report = harnessos_audit::verify(std::path::Path::new(AUDIT_FILE))?;
    Ok(json!({
        "events": report.events,
        "ok": report.ok,
        "error": report.error,
    })
    .to_string())
}

pub fn tail(arguments: &Value) -> Result<String, String> {
    let limit = arguments
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 200) as usize;
    let events = harnessos_audit::read_events(std::path::Path::new(AUDIT_FILE))?;
    let start = events.len().saturating_sub(limit);
    Ok(json!({"events": events[start..].to_vec()}).to_string())
}

pub fn rotate() -> Result<String, String> {
    let output = std::process::Command::new("/usr/bin/harnessctl")
        .args(["logs", "--rotate"])
        .output()
        .map_err(|err| format!("run harnessctl: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn export() -> Result<String, String> {
    let events = harnessos_audit::read_events(std::path::Path::new(AUDIT_FILE))?;
    Ok(json!({"events": events}).to_string())
}
