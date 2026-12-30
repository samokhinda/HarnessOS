//! JSON-RPC 2.0 control API for `harnessd` (unix socket).
//!
//! Methods:
//!   - `status` — pid, uptime, config, model, services, LLM readiness;
//!   - `health` — liveness only;
//!   - `stop`   — request a graceful shutdown (handled by the main loop).

use crate::agent_manager::AgentManager;
use crate::services::Supervisor;
use harnessos_agent_core::AgentId;
use harnessos_config::Config;
use harnessos_llm::{LlmState, SharedLlmState};
use harnessos_packages::TrustStore;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct ControlState {
    pub started: Instant,
    pub config_path: String,
    pub config: Config,
    pub model: Mutex<harnessos_config::ModelConfig>,
    pub supervisor: Arc<Mutex<Supervisor>>,
    pub assistant: Arc<Mutex<AgentManager>>,
    pub llm: SharedLlmState,
    /// Per-agent audit.append rate buckets: agent id -> (window start ms, count).
    pub audit_rate: Mutex<HashMap<String, (u64, u32)>>,
    pub storage: Arc<Mutex<crate::storage::StorageManager>>,
    pub app_services: Arc<Mutex<crate::app_services::AppServiceManager>>,
    pub runtime: Arc<Mutex<crate::runtime::RuntimeManager>>,
}

pub struct ControlReply {
    pub payload: String,
}

fn audit_package(state: &ControlState, event: &str, detail: Value) {
    if let Ok(assistant) = state.assistant.lock() {
        let _ = assistant.audit_event("system", event, detail);
    }
}

fn valid_service_name(name: &str) -> bool {
    name.len() >= 2
        && name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.ends_with('-')
}

fn reconcile_services(state: &ControlState, agent: &AgentId, desired: bool) {
    let specs = match state.assistant.lock() {
        Ok(manager) => manager.service_specs(agent),
        Err(_) => Vec::new(),
    };
    if let Ok(mut manager) = state.app_services.lock() {
        let _ = manager.reconcile(agent, &specs, desired);
    }
}

pub fn handle_line(line: &str, state: &ControlState) -> ControlReply {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => return reply(error(Value::Null, -32700, format!("parse error: {err}"))),
    };

    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");

    match method {
        "status" => reply(ok(id, status_payload(state))),
        "health" => reply(ok(
            id,
            json!({
                "status": "ok",
                "uptime_s": state.started.elapsed().as_secs(),
            }),
        )),
        "stop" => {
            // Kill switch: stop all services but keep harnessd alive, so it can
            // stay under pid1 supervision and be restarted with `start`.
            if let Ok(mut supervisor) = state.supervisor.lock() {
                supervisor.stop_all();
            }
            if let Ok(mut assistant) = state.assistant.lock() {
                let _ = assistant.stop();
            }
            reply(ok(
                id,
                json!({
                    "stopped": true,
                    "running": running_count(state),
                }),
            ))
        }
        "restart" => {
            // Stop supervised children before exiting. Otherwise llama-server
            // survives as an orphan, keeps port 8081 and the old model, and the
            // respawned harnessd cannot apply a model switch.
            if let Ok(mut supervisor) = state.supervisor.lock() {
                supervisor.stop_all();
            }
            if let Ok(mut assistant) = state.assistant.lock() {
                let _ = assistant.stop();
            }
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(300));
                std::process::exit(0);
            });
            reply(ok(id, json!({ "restarting": true })))
        }
        "start" => {
            if let Ok(mut supervisor) = state.supervisor.lock() {
                supervisor.start_all();
            }
            if let Ok(mut assistant) = state.assistant.lock() {
                let _ = assistant.start();
            }
            reply(ok(
                id,
                json!({
                    "started": true,
                    "running": running_count(state),
                }),
            ))
        }
        "storage.status" => match state.storage.lock() {
            Ok(storage) => match storage.status() {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            },
            Err(_) => reply(error(
                id,
                -32000,
                "storage manager lock poisoned".to_string(),
            )),
        },
        "storage.list" => match state.storage.lock() {
            Ok(storage) => match storage.list() {
                Ok(names) => reply(ok(id, json!({"checkpoints": names}))),
                Err(err) => reply(error(id, -32000, err)),
            },
            Err(_) => reply(error(
                id,
                -32000,
                "storage manager lock poisoned".to_string(),
            )),
        },
        "storage.checkpoint" => {
            let name = request
                .get("params")
                .and_then(|params| params.get("name"))
                .and_then(Value::as_str);
            match state.storage.lock() {
                Ok(storage) => match storage.checkpoint(name) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "storage manager lock poisoned".to_string(),
                )),
            }
        }
        "storage.restore" => {
            let Some(name) = request
                .get("params")
                .and_then(|params| params.get("name"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "storage.restore requires params.name".to_string(),
                ));
            };
            match state.storage.lock() {
                Ok(storage) => match storage.restore(name) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "storage manager lock poisoned".to_string(),
                )),
            }
        }
        "storage.cleanup" => {
            let keep = request
                .get("params")
                .and_then(|params| params.get("keep"))
                .and_then(Value::as_u64)
                .unwrap_or(5);
            match state.storage.lock() {
                Ok(storage) => match storage.cleanup(keep) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "storage manager lock poisoned".to_string(),
                )),
            }
        }
        "schedule.list" | "schedule.status" => reply(ok(
            id,
            crate::schedule::list_json(&crate::schedule::default_state_dir()),
        )),
        "schedule.run-now" => {
            let Some(prompt) = request
                .get("params")
                .and_then(|params| params.get("prompt"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "schedule.run-now requires params.prompt".to_string(),
                ));
            };
            if prompt.trim().is_empty() || prompt.contains('\0') || prompt.chars().count() > 16_000
            {
                return reply(error(
                    id,
                    -32602,
                    "schedule.run-now requires a non-empty prompt (max 16000 chars)".to_string(),
                ));
            }
            crate::schedule::run_prompt(&state.assistant, prompt);
            audit_package(
                state,
                "schedule.run_now",
                json!({"prompt_chars": prompt.chars().count()}),
            );
            reply(ok(id, json!({ "accepted": true })))
        }
        "schedule.create" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let default_agent = state
                .assistant
                .lock()
                .map(|manager| manager.default_agent().as_str().to_string())
                .unwrap_or_else(|_| "a-assistant".to_string());
            match crate::schedule::create(
                &crate::schedule::default_state_dir(),
                &params,
                &default_agent,
            ) {
                Ok(task) => {
                    audit_package(
                        state,
                        "schedule.create",
                        json!({
                            "id": task.get("id"),
                            "name": task.get("name"),
                            "agent": task.get("agent"),
                            "every_s": task.get("every_s"),
                        }),
                    );
                    reply(ok(id, task))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "schedule.toggle" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            match crate::schedule::toggle(&crate::schedule::default_state_dir(), &params) {
                Ok(task) => {
                    audit_package(
                        state,
                        "schedule.toggle",
                        json!({
                            "id": task.get("id"),
                            "active": task.get("schedule").and_then(|s| s.get("active")),
                        }),
                    );
                    reply(ok(id, task))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "schedule.remove" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            match crate::schedule::remove(&crate::schedule::default_state_dir(), &params) {
                Ok(value) => {
                    audit_package(state, "schedule.remove", json!({"id": params.get("id")}));
                    reply(ok(id, value))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "service.start" | "service.stop" | "service.restart" | "services.start"
        | "services.stop" | "services.restart" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(agent_text) = params.get("agent").and_then(Value::as_str) else {
                return reply(error(id, -32602, format!("{method} requires params.agent")));
            };
            let Ok(agent_id) = AgentId::parse(agent_text) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return reply(error(id, -32602, format!("{method} requires params.name")));
            };
            if !valid_service_name(name) {
                return reply(error(id, -32602, format!("invalid service name '{name}'")));
            }
            let action = method.rsplit('.').next().unwrap_or("");
            let result = match state.app_services.lock() {
                Ok(mut manager) => match action {
                    "start" => manager.start_service(&agent_id, name),
                    "stop" => manager.stop_service(&agent_id, name),
                    "restart" => manager.restart_service(&agent_id, name),
                    _ => Err(format!("unknown service action '{action}'")),
                },
                Err(_) => Err("app service manager lock poisoned".to_string()),
            };
            match result {
                Ok(mut value) => {
                    if let Some(object) = value.as_object_mut() {
                        object.insert("action".to_string(), json!(action));
                    }
                    audit_package(
                        state,
                        "ui.service_action",
                        json!({
                            "action": action,
                            "agent": agent_id.as_str(),
                            "name": name,
                            "phase": value.get("phase").cloned().unwrap_or(Value::Null),
                            "result": "ok",
                        }),
                    );
                    reply(ok(id, value))
                }
                Err(err) => {
                    audit_package(
                        state,
                        "ui.service_action",
                        json!({
                            "action": action,
                            "agent": agent_id.as_str(),
                            "name": name,
                            "result": "denied",
                            "error": err,
                        }),
                    );
                    reply(error(id, -32000, err))
                }
            }
        }
        "services.list" => {
            let services = state
                .supervisor
                .lock()
                .map(|supervisor| {
                    supervisor
                        .status()
                        .get("services")
                        .cloned()
                        .unwrap_or_else(|| json!([]))
                })
                .unwrap_or_else(|_| json!([]));
            let system_agents: Vec<Value> = services
                .as_array()
                .into_iter()
                .flatten()
                .filter(|service| {
                    service
                        .get("name")
                        .and_then(Value::as_str)
                        .map(|name| name.starts_with("system-"))
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            let mut app_services = state
                .app_services
                .lock()
                .map(|manager| {
                    manager
                        .status()
                        .get("services")
                        .cloned()
                        .unwrap_or_else(|| json!([]))
                })
                .unwrap_or_else(|_| json!([]));
            let app_specs = state
                .assistant
                .lock()
                .map(|manager| manager.app_service_specs_json())
                .unwrap_or_else(|_| json!([]));
            if let Some(services) = app_services.as_array_mut() {
                for service in services {
                    let agent = service
                        .get("agent")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let name = service
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    service["log_agent"] = json!(agent);
                    service["log_name"] = json!(name);
                    let spec = app_specs
                        .as_array()
                        .and_then(|specs| {
                            specs.iter().find(|spec| {
                                spec.get("agent").and_then(Value::as_str) == Some(agent.as_str())
                                    && spec.get("name").and_then(Value::as_str)
                                        == Some(name.as_str())
                            })
                        })
                        .cloned();
                    if let Some(spec) = spec {
                        for field in [
                            "ports",
                            "expose",
                            "url",
                            "health_url",
                            "health_interval_s",
                            "log_agent",
                            "log_name",
                        ] {
                            if let Some(value) = spec.get(field) {
                                service[field] = value.clone();
                            }
                        }
                    }
                }
            }
            reply(ok(
                id,
                json!({
                    "services": services,
                    "system_agents": system_agents,
                    "app_services": app_services,
                    "app_specs": app_specs,
                    "lifecycle": "read-only",
                }),
            ))
        }
        "runtime.status" => match state.runtime.lock() {
            Ok(runtime) => reply(ok(id, runtime.status())),
            Err(_) => reply(error(
                id,
                -32000,
                "runtime manager lock poisoned".to_string(),
            )),
        },
        "runtime.install" => {
            let Some(path) = request
                .get("params")
                .and_then(|params| params.get("path"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "runtime.install requires params.path".to_string(),
                ));
            };
            let result = match state.runtime.lock() {
                Ok(mut runtime) => runtime.install_package(std::path::Path::new(path)),
                Err(_) => Err("runtime manager lock poisoned".to_string()),
            };
            match result {
                Ok(value) => {
                    audit_package(
                        state,
                        "package.verify",
                        json!({
                            "kind": "runtime",
                            "name": value["name"],
                            "version": value["version"],
                            "digest": value["digest"],
                            "key_id": value["key_id"],
                            "result": "ok",
                        }),
                    );
                    audit_package(
                        state,
                        "package.install",
                        json!({
                            "kind": "runtime",
                            "name": value["name"],
                            "version": value["version"],
                            "digest": value["digest"],
                            "key_id": value["key_id"],
                            "result": "installed",
                        }),
                    );
                    reply(ok(id, value))
                }
                Err(err) => {
                    audit_package(
                        state,
                        "package.verify",
                        json!({"kind": "runtime", "path": path, "result": "denied", "error": err}),
                    );
                    audit_package(
                        state,
                        "package.denied",
                        json!({"kind": "runtime", "path": path, "result": "denied", "error": err}),
                    );
                    reply(error(id, -32000, err))
                }
            }
        }
        "runtime.remove" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "runtime.remove requires params.name".to_string(),
                ));
            };
            let version = params.get("version").and_then(Value::as_str);
            let force = params
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !force {
                let users = match state.assistant.lock() {
                    Ok(manager) => manager.runtime_users(name, version.unwrap_or("")),
                    Err(_) => Vec::new(),
                };
                // A version-less removal affects every selected version; check
                // all installed versions too.
                let users = if users.is_empty() && version.is_none() {
                    match state.runtime.lock() {
                        Ok(runtime) => {
                            let versions =
                                runtime.installed().get(name).cloned().unwrap_or_default();
                            versions
                                .iter()
                                .flat_map(|version| match state.assistant.lock() {
                                    Ok(manager) => manager.runtime_users(name, version),
                                    Err(_) => Vec::new(),
                                })
                                .collect()
                        }
                        Err(_) => Vec::new(),
                    }
                } else {
                    users
                };
                if !users.is_empty() {
                    return reply(error(
                        id,
                        -32000,
                        format!(
                            "runtime '{name}' is required by {}; use force to remove",
                            users.join(", ")
                        ),
                    ));
                }
            }
            let result = match state.runtime.lock() {
                Ok(mut runtime) => runtime.remove(name, version),
                Err(_) => Err("runtime manager lock poisoned".to_string()),
            };
            match result {
                Ok(value) => {
                    audit_package(
                        state,
                        "package.remove",
                        json!({"kind": "runtime", "name": name, "version": value["version"], "result": "removed"}),
                    );
                    reply(ok(id, value))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "runtime.rollback" => {
            let Some(name) = request
                .get("params")
                .and_then(|params| params.get("name"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "runtime.rollback requires params.name".to_string(),
                ));
            };
            let result = match state.runtime.lock() {
                Ok(mut runtime) => runtime.rollback(name),
                Err(_) => Err("runtime manager lock poisoned".to_string()),
            };
            match result {
                Ok(value) => {
                    audit_package(
                        state,
                        "package.rollback",
                        json!({"kind": "runtime", "name": name, "version": value["version"], "result": "rolled_back"}),
                    );
                    reply(ok(id, value))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "pkg.tool" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(action) = params.get("action").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "pkg.tool requires params.action".to_string(),
                ));
            };
            let argument = if matches!(action, "install" | "update") {
                params.get("path").and_then(Value::as_str)
            } else {
                params.get("name").and_then(Value::as_str)
            };
            let Some(argument) = argument else {
                return reply(error(
                    id,
                    -32602,
                    format!(
                        "pkg.tool {action} requires {}",
                        if matches!(action, "install" | "update") {
                            "params.path"
                        } else {
                            "params.name"
                        }
                    ),
                ));
            };
            if !matches!(action, "install" | "update" | "remove" | "rollback") {
                return reply(error(
                    id,
                    -32602,
                    format!("unknown pkg.tool action '{action}'"),
                ));
            }
            let binary = std::env::var("HARNESSOS_TOOLD_BIN")
                .unwrap_or_else(|_| "/usr/lib/harness/toold".to_string());
            let output = Command::new(&binary).arg(action).arg(argument).output();
            match output {
                Ok(output) if output.status.success() => {
                    let text = format!(
                        "{}{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                    audit_package(
                        state,
                        "package.verify",
                        json!({"kind": "tool", "name": argument, "result": "ok"}),
                    );
                    audit_package(
                        state,
                        &format!(
                            "package.{}",
                            if action == "install" {
                                "install"
                            } else {
                                action
                            }
                        ),
                        json!({
                            "kind": "tool",
                            "name": argument,
                            "result": "ok",
                            "output": text.trim(),
                        }),
                    );
                    reply(ok(
                        id,
                        json!({"action": action, "result": "ok", "output": text.trim()}),
                    ))
                }
                Ok(output) => {
                    let text = format!(
                        "{}{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                    audit_package(
                        state,
                        "package.verify",
                        json!({"kind": "tool", "action": action, "name": argument, "result": "denied", "error": text.trim()}),
                    );
                    audit_package(
                        state,
                        "package.denied",
                        json!({"kind": "tool", "action": action, "name": argument, "result": "denied", "error": text.trim()}),
                    );
                    reply(error(id, -32000, text.trim().to_string()))
                }
                Err(err) => reply(error(id, -32000, format!("cannot run {binary}: {err}"))),
            }
        }
        "trust.status" => {
            let trust = TrustStore::default_store();
            reply(ok(id, trust.status()))
        }
        "trust.list" => {
            let trust = TrustStore::default_store();
            reply(ok(id, json!({"keys": trust.list()})))
        }
        "trust.revoke" | "trust.unrevoke" => {
            let Some(key_id) = request
                .get("params")
                .and_then(|params| params.get("key_id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    format!("{method} requires params.key_id"),
                ));
            };
            let trust = TrustStore::default_store();
            let result = if method == "trust.revoke" {
                trust.revoke(key_id)
            } else {
                trust.unrevoke(key_id)
            };
            match result {
                Ok(()) => {
                    audit_package(
                        state,
                        if method == "trust.revoke" {
                            "trust.revoke"
                        } else {
                            "trust.unrevoke"
                        },
                        json!({"key_id": key_id, "result": "ok"}),
                    );
                    reply(ok(
                        id,
                        json!({"key_id": key_id, "revoked": method == "trust.revoke"}),
                    ))
                }
                Err(err) => reply(error(id, -32000, err.to_string())),
            }
        }
        "trust.add" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let (Some(key_id), Some(public_key)) = (
                params.get("key_id").and_then(Value::as_str),
                params.get("public_key").and_then(Value::as_str),
            ) else {
                return reply(error(
                    id,
                    -32602,
                    "trust.add requires params.key_id and params.public_key".to_string(),
                ));
            };
            let trust = TrustStore::default_store();
            match trust.add_key(key_id, public_key) {
                Ok(()) => {
                    audit_package(
                        state,
                        "trust.add",
                        json!({"key_id": key_id, "result": "ok"}),
                    );
                    reply(ok(id, json!({"key_id": key_id, "added": true})))
                }
                Err(err) => reply(error(id, -32000, err.to_string())),
            }
        }
        "trust.rotate" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let (Some(old_key), Some(new_key), Some(public_key)) = (
                params.get("old_key_id").and_then(Value::as_str),
                params.get("new_key_id").and_then(Value::as_str),
                params.get("public_key").and_then(Value::as_str),
            ) else {
                return reply(error(
                    id,
                    -32602,
                    "trust.rotate requires old_key_id, new_key_id and public_key".to_string(),
                ));
            };
            let revoke_old = params
                .get("revoke_old")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let trust = TrustStore::default_store();
            match trust.rotate(old_key, new_key, public_key, revoke_old) {
                Ok(value) => {
                    audit_package(state, "trust.rotate", value.clone());
                    reply(ok(id, value))
                }
                Err(err) => reply(error(id, -32000, err.to_string())),
            }
        }
        "agent.default" => match state.assistant.lock() {
            Ok(manager) => reply(ok(id, json!({"id": manager.default_agent().as_str()}))),
            Err(_) => reply(error(id, -32000, "agent manager lock poisoned".to_string())),
        },
        "agent.list" => match state.assistant.lock() {
            Ok(assistant) => reply(ok(id, json!({ "agents": assistant.list_json() }))),
            Err(_) => reply(error(
                id,
                -32000,
                "assistant registry lock poisoned".to_string(),
            )),
        },
        "agent.inspect" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.inspect requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            match state.assistant.lock() {
                Ok(assistant) => match assistant.inspect_json(&agent_id) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32004, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "memory.list" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let scope = params.get("scope").and_then(Value::as_str);
            let query = params
                .get("q")
                .and_then(Value::as_str)
                .or_else(|| params.get("query").and_then(Value::as_str));
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            match state.assistant.lock() {
                Ok(manager) => {
                    let id_value = params.get("agent").and_then(Value::as_str);
                    let agent_id = match id_value {
                        Some(value) => match AgentId::parse(value) {
                            Ok(id) => id,
                            Err(_) => {
                                return reply(error(id, -32602, "invalid agent id".to_string()))
                            }
                        },
                        None => manager.default_agent().clone(),
                    };
                    match manager.memory_list_json(&agent_id, scope, query, limit) {
                        Ok(value) => reply(ok(id, value)),
                        Err(err) => reply(error(id, -32004, err)),
                    }
                }
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "memory.show" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(cell_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "memory.show requires params.id".to_string(),
                ));
            };
            match state.assistant.lock() {
                Ok(manager) => {
                    let agent_id = match params.get("agent").and_then(Value::as_str) {
                        Some(value) => match AgentId::parse(value) {
                            Ok(id) => id,
                            Err(_) => {
                                return reply(error(id, -32602, "invalid agent id".to_string()))
                            }
                        },
                        None => manager.default_agent().clone(),
                    };
                    match manager.memory_show_json(&agent_id, cell_id) {
                        Ok(value) => reply(ok(id, value)),
                        Err(err) => reply(error(id, -32004, err)),
                    }
                }
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "memory.stats" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            match state.assistant.lock() {
                Ok(manager) => {
                    let agent_id = match params.get("agent").and_then(Value::as_str) {
                        Some(value) => match AgentId::parse(value) {
                            Ok(id) => id,
                            Err(_) => {
                                return reply(error(id, -32602, "invalid agent id".to_string()))
                            }
                        },
                        None => manager.default_agent().clone(),
                    };
                    match manager.memory_stats_json(&agent_id) {
                        Ok(value) => reply(ok(id, value)),
                        Err(err) => reply(error(id, -32004, err)),
                    }
                }
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "memory.evict" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let scope = params
                .get("scope")
                .and_then(Value::as_str)
                .unwrap_or("session");
            let keep = params.get("keep").and_then(Value::as_u64).unwrap_or(50) as usize;
            match state.assistant.lock() {
                Ok(manager) => {
                    let agent_id = match params.get("agent").and_then(Value::as_str) {
                        Some(value) => match AgentId::parse(value) {
                            Ok(id) => id,
                            Err(_) => {
                                return reply(error(id, -32602, "invalid agent id".to_string()))
                            }
                        },
                        None => manager.default_agent().clone(),
                    };
                    match manager.memory_evict_json(&agent_id, scope, keep) {
                        Ok(value) => reply(ok(id, value)),
                        Err(err) => reply(error(id, -32004, err)),
                    }
                }
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.settings" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.settings requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            match state.assistant.lock() {
                Ok(manager) => match manager.settings_json(&agent_id) {
                    Ok(mut value) => {
                        if let Some(object) = value.as_object_mut() {
                            object.insert(
                                "global_pinned".to_string(),
                                json!(state.config.tools_pinned),
                            );
                            object.insert(
                                "global_tools_enabled".to_string(),
                                json!(state.config.tools_enabled),
                            );
                        }
                        reply(ok(id, value))
                    }
                    Err(err) => reply(error(id, -32004, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.network.get" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.network.get requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            match state.assistant.lock() {
                Ok(manager) => match manager.network_get(&agent_id) {
                    Ok(mut value) => {
                        if let Some(object) = value.as_object_mut() {
                            object.insert(
                                "global_allow_net".to_string(),
                                json!(state.config.allow_net),
                            );
                        }
                        reply(ok(id, value))
                    }
                    Err(err) => reply(error(id, -32004, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.network.set" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.network.set requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Some(entries) = params.get("network").and_then(Value::as_array) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.network.set requires params.network array".to_string(),
                ));
            };
            let mut network: Vec<String> = Vec::new();
            for entry in entries {
                let Some(text) = entry.as_str() else {
                    return reply(error(
                        id,
                        -32602,
                        "agent.network.set network entries must be strings".to_string(),
                    ));
                };
                network.push(text.to_string());
            }
            match state.assistant.lock() {
                Ok(mut manager) => match manager.network_set(&agent_id, &network) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "skills.catalog" => {
            let skills: Vec<Value> = crate::agent_manager::available_skills()
                .into_iter()
                .map(|mut item| {
                    let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                    let editable = std::path::Path::new("/var/lib/harness/skills")
                        .join(name)
                        .join("SKILL.md")
                        .is_file();
                    if let Some(object) = item.as_object_mut() {
                        object.insert("editable".to_string(), json!(editable));
                    }
                    item
                })
                .collect();
            reply(ok(id, json!({"skills": skills})))
        }
        "skills.save" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "skills.save requires params.name".to_string(),
                ));
            };
            if name.is_empty()
                || name.len() > 64
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                return reply(error(id, -32602, "invalid skill name".to_string()));
            }
            let description = params
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let body = params.get("content").and_then(Value::as_str).unwrap_or("");
            if body.trim().is_empty() {
                return reply(error(
                    id,
                    -32602,
                    "skills.save requires params.content".to_string(),
                ));
            }
            if body.len() > 64 * 1024 || description.len() > 512 {
                return reply(error(
                    id,
                    -32602,
                    "skill content or description is too large".to_string(),
                ));
            }
            if body.contains('\0') || description.contains('\n') || description.contains('\r') {
                return reply(error(id, -32602, "invalid skill text".to_string()));
            }
            let document =
                format!("---\nname: {name}\ndescription: {description}\n---\n\n{body}\n");
            let dir = std::path::Path::new("/var/lib/harness/skills").join(name);
            if let Err(err) = std::fs::create_dir_all(&dir) {
                return reply(error(id, -32000, format!("create skill dir: {err}")));
            }
            let path = dir.join("SKILL.md");
            let tmp = dir.join(".SKILL.md.tmp");
            if let Err(err) = (|| -> std::io::Result<()> {
                let mut file = std::fs::File::create(&tmp)?;
                std::io::Write::write_all(&mut file, document.as_bytes())?;
                file.sync_all()?;
                std::fs::set_permissions(
                    &tmp,
                    std::os::unix::fs::PermissionsExt::from_mode(0o644),
                )?;
                std::fs::rename(&tmp, &path)?;
                if let Ok(dir) = std::fs::File::open(&dir) {
                    let _ = dir.sync_all();
                }
                Ok(())
            })() {
                return reply(error(id, -32000, format!("write skill: {err}")));
            }
            audit_package(
                state,
                "skill.save",
                json!({"name": name, "description": description, "result": "ok"}),
            );
            reply(ok(id, json!({"name": name, "editable": true})))
        }
        "skills.delete" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "skills.delete requires params.name".to_string(),
                ));
            };
            if name.is_empty()
                || name.len() > 64
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                return reply(error(id, -32602, "invalid skill name".to_string()));
            }
            let dir = std::path::Path::new("/var/lib/harness/skills").join(name);
            if !dir.join("SKILL.md").is_file() {
                return reply(error(
                    id,
                    -32004,
                    "skill is not a user-editable skill".to_string(),
                ));
            }
            if let Err(err) = std::fs::remove_dir_all(&dir) {
                return reply(error(id, -32000, format!("remove skill: {err}")));
            }
            audit_package(state, "skill.delete", json!({"name": name, "result": "ok"}));
            reply(ok(id, json!({"name": name, "deleted": true})))
        }
        "agent.policy.get" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.policy.get requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let result = {
                let Ok(manager) = state.assistant.lock() else {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ));
                };
                crate::developer::policy_json(manager.state_root(), agent_id.as_str())
            };
            match result {
                Ok(policy) => reply(ok(id, json!({"id": agent_id.as_str(), "policy": policy}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.policy.set" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.policy.set requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Some(policy) = params.get("policy") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.policy.set requires params.policy".to_string(),
                ));
            };
            let result = {
                let Ok(manager) = state.assistant.lock() else {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ));
                };
                crate::developer::set_policy_json(manager.state_root(), agent_id.as_str(), policy)
                    .map(|stored| {
                        let _ = manager.audit_event(
                            "agent",
                            "agent.policy",
                            json!({"id": agent_id.as_str(), "policy": stored}),
                        );
                        stored
                    })
            };
            match result {
                Ok(policy) => reply(ok(id, json!({"id": agent_id.as_str(), "policy": policy}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.skills.get" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.skills.get requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            match state.assistant.lock() {
                Ok(manager) => match manager.skills_get(&agent_id) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32004, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.skills.set" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.skills.set requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Some(entries) = params.get("skills").and_then(Value::as_array) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.skills.set requires params.skills array".to_string(),
                ));
            };
            let mut skills: Vec<String> = Vec::new();
            for entry in entries {
                let Some(text) = entry.as_str() else {
                    return reply(error(
                        id,
                        -32602,
                        "agent.skills.set entries must be strings".to_string(),
                    ));
                };
                skills.push(text.to_string());
            }
            match state.assistant.lock() {
                Ok(mut manager) => match manager.skills_set(&agent_id, &skills) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.pinned" | "agent.pin" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.pinned requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let mut manager = match state.assistant.lock() {
                Ok(manager) => manager,
                Err(_) => {
                    return reply(error(id, -32000, "agent manager lock poisoned".to_string()))
                }
            };
            if params.get("pinned").is_none() {
                return reply(ok(
                    id,
                    json!({
                        "id": agent_id.as_str(),
                        "pinned": manager.settings_json(&agent_id).ok().and_then(|value| value.get("pinned").cloned()).unwrap_or(Value::Null),
                    }),
                ));
            }
            let pinned = match params.get("pinned") {
                Some(Value::Null) => None,
                Some(Value::Array(items)) => {
                    let mut names = Vec::new();
                    for item in items {
                        let Some(name) = item.as_str() else {
                            return reply(error(
                                id,
                                -32602,
                                "agent.pinned names must be strings".to_string(),
                            ));
                        };
                        names.push(name.to_string());
                    }
                    Some(names)
                }
                Some(_) => {
                    return reply(error(
                        id,
                        -32602,
                        "agent.pinned expects an array or null".to_string(),
                    ))
                }
                None => unreachable!(),
            };
            match manager.set_agent_pinned(&agent_id, pinned) {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32004, err)),
            }
        }
        "agent.default_model.set" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.default_model.set requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let profile = request
                .get("params")
                .and_then(|params| params.get("profile"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if profile.is_empty() {
                return reply(error(
                    id,
                    -32602,
                    "agent.default_model.set requires params.profile".to_string(),
                ));
            }
            match state.assistant.lock() {
                Ok(mut manager) => match manager.set_agent_default_model(&agent_id, profile) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "session.create" | "session.model.get" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("agent"))
                .and_then(Value::as_str)
            else {
                return reply(error(id, -32602, format!("{method} requires params.agent")));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let session = request
                .get("params")
                .and_then(|params| params.get("session"))
                .and_then(Value::as_str);
            match state.assistant.lock() {
                Ok(mut manager) => {
                    let result = if method == "session.create" {
                        manager.create_session_model(&agent_id, session)
                    } else {
                        match session {
                            Some(session) => manager.session_model_get(&agent_id, session),
                            None => Err("session.model.get requires params.session".to_string()),
                        }
                    };
                    match result {
                        Ok(value) => reply(ok(id, value)),
                        Err(err) => reply(error(id, -32000, err)),
                    }
                }
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "session.model.set" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("agent"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "session.model.set requires params.agent".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Some(session) = request
                .get("params")
                .and_then(|params| params.get("session"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "session.model.set requires params.session".to_string(),
                ));
            };
            let profile = request
                .get("params")
                .and_then(|params| params.get("profile"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if profile.is_empty() {
                return reply(error(
                    id,
                    -32602,
                    "session.model.set requires params.profile".to_string(),
                ));
            }
            match state.assistant.lock() {
                Ok(mut manager) => match manager.session_model_set(&agent_id, session, profile) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.update" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.update requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let settings = request
                .get("params")
                .and_then(|params| params.get("settings"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            match state.assistant.lock() {
                Ok(mut manager) => match manager.update_local_agent(&agent_id, &settings) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32000, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.ui" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(id, -32602, "agent.ui requires params.id".to_string()));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            match state.assistant.lock() {
                Ok(manager) => match manager.ui_json(&agent_id) {
                    Ok(value) => reply(ok(id, value)),
                    Err(err) => reply(error(id, -32004, err)),
                },
                Err(_) => reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                )),
            }
        }
        "agent.ui.validate" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.validate requires params".to_string(),
                ));
            };
            let Some(ui_value) = params.get("ui") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.validate requires params.ui".to_string(),
                ));
            };
            let tools: Vec<String> = params
                .get("tools")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            match harnessos_agent_ui::UiSpec::from_json(ui_value) {
                Ok(ui) => match ui.validate(&tools) {
                    Ok(()) => reply(ok(id, json!({"valid": true}))),
                    Err(err) => reply(ok(id, json!({"valid": false, "error": err.to_string()}))),
                },
                Err(err) => reply(ok(id, json!({"valid": false, "error": err.to_string()}))),
            }
        }
        "agent.ui.action" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.action requires params".to_string(),
                ));
            };
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.action requires params.id".to_string(),
                ));
            };
            let Some(action) = params.get("action").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.action requires params.action".to_string(),
                ));
            };
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.action requires params.session".to_string(),
                ));
            };
            let context = params.get("context").cloned().unwrap_or_else(|| json!({}));
            if !context.is_object() {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.action context must be an object".to_string(),
                ));
            }
            if context.to_string().len() > 64 * 1024 {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.action context is too large".to_string(),
                ));
            }
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let target = match state.assistant.lock() {
                Ok(manager) => manager.ui_action_target(&agent_id, action),
                Err(_) => {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ))
                }
            };
            let target = match target {
                Ok(value) => value,
                Err(err) => return reply(error(id, -32004, err)),
            };
            match target {
                crate::agent_manager::UiActionTarget::Tool {
                    socket,
                    action: target_action,
                    tool,
                    requires_approval,
                } => match crate::agent_manager::rpc_ui_action(
                    &socket,
                    session,
                    &target_action,
                    "tool",
                    &tool,
                    &context,
                    &context,
                    None,
                    requires_approval,
                ) {
                    Ok(value) => reply(ok(
                        id,
                        json!({"action": action, "tool": tool, "result": value}),
                    )),
                    Err(err) => reply(error(id, -32000, err)),
                },
                crate::agent_manager::UiActionTarget::Source {
                    socket,
                    action: target_action,
                    name,
                    source,
                    requires_approval,
                } => match crate::agent_manager::rpc_ui_action(
                    &socket,
                    session,
                    &target_action,
                    "source",
                    &name,
                    &json!({}),
                    &context,
                    Some(&source),
                    requires_approval,
                ) {
                    Ok(value) => reply(ok(
                        id,
                        json!({"action": action, "source": source, "result": value}),
                    )),
                    Err(err) => reply(error(id, -32000, err)),
                },
            }
        }
        "agent.ui.tool" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.tool requires params".to_string(),
                ));
            };
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.tool requires params.id".to_string(),
                ));
            };
            let Some(tool) = params.get("tool").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.tool requires params.tool".to_string(),
                ));
            };
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.tool requires params.session".to_string(),
                ));
            };
            let context = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !context.is_object() {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.tool arguments must be an object".to_string(),
                ));
            }
            if context.to_string().len() > 64 * 1024 {
                return reply(error(
                    id,
                    -32602,
                    "agent.ui.tool arguments are too large".to_string(),
                ));
            }
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let socket = match state.assistant.lock() {
                Ok(manager) => manager.ui_tool_target(&agent_id, tool),
                Err(_) => {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ))
                }
            };
            let socket = match socket {
                Ok(value) => value,
                Err(err) => return reply(error(id, -32004, err)),
            };
            // MCP App widgets call tools through the same approval-capable
            // ui_action path as A2UI source actions. A gated tool creates a
            // pending approval with a state_digest; the host UI confirms it
            // through /api/approvals and receives the ActionResult.
            match crate::agent_manager::rpc_ui_action(
                &socket,
                session,
                "mcp.tool.call",
                "tool",
                tool,
                &context,
                &json!({}),
                None,
                false,
            ) {
                Ok(value) => reply(ok(id, json!({"tool": tool, "result": value}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.pending" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let session = params.get("session").and_then(Value::as_str);
            let socket = {
                let Ok(manager) = state.assistant.lock() else {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ));
                };
                match params.get("id").and_then(Value::as_str) {
                    Some(text) => match AgentId::parse(text) {
                        Ok(agent_id) => manager.approve_socket_for(&agent_id),
                        Err(_) => return reply(error(id, -32602, "invalid agent id".to_string())),
                    },
                    None => manager.approve_socket_for(manager.default_agent()),
                }
            };
            match socket.and_then(|socket| AgentManager::pending_at(&socket, session)) {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.approve" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.approve requires params".to_string(),
                ));
            };
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.approve requires params.session".to_string(),
                ));
            };
            let allow = params
                .get("allow")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let state_digest = params.get("state_digest").and_then(Value::as_str);
            let scope = params.get("scope").and_then(Value::as_str);
            // `params.id` selects the agent. The legacy wire format (ask/chat,
            // UI broker, QEMU gates) omits it and therefore means the default
            // agent. Resolve the socket under a short lock: the approval RPC
            // resumes the agent loop, which may call back into harnessd (for
            // example agent.define), so the manager lock must be released.
            let socket = {
                let Ok(manager) = state.assistant.lock() else {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ));
                };
                match params.get("id").and_then(Value::as_str) {
                    Some(text) => match AgentId::parse(text) {
                        Ok(agent_id) => manager.approve_socket_for(&agent_id),
                        Err(_) => return reply(error(id, -32602, "invalid agent id".to_string())),
                    },
                    None => manager.approve_socket_for(manager.default_agent()),
                }
            };
            let result = match socket {
                Ok(socket) => {
                    AgentManager::approve_at(&socket, session, allow, state_digest, scope)
                }
                Err(err) => Err(err),
            };
            match result {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.answer" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.answer requires params".to_string(),
                ));
            };
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.answer requires params.session".to_string(),
                ));
            };
            let Some(answer) = params.get("answer").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.answer requires params.answer".to_string(),
                ));
            };
            // `params.id` selects the agent, exactly as for approvals. Resolve
            // the socket under a short lock and drop it before the RPC: the
            // answer resumes the agent loop, which may call harnessd again.
            let socket = {
                let Ok(manager) = state.assistant.lock() else {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ));
                };
                match params.get("id").and_then(Value::as_str) {
                    Some(text) => match AgentId::parse(text) {
                        Ok(agent_id) => manager.answer_socket_for(&agent_id),
                        Err(_) => return reply(error(id, -32602, "invalid agent id".to_string())),
                    },
                    None => manager.answer_socket_for(manager.default_agent()),
                }
            };
            let result = match socket {
                Ok(socket) => AgentManager::answer_at(&socket, session, answer),
                Err(err) => Err(err),
            };
            match result {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.grants" => {
            let session = request
                .get("params")
                .and_then(|params| params.get("session"))
                .and_then(Value::as_str);
            let Ok(manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let result = match request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            {
                Some(text) => match AgentId::parse(text) {
                    Ok(agent_id) => manager.grants(&agent_id, session),
                    Err(_) => return reply(error(id, -32602, "invalid agent id".to_string())),
                },
                None => manager.grants_assistant(session),
            };
            match result {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.grants.revoke" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.grants.revoke requires params".to_string(),
                ));
            };
            let Some(session) = params.get("session").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.grants.revoke requires params.session".to_string(),
                ));
            };
            let tool = params.get("tool").and_then(Value::as_str);
            let Ok(manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let result = match params.get("id").and_then(Value::as_str) {
                Some(text) => match AgentId::parse(text) {
                    Ok(agent_id) => manager.revoke_grant(&agent_id, session, tool),
                    Err(_) => return reply(error(id, -32602, "invalid agent id".to_string())),
                },
                None => manager.revoke_grant_assistant(session, tool),
            };
            match result {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.install" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.install requires params".to_string(),
                ));
            };
            let Some(manifest) = params.get("manifest") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.install requires params.manifest".to_string(),
                ));
            };
            let Ok(manifest) = harnessos_agent_core::AgentManifest::from_json(manifest) else {
                return reply(error(
                    id,
                    -32003,
                    "invalid or unsigned manifest".to_string(),
                ));
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            match manager.install_manifest(manifest) {
                Ok(agent_id) => reply(ok(id, json!({"id": agent_id.as_str()}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.install_oci" | "agent.update_oci" => {
            let Some(path) = request
                .get("params")
                .and_then(|params| params.get("path"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.install_oci requires params.path".to_string(),
                ));
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            let result = if method == "agent.update_oci" {
                manager.update_oci(path)
            } else {
                manager.install_oci(path)
            };
            match result {
                Ok(agent_id) => reply(ok(id, json!({"id": agent_id.as_str()}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.rollback_oci" => {
            let Some(id_text) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.rollback_oci requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = harnessos_agent_core::AgentId::parse(id_text) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            match manager.rollback_oci(&agent_id) {
                Ok(agent_id) => reply(ok(id, json!({"id": agent_id.as_str()}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.catalog" => match state.assistant.lock() {
            Ok(manager) => reply(ok(id, json!({"manifests": manager.catalog_json()}))),
            Err(_) => reply(error(id, -32000, "agent manager lock poisoned".to_string())),
        },
        "app.verify" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Ok(manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let result = if let Some(draft) = params.get("draft") {
                manager.verify_draft_root(draft)
            } else if let Some(text) = params.get("id").and_then(Value::as_str) {
                match AgentId::parse(text) {
                    Ok(agent) => manager.verify_installed(&agent),
                    Err(err) => return reply(error(id, -32602, err.to_string())),
                }
            } else if let Some(name) = params.get("name").and_then(Value::as_str) {
                manager.verify_package_name(name)
            } else if let Some(path) = params.get("path").and_then(Value::as_str) {
                manager.verify_package(path)
            } else {
                return reply(error(
                    id,
                    -32602,
                    "app.verify requires draft, id, name or path".to_string(),
                ));
            };
            match result {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "app.pack" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(text) = params.get("id").and_then(Value::as_str) else {
                return reply(error(id, -32602, "app.pack requires params.id".to_string()));
            };
            let Ok(agent_id) = AgentId::parse(text) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let format = params
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("local");
            let out = params.get("out").and_then(Value::as_str);
            let rootfs = params.get("rootfs").and_then(Value::as_str);
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            match manager.pack_app(&agent_id, format, out, rootfs) {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "app.install" | "app.update" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let name = params.get("name").and_then(Value::as_str);
            let path = params.get("path").and_then(Value::as_str);
            if name.is_none() && path.is_none() {
                return reply(error(
                    id,
                    -32602,
                    format!("{method} requires params.name or params.path"),
                ));
            }
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let install_result = manager.install_request(name, path, method == "app.update");
            drop(manager);
            match install_result {
                Ok(value) => {
                    if let Some(agent) = value.get("id").and_then(Value::as_str) {
                        if let Ok(agent_id) = AgentId::parse(agent) {
                            reconcile_services(state, &agent_id, true);
                        }
                    }
                    reply(ok(id, value))
                }
                Err(err) => {
                    audit_package(
                        state,
                        "package.denied",
                        json!({
                            "kind": "agent",
                            "name": name,
                            "path": path,
                            "action": method,
                            "result": "denied",
                            "error": err,
                        }),
                    );
                    reply(error(id, -32000, err))
                }
            }
        }
        "app.list" | "app.check-updates" | "app.search" | "app.show" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Ok(manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let result = match method {
                "app.list" => manager.package_catalog(),
                "app.check-updates" => manager.check_updates(),
                "app.search" => {
                    let query = params.get("query").and_then(Value::as_str).unwrap_or("");
                    manager.search_packages(query)
                }
                _ => {
                    let Some(query) = params
                        .get("name")
                        .and_then(Value::as_str)
                        .or_else(|| params.get("id").and_then(Value::as_str))
                        .or_else(|| params.get("query").and_then(Value::as_str))
                    else {
                        return reply(error(
                            id,
                            -32602,
                            "app.show requires name or id".to_string(),
                        ));
                    };
                    manager.show_package(query)
                }
            };
            match result {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "app.rollback" | "app.remove" | "app.promote" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let Some(text) = params.get("id").and_then(Value::as_str) else {
                return reply(error(id, -32602, format!("{method} requires params.id")));
            };
            let Ok(agent_id) = AgentId::parse(text) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let result = match method {
                "app.rollback" => manager.rollback_app(&agent_id),
                "app.remove" => manager.remove_app(&agent_id),
                _ => manager.promote_app(&agent_id),
            };
            drop(manager);
            match result {
                Ok(value) => {
                    if method == "app.remove" {
                        if let Ok(mut services) = state.app_services.lock() {
                            services.remove(&agent_id);
                        }
                    } else {
                        reconcile_services(state, &agent_id, true);
                    }
                    reply(ok(id, value))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.use" => {
            let Some(params) = request.get("params") else {
                return reply(error(id, -32602, "agent.use requires params".to_string()));
            };
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.use requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            match manager.use_agent(&agent_id) {
                Ok(()) => reply(ok(id, json!({"default_agent": agent_id.as_str()}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.spawn" => {
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let manifest = request
                .get("params")
                .and_then(|params| params.get("manifest"))
                .and_then(Value::as_str)
                .unwrap_or("worker-coder");
            // Root launches a top-level agent: no parent, no capability borrow.
            let spawn_result = manager.spawn_top_level(manifest);
            drop(manager);
            match spawn_result {
                Ok(agent_id) => {
                    reconcile_services(state, &agent_id, true);
                    reply(ok(
                        id,
                        json!({ "id": agent_id.as_str(), "parent": Value::Null, "actor": "root" }),
                    ))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.create" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.create requires params".to_string(),
                ));
            };
            let activate = params
                .get("activate")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            let result = if let Some(draft) = params.get("draft") {
                manager.create_local_draft(draft, activate)
            } else if let Some(manifest) = params.get("manifest") {
                manager.create_local_manifest(manifest, activate)
            } else {
                Err("agent.create requires params.draft or params.manifest".to_string())
            };
            match result {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.promote" => {
            let Some(params) = request.get("params") else {
                return reply(error(
                    id,
                    -32602,
                    "agent.promote requires params".to_string(),
                ));
            };
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.promote requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let exposure = params
                .get("exposure")
                .and_then(Value::as_str)
                .unwrap_or("user");
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            match manager.promote_local(&agent_id, exposure) {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.remove" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(
                    id,
                    -32602,
                    "agent.remove requires params.id".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            match manager.remove_agent(&agent_id) {
                Ok(()) => reply(ok(id, json!({"id": agent_id.as_str(), "removed": true}))),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.grants.spawn" => {
            let parent = request
                .get("params")
                .and_then(|params| params.get("parent"))
                .and_then(Value::as_str);
            let Ok(manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            reply(ok(id, json!({"grants": manager.spawn_grants_json(parent)})))
        }
        "agent.grants.spawn.revoke" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let parent = params.get("parent").and_then(Value::as_str);
            let digest = params.get("digest").and_then(Value::as_str);
            if parent.is_none() && digest.is_none() {
                return reply(error(
                    id,
                    -32602,
                    "agent.grants.spawn.revoke requires params.parent or params.digest".to_string(),
                ));
            }
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(id, -32000, "agent manager lock poisoned".to_string()));
            };
            let removed = manager.revoke_spawn_grants(parent, digest);
            reply(ok(id, json!({"revoked": removed})))
        }
        "agent.tools" => {
            let mut tools = Vec::new();
            for name in harnessos_toolhub::names() {
                let Some(definition) = harnessos_toolhub::definition(name) else {
                    continue;
                };
                tools.push(json!({
                    "name": definition.name,
                    "group": harnessos_toolhub::group(name),
                    "description": definition.description,
                    "enabled": state.config.tools_enabled.iter().any(|tool| tool == name || tool == "*"),
                    "critical": harnessos_toolhub::is_critical(name),
                    "requires_approval": definition.requires_approval
                        || state.config.require_approval.iter().any(|tool| tool == name),
                }));
            }
            tools.push(json!({
                "name": "mcp.*",
                "group": "mcp",
                "description": "All tools exposed by installed MCP servers",
                "enabled": state.config.tools_enabled.iter().any(|tool| tool == "mcp.*" || tool == "*"),
                "critical": false,
                "requires_approval": state.config.require_approval.iter().any(|tool| tool == "mcp.*"),
            }));
            reply(ok(id, json!({"tools": tools})))
        }
        "agent.template" => {
            let local_key = state
                .assistant
                .lock()
                .ok()
                .and_then(|manager| manager.local_public_key().map(ToString::to_string));
            reply(ok(
                id,
                json!({
                    "manifest": serde_json::from_str::<Value>(include_str!("../../../image/templates/agent.v2.json"))
                        .unwrap_or(Value::Null),
                    "local_public_key": local_key,
                }),
            ))
        }
        "agent.call" => {
            let Some(params) = request.get("params") else {
                return reply(error(id, -32602, "agent.call requires params".to_string()));
            };
            let Some(agent_id) = params.get("id").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.call requires params.id".to_string(),
                ));
            };
            let Some(message) = params.get("message").and_then(Value::as_str) else {
                return reply(error(
                    id,
                    -32602,
                    "agent.call requires params.message".to_string(),
                ));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            // Resolve the socket under a short lock, then run the RPC without
            // the manager lock: a slow generation must not stall the main
            // loop heartbeat (pid1 watchdog) or other control clients.
            let (socket, session) = {
                let Ok(mut manager) = state.assistant.lock() else {
                    return reply(error(
                        id,
                        -32000,
                        "assistant registry lock poisoned".to_string(),
                    ));
                };
                let session = match manager.create_session_model(&agent_id, None) {
                    Ok(session) => session,
                    Err(err) => return reply(error(id, -32000, err)),
                };
                (manager.worker_socket(&agent_id), session)
            };
            let socket = match socket {
                Ok(socket) => socket,
                Err(err) => return reply(error(id, -32000, err)),
            };
            match crate::agent_manager::rpc_chat_session(&socket, message, None, Some(&session)) {
                Ok(value) => reply(ok(id, value)),
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "model.reload" => {
            let parsed = std::fs::read_to_string(&state.config_path)
                .map_err(|err| format!("read {}: {err}", state.config_path))
                .and_then(|text| harnessos_config::parse(&text));
            match parsed {
                Ok(config) => {
                    let previous = state
                        .model
                        .lock()
                        .map(|model| model.clone())
                        .unwrap_or_else(|_| state.config.model.clone());
                    let upstream_changed = previous.local_url != config.model.local_url
                        || previous.external != config.model.external;
                    match state.supervisor.lock() {
                        Ok(mut supervisor) => {
                            if supervisor.reload_llama(&config) {
                                if upstream_changed {
                                    // llmgw reads local_url from harness.toml at
                                    // startup; restart it so the local profile
                                    // immediately uses the new host.
                                    supervisor.reload_llmgw();
                                }
                                if let Ok(mut model) = state.model.lock() {
                                    *model = config.model.clone();
                                }
                                reply(ok(
                                    id,
                                    json!({
                                        "reloaded": true,
                                        "ctx": config.model.ctx,
                                        "local_url": config.model.local_url,
                                        "external": config.model.external,
                                    }),
                                ))
                            } else {
                                reply(error(
                                    id,
                                    -32000,
                                    "llama-server is not supervised".to_string(),
                                ))
                            }
                        }
                        Err(_) => reply(error(id, -32000, "supervisor lock poisoned".to_string())),
                    }
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "agent.freeze" | "agent.resume" | "agent.stop" | "agent.restart" | "agent.revoke" => {
            let Some(agent_id) = request
                .get("params")
                .and_then(|params| params.get("id"))
                .and_then(Value::as_str)
            else {
                return reply(error(id, -32602, format!("{method} requires params.id")));
            };
            let Ok(agent_id) = AgentId::parse(agent_id) else {
                return reply(error(id, -32602, "invalid agent id".to_string()));
            };
            let Ok(mut manager) = state.assistant.lock() else {
                return reply(error(
                    id,
                    -32000,
                    "assistant registry lock poisoned".to_string(),
                ));
            };
            let result = match method {
                "agent.freeze" => manager.freeze_agent(&agent_id),
                "agent.resume" => manager.resume_agent(&agent_id),
                "agent.stop" => manager.stop_agent(&agent_id),
                "agent.restart" => manager.restart_agent(&agent_id),
                "agent.revoke" => manager.revoke_agent(&agent_id),
                _ => unreachable!(),
            };
            drop(manager);
            match result {
                Ok(()) => {
                    if matches!(method, "agent.stop" | "agent.revoke") {
                        reconcile_services(state, &agent_id, false);
                    } else if matches!(method, "agent.resume" | "agent.restart") {
                        reconcile_services(state, &agent_id, true);
                    }
                    reply(ok(id, json!({ "ok": true })))
                }
                Err(err) => reply(error(id, -32000, err)),
            }
        }
        "" => reply(error(id, -32600, "missing method".to_string())),
        other => reply(error(id, -32601, format!("method not found: {other}"))),
    }
}

fn running_count(state: &ControlState) -> usize {
    state
        .supervisor
        .lock()
        .map(|supervisor| supervisor.running())
        .unwrap_or(0)
}

fn status_payload(state: &ControlState) -> Value {
    let model = state
        .model
        .lock()
        .map(|model| model.clone())
        .unwrap_or_else(|_| state.config.model.clone());

    let services = state
        .supervisor
        .lock()
        .map(|supervisor| supervisor.status())
        .unwrap_or_else(|_| json!({ "services": [] }));

    let llm = state
        .llm
        .lock()
        .map(|guard| llm_payload(&guard, &model.local_url))
        .unwrap_or_else(|_| json!({ "ready": false, "addr": model.local_url }));

    json!({
        "pid": std::process::id(),
        "uptime_s": state.started.elapsed().as_secs(),
        "config": state.config_path,
        "autonomy": state.config.autonomy,
        "ready": true,
        "model": {
            "name": model.name,
            "path": model.path,
            "local_url": model.local_url,
            "external": model.external,
            "ctx": model.ctx,
            "threads": model.threads,
            "mem_budget_mb": model.mem_budget_mb,
            "batch_size": model.batch_size,
            "ubatch_size": model.ubatch_size,
            "parallel": model.parallel,
            "threads_batch": model.threads_batch,
            "flash_attn": model.flash_attn,
            "load_mode": model.load_mode,
            "seed": model.seed,
            "temperature": model.temperature,
            "top_p": model.top_p,
            "top_k": model.top_k,
            "repeat_penalty": model.repeat_penalty,
            "repeat_last_n": model.repeat_last_n,
        },
        "llm": llm,
        "tools_enabled": state.config.tools_enabled,
        "services": services["services"].clone(),
        "app_services": state.app_services.lock().map(|m| m.status()).unwrap_or_else(|_| json!({"services": []})),
        "agents": state
            .assistant
            .lock()
            .map(|assistant| assistant.list_json())
            .unwrap_or_else(|_| json!([])),
        // Effective model reported by the same resolver that launches agents,
        // so the UI never has to guess it from the manifest pin.
        "model_resolution": state
            .assistant
            .lock()
            .map(|assistant| assistant.model_resolution())
            .unwrap_or(Value::Null),
        "model_resolutions": state
            .assistant
            .lock()
            .map(|assistant| assistant.model_resolutions())
            .unwrap_or_else(|_| json!([])),
        "agent_models": state
            .assistant
            .lock()
            .map(|assistant| assistant.agent_models_json())
            .unwrap_or_else(|_| json!([])),
        "running": running_count(state),
    })
}

fn llm_payload(state: &LlmState, addr: &str) -> Value {
    json!({
        "ready": state.ready,
        "addr": addr,
        "sample": state.sample,
        "last_error": state.last_error,
    })
}

fn reply(payload: String) -> ControlReply {
    ControlReply { payload }
}

fn ok(id: Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn error(id: Value, code: i64, message: String) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnessos_config::Config;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    fn state() -> ControlState {
        let config = Config::default();
        let supervisor = Supervisor::discover(&config);
        ControlState {
            started: Instant::now(),
            config_path: "/etc/harness.toml".to_string(),
            model: Mutex::new(config.model.clone()),
            config,
            supervisor: Arc::new(Mutex::new(supervisor)),
            assistant: Arc::new(Mutex::new(AgentManager::in_memory())),
            llm: Arc::new(Mutex::new(LlmState::default())),
            audit_rate: Mutex::new(HashMap::new()),
            storage: Arc::new(Mutex::new(crate::storage::StorageManager::new(
                std::path::PathBuf::from("/tmp/harness-storage-test"),
                std::path::PathBuf::from("/tmp/harness-work-test"),
                crate::storage::StorageLimits::default(),
            ))),
            app_services: Arc::new(Mutex::new(crate::app_services::AppServiceManager::new(
                std::path::PathBuf::from("/tmp/harness-services-test"),
            ))),
            runtime: Arc::new(Mutex::new(crate::runtime::RuntimeManager::new(
                std::path::PathBuf::from("/tmp/harness-runtimes-test"),
            ))),
        }
    }

    #[test]
    fn status_returns_jsonrpc_result() {
        let reply = handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"status"}"#, &state());
        let value: Value = serde_json::from_str(&reply.payload).expect("valid json");
        assert_eq!(value["jsonrpc"], "2.0");
        assert_eq!(value["id"], 1);
        assert_eq!(value["result"]["ready"], true);
        assert_eq!(value["result"]["services"].as_array().unwrap().len(), 14);
        assert_eq!(value["result"]["autonomy"], "L1");
        assert_eq!(value["result"]["llm"]["ready"], false);
    }

    #[test]
    fn health_is_small_and_ok() {
        let reply = handle_line(r#"{"id":2,"method":"health"}"#, &state());
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["result"]["status"], "ok");
    }

    #[test]
    fn model_reload_updates_status_without_harnessd_restart() {
        let path =
            std::env::temp_dir().join(format!("harnessd-model-reload-{}.toml", std::process::id()));
        let config = Config::default();
        let mut text = format!(
            "[system]\nhostname = \"{}\"\n\n[model]\nname = \"{}\"\npath = \"{}\"\nctx = 8192\nthreads = 2\nmem_budget_mb = 2048\ntemperature = 0.2\n",
            config.hostname, config.model.name, config.model.path
        );
        text.push_str("seed = -1\n");
        std::fs::write(&path, text).unwrap();
        let mut state = state();
        state.config_path = path.to_string_lossy().to_string();
        let reply = handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"model.reload"}"#,
            &state,
        );
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["result"]["reloaded"], true);
        let status = handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"status"}"#, &state);
        let value: Value = serde_json::from_str(&status.payload).unwrap();
        assert_eq!(value["result"]["model"]["ctx"], 8192);
        assert_eq!(value["result"]["model"]["temperature"], 0.2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn model_reload_tracks_external_local_url() {
        let path = std::env::temp_dir().join(format!(
            "harnessd-external-model-{}.toml",
            std::process::id()
        ));
        let config = Config::default();
        std::fs::write(
            &path,
            format!(
                "[system]\nhostname = \"{}\"\n\n[model]\nname = \"{}\"\npath = \"{}\"\nctx = 8192\nthreads = 2\nmem_budget_mb = 2048\nlocal_url = \"http://10.0.2.2:8081\"\nexternal = true\n",
                config.hostname, config.model.name, config.model.path
            ),
        )
        .unwrap();
        let mut state = state();
        state.config_path = path.to_string_lossy().to_string();
        let reply = handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"model.reload"}"#,
            &state,
        );
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["result"]["reloaded"], true);
        assert_eq!(value["result"]["local_url"], "http://10.0.2.2:8081");
        assert_eq!(value["result"]["external"], true);
        let status = handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"status"}"#, &state);
        let value: Value = serde_json::from_str(&status.payload).unwrap();
        assert_eq!(
            value["result"]["model"]["local_url"],
            "http://10.0.2.2:8081"
        );
        assert_eq!(value["result"]["model"]["external"], true);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stop_stops_services_without_exiting() {
        let reply = handle_line(r#"{"id":3,"method":"stop"}"#, &state());
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["result"]["stopped"], true);
        assert_eq!(value["result"]["running"], 0);
    }

    #[test]
    fn start_starts_services_again() {
        let reply = handle_line(r#"{"id":6,"method":"start"}"#, &state());
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["result"]["started"], true);
    }

    #[test]
    fn agent_list_is_empty_for_in_memory_manager() {
        let reply = handle_line(r#"{"id":7,"method":"agent.list"}"#, &state());
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["result"]["agents"], json!([]));
    }

    #[test]
    fn agent_inspect_requires_known_id() {
        let reply = handle_line(
            r#"{"id":8,"method":"agent.inspect","params":{"id":"a-missing"}}"#,
            &state(),
        );
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["error"]["code"], -32004);
    }

    #[test]
    fn unknown_method_is_an_error() {
        let reply = handle_line(r#"{"id":4,"method":"reboot"}"#, &state());
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["error"]["code"], -32601);
    }

    #[test]
    fn invalid_json_is_a_parse_error() {
        let reply = handle_line("not json", &state());
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["error"]["code"], -32700);
    }

    #[test]
    fn missing_method_is_invalid_request() {
        let reply = handle_line(r#"{"id":5}"#, &state());
        let value: Value = serde_json::from_str(&reply.payload).unwrap();
        assert_eq!(value["error"]["code"], -32600);
    }
}
