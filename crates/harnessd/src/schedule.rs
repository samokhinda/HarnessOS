//! Minimal recurring prompt scheduler.
//!
//! Schedules are managed by the `schedule.*` tools and stored in
//! `/var/lib/harness/schedules.json`. The harnessd main loop advances due
//! entries and asks the default assistant to handle the prompt. Execution is
//! best-effort and never blocks the supervisor loop.

use crate::agent_manager::AgentManager;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEDULE_FILE: &str = "schedules.json";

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

fn save(state_dir: &Path, tasks: &[Value]) {
    let path = state_dir.join(SCHEDULE_FILE);
    let tmp = state_dir.join(".schedules.json.tmp");
    if std::fs::write(&tmp, json!({"schedules": tasks}).to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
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
            changed = true;
        }
    }
    if changed {
        save(state_dir, &tasks);
    }
    for prompt in due {
        run_prompt(assistant, &prompt);
    }
}
