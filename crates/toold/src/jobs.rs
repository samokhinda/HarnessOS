//! Background jobs for the native bash executor.
//!
//! A job is a sandboxed `toold __sandbox_exec` process whose stdout/stderr go
//! to one file under `/run/harness/jobs`. The registry lives in the long-lived
//! `toold` process, so `job_output`/`job_list`/`job_kill` can address it from
//! later tool calls. Jobs are scoped to the caller's owner session so one agent
//! cannot inspect or kill another agent's work.

use crate::sandbox;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const JOB_DIR: &str = "/run/harness/jobs";
const MAX_OUTPUT: usize = 64 * 1024;

struct Job {
    id: String,
    owner: String,
    label: String,
    path: PathBuf,
    child: Option<Child>,
    status: String,
    started_ms: u64,
    offset: u64,
}

static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();

fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn new_id() -> String {
    format!("job-{:x}-{}", now_ms(), std::process::id())
}

fn shell_command(command: &str) -> Command {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("toold"));
    let uid = sandbox::uid_for("workspace:/work");
    let mut child = Command::new(exe);
    child
        .arg("__sandbox_exec")
        .env("TOOLD_CHILD_SHELL", "1")
        .env("TOOLD_CHILD_COMMAND", command)
        .env("TOOLD_CHILD_DIR", "/bin")
        .env(
            "TOOLD_CHILD_EXEC",
            "/bin:/usr/bin:/usr/lib:/usr/lib/git-core:/lib:/lib64",
        )
        .env(
            "TOOLD_CHILD_READ",
            "/bin:/usr/bin:/usr/share:/usr/lib:/usr/lib/git-core:/lib:/lib64:/work:/tmp:/dev",
        )
        .env("TOOLD_CHILD_WRITE", "/work:/tmp")
        .env("TOOLD_CHILD_NET", "0")
        .env("TOOLD_CHILD_UID", uid.to_string())
        .env("TOOLD_CHILD_FSIZE_MB", "16")
        .env("TOOLD_CHILD_MEM_MB", "256")
        .env("TOOLD_CHILD_CPU_MS", "10000")
        .current_dir("/work")
        .stdin(Stdio::null());
    child
}

fn label_of(command: &str) -> String {
    command.chars().take(80).collect()
}

/// Start one background bash command and return its job id.
pub fn start(owner: &str, command: &str) -> Result<String, String> {
    if command.trim().is_empty() {
        return Err("background command must not be empty".to_string());
    }
    if command.len() > 16_000 {
        return Err("background command is too long".to_string());
    }
    std::fs::create_dir_all(JOB_DIR).map_err(|err| format!("create {JOB_DIR}: {err}"))?;
    let id = new_id();
    let path = PathBuf::from(JOB_DIR).join(format!("{id}.log"));
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&path)
        .map_err(|err| format!("create {}: {err}", path.display()))?;
    let stderr = file
        .try_clone()
        .map_err(|err| format!("clone {}: {err}", path.display()))?;
    let mut child = shell_command(command)
        .stdout(Stdio::from(file))
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|err| format!("spawn background shell: {err}"))?;
    // Reap immediately if the command exits before registration; keep the
    // status rather than losing it.
    let status = match child.try_wait() {
        Ok(Some(status)) => format!("completed ({})", status.code().unwrap_or(-1)),
        _ => "running".to_string(),
    };
    let job = Job {
        id: id.clone(),
        owner: owner.to_string(),
        label: label_of(command),
        path,
        child: if status == "running" {
            Some(child)
        } else {
            None
        },
        status,
        started_ms: now_ms(),
        offset: 0,
    };
    jobs()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(id.clone(), job);
    Ok(id)
}

fn refresh(job: &mut Job) {
    if job.status != "running" {
        return;
    }
    let Some(child) = job.child.as_mut() else {
        job.status = "completed".to_string();
        return;
    };
    match child.try_wait() {
        Ok(Some(status)) => {
            job.status = format!("completed ({})", status.code().unwrap_or(-1));
            job.child = None;
        }
        Ok(None) => {}
        Err(err) => {
            job.status = format!("error ({err})");
            job.child = None;
        }
    }
}

fn read_delta(job: &mut Job) -> String {
    let Ok(mut file) = File::open(&job.path) else {
        return String::new();
    };
    if file.seek(SeekFrom::Start(job.offset)).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    let _ = file
        .take((MAX_OUTPUT as u64).saturating_sub(job.offset))
        .read_to_end(&mut buf);
    job.offset = job.offset.saturating_add(buf.len() as u64);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Read output. With `wait`, poll until settlement or `timeout_ms`.
pub fn output(owner: &str, job_id: &str, wait: bool, timeout_ms: u64) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.min(60_000));
    loop {
        let mut map = jobs()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let job = map
            .get_mut(job_id)
            .filter(|job| job.owner == owner)
            .ok_or_else(|| format!("unknown job '{job_id}'"))?;
        refresh(job);
        let running = job.status == "running";
        let mut delta = read_delta(job);
        if !running && delta.is_empty() {
            // The child may have exited just before its buffered stdout reached
            // the file. Under QEMU/TCG the flush can take noticeably longer
            // than one scheduler tick; retry briefly before reporting empty.
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(25));
                delta = read_delta(job);
                if !delta.is_empty() {
                    break;
                }
            }
        }
        if !wait || !running || Instant::now() >= deadline {
            let status = job.status.clone();
            let mut text = delta;
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&format!("[status: {status}]"));
            return Ok(text);
        }
        drop(map);
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// List jobs, one per line.
pub fn list(owner: &str) -> Result<String, String> {
    let mut map = jobs()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for job in map.values_mut() {
        refresh(job);
    }
    let mut rows: Vec<&Job> = map.values().filter(|job| job.owner == owner).collect();
    rows.sort_by_key(|job| job.started_ms);
    Ok(rows
        .into_iter()
        .map(|job| format!("{} [bash] {} — {}", job.id, job.status, job.label))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Request cancellation; returns the current status line.
pub fn kill(owner: &str, job_id: &str) -> Result<String, String> {
    let mut map = jobs()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let job = map
        .get_mut(job_id)
        .filter(|job| job.owner == owner)
        .ok_or_else(|| format!("unknown job '{job_id}'"))?;
    refresh(job);
    if job.status == "running" {
        if let Some(child) = job.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        job.status = "killed".to_string();
        job.child = None;
    }
    Ok(format!("{} [{}] {}", job.id, job.status, job.label))
}

pub fn handle(owner: &str, name: &str, arguments: &Value) -> Result<String, String> {
    match name {
        "job_output" => {
            let id = arguments
                .get("job_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "job_output requires 'job_id'".to_string())?;
            let wait = arguments
                .get("wait")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let timeout = arguments
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(10_000);
            output(owner, id, wait, timeout)
        }
        "job_list" => list(owner),
        "job_kill" => {
            let id = arguments
                .get("job_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "job_kill requires 'job_id'".to_string())?;
            kill(owner, id)
        }
        _ => Err(format!("unknown job tool '{name}'")),
    }
}

pub fn descriptors() -> Vec<Value> {
    vec![
        json!({
            "name": "job_output",
            "description": "Read a background bash job output",
            "permissions": { "read": [], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job_id": { "type": "string" },
                    "wait": { "type": "boolean" },
                    "timeout_ms": { "type": "integer" }
                },
                "required": ["job_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "job_list",
            "description": "List background bash jobs",
            "permissions": { "read": [], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "job_kill",
            "description": "Stop a background bash job",
            "permissions": { "read": [], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "job_id": { "type": "string" } },
                "required": ["job_id"],
                "additionalProperties": false
            }
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(owner: &str, id: &str) -> Job {
        Job {
            id: id.to_string(),
            owner: owner.to_string(),
            label: "test".to_string(),
            path: PathBuf::from("/tmp/unused"),
            child: None,
            status: "completed (0)".to_string(),
            started_ms: 1,
            offset: 0,
        }
    }

    #[test]
    fn jobs_are_owner_scoped() {
        {
            let mut map = jobs()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            map.clear();
            map.insert("job-a".into(), fake("alice", "job-a"));
            map.insert("job-b".into(), fake("bob", "job-b"));
        }
        let alice = list("alice").unwrap();
        let bob = list("bob").unwrap();
        assert!(alice.contains("job-a"));
        assert!(!alice.contains("job-b"));
        assert!(!bob.contains("job-a"));
        assert!(output("bob", "job-a", false, 0).is_err());
        assert!(kill("bob", "job-a").is_err());
        {
            let mut map = jobs()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            map.clear();
        }
    }
}
