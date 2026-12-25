//! Minimal recurring prompt scheduler.
//!
//! Schedules are managed by the `schedule.*` tools and stored in
//! `/var/lib/harness/schedules.json`. The harnessd main loop advances due
//! entries and asks the default assistant to handle the prompt. Execution is
//! best-effort and never blocks the supervisor loop.

use crate::agent_manager::AgentManager;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEDULE_FILE: &str = "schedules.json";

pub fn default_state_dir() -> PathBuf {
    std::env::var("HARNESSOS_STATE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/var/lib/harness"))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn load(state_dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(state_dir.join(SCHEDULE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.get("schedules").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

fn save(state_dir: &Path, tasks: &[Value]) -> Result<(), String> {
    std::fs::create_dir_all(state_dir)
        .map_err(|err| format!("create {}: {err}", state_dir.display()))?;
    let path = state_dir.join(SCHEDULE_FILE);
    let tmp = state_dir.join(".schedules.json.tmp");
    std::fs::write(&tmp, json!({"schedules": tasks}).to_string())
        .map_err(|err| format!("write {}: {err}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|err| format!("rename schedule file: {err}"))
}

fn valid_schedule_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn valid_prompt(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains('\0') && value.chars().count() <= 16_000
}

/// Create one recurring prompt. The default agent is used unless the caller
/// names another installed agent; harnessd still owns the actual run.
pub fn create(state_dir: &Path, params: &Value, default_agent: &str) -> Result<Value, String> {
    let prompt = params
        .get("prompt")
        .and_then(Value::as_str)
        .ok_or_else(|| "schedule.create requires params.prompt".to_string())?;
    if !valid_prompt(prompt) {
        return Err("schedule.create requires a non-empty prompt (max 16000 chars)".to_string());
    }
    let every_s = params
        .get("every_s")
        .and_then(Value::as_u64)
        .ok_or_else(|| "schedule.create requires params.every_s".to_string())?
        .clamp(1, 86_400);
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("scheduled prompt");
    if name.chars().count() > 120 || name.contains('\0') {
        return Err("schedule name is too long (max 120 chars)".to_string());
    }
    let agent = params
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|agent| !agent.is_empty())
        .unwrap_or(default_agent);
    if agent.is_empty()
        || agent.len() > 64
        || !agent
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(format!("invalid schedule agent '{agent}'"));
    }
    let now = now_ms();
    let id = format!("sch-{now}-{}", std::process::id());
    let task = json!({
        "id": id,
        "name": name,
        "agent": agent,
        "prompt": prompt,
        "every_s": every_s,
        "next_ms": now.saturating_add(every_s * 1000),
        "active": true,
        "last_run_ms": Value::Null,
        "last_result": Value::Null,
    });
    let mut tasks = load(state_dir);
    tasks.push(task.clone());
    save(state_dir, &tasks)?;
    Ok(task)
}

/// Enable/disable one schedule. Without `active` the current state is flipped.
pub fn toggle(state_dir: &Path, params: &Value) -> Result<Value, String> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "schedule.toggle requires params.id".to_string())?;
    if !valid_schedule_id(id) {
        return Err(format!("invalid schedule id '{id}'"));
    }
    let requested = params.get("active").and_then(Value::as_bool);
    let mut tasks = load(state_dir);
    let now = now_ms();
    let mut updated = None;
    for task in &mut tasks {
        if task.get("id").and_then(Value::as_str) != Some(id) {
            continue;
        }
        let current = task.get("active").and_then(Value::as_bool).unwrap_or(false);
        let active = requested.unwrap_or(!current);
        task["active"] = json!(active);
        if active && !current {
            let every = task
                .get("every_s")
                .and_then(Value::as_u64)
                .unwrap_or(60)
                .max(1);
            task["next_ms"] = json!(now.saturating_add(every * 1000));
        }
        updated = Some(task.clone());
        break;
    }
    let Some(updated) = updated else {
        return Err(format!("unknown schedule: {id}"));
    };
    save(state_dir, &tasks)?;
    Ok(json!({"schedule": updated, "id": id}))
}

/// Remove one schedule by id.
pub fn remove(state_dir: &Path, params: &Value) -> Result<Value, String> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "schedule.remove requires params.id".to_string())?;
    if !valid_schedule_id(id) {
        return Err(format!("invalid schedule id '{id}'"));
    }
    let mut tasks = load(state_dir);
    let before = tasks.len();
    tasks.retain(|task| task.get("id").and_then(Value::as_str) != Some(id));
    if tasks.len() == before {
        return Err(format!("unknown schedule: {id}"));
    }
    save(state_dir, &tasks)?;
    Ok(json!({"deleted": id}))
}

pub fn list_json(state_dir: &Path) -> Value {
    json!({ "schedules": load(state_dir) })
}

/// Submit one prompt to the default assistant without touching next_ms.
pub fn run_prompt(assistant: &Arc<Mutex<AgentManager>>, prompt: &str) {
    let assistant = Arc::clone(assistant);
    let prompt = prompt.to_string();
    std::thread::spawn(move || {
        let (socket, session) = {
            let Ok(mut manager) = assistant.lock() else {
                return;
            };
            let id = manager.default_agent().clone();
            let session = match manager.create_session_model(&id, None) {
                Ok(session) => session,
                Err(err) => {
                    eprintln!("harnessd: scheduled session failed: {err}");
                    return;
                }
            };
            (manager.worker_socket(&id), session)
        };
        let socket = match socket {
            Ok(socket) => socket,
            Err(err) => {
                eprintln!("harnessd: scheduled prompt failed: {err}");
                return;
            }
        };
        if let Err(err) =
            crate::agent_manager::rpc_chat_session(&socket, &prompt, None, Some(&session))
        {
            eprintln!("harnessd: scheduled prompt failed: {err}");
        }
    });
}

/// Advance due schedules and submit prompts to the default assistant.
pub fn tick(assistant: &Arc<Mutex<AgentManager>>, state_dir: &Path) {
    let mut tasks = load(state_dir);
    if tasks.is_empty() {
        return;
    }
    let now = now_ms();
    let mut changed = false;
    let mut due = Vec::new();
    let default_agent = {
        let Ok(manager) = assistant.lock() else {
            return;
        };
        manager.default_agent().as_str().to_string()
    };
    for task in &mut tasks {
        if task.get("active").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(next) = task.get("next_ms").and_then(Value::as_u64) else {
            continue;
        };
        if next > now {
            continue;
        }
        let every = task
            .get("every_s")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .max(1);
        let owner = task.get("agent").and_then(Value::as_str).unwrap_or("");
        if owner.is_empty() || owner == default_agent {
            if let Some(prompt) = task.get("prompt").and_then(Value::as_str) {
                due.push(prompt.to_string());
            }
            task["next_ms"] = json!(now.saturating_add(every * 1000));
            task["last_run_ms"] = json!(now);
            task["last_result"] = json!("submitted");
            changed = true;
        }
    }
    if changed {
        let _ = save(state_dir, &tasks);
    }
    for prompt in due {
        run_prompt(assistant, &prompt);
    }
}
