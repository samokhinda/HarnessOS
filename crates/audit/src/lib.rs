//! Append-only, hash-chained audit log.
//!
//! Each line is a JSON event:
//! `{ts, seq, session, type, detail, prev, hash}` where
//! `hash = sha256(prev || canonical_json_without_hash)`.
//!
//! Writers take an exclusive `flock` on the file, so several processes
//! (agentd, toold) can append to the same chain safely. Readers verify the
//! whole chain; any modified/deleted/reordered line breaks it.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const GENESIS: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub events: usize,
    pub ok: bool,
    pub error: Option<String>,
}

pub struct AuditLog {
    path: PathBuf,
}

impl AuditLog {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
        }
        // Create the file eagerly so a read-only directory fails here, not later.
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|err| format!("cannot open {}: {err}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append one event and return it (including the computed hash).
    pub fn append(&self, session: &str, event_type: &str, detail: Value) -> Result<Value, String> {
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .mode(0o600)
            .open(&self.path)
            .map_err(|err| format!("cannot open {}: {err}", self.path.display()))?;

        // SAFETY: flock on a valid open fd; released by unlock/close.
        let locked = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if locked != 0 {
            return Err(format!("flock failed: {}", std::io::Error::last_os_error()));
        }

        let result = (|| {
            let mut content = String::new();
            file.read_to_string(&mut content)
                .map_err(|err| format!("cannot read audit log: {err}"))?;
            let (seq, prev) = tail_state(&content)?;

            let ts = now_ms();
            let canonical = serde_json::to_string(&json!({
                "detail": detail,
                "prev": prev,
                "seq": seq + 1,
                "session": session,
                "ts": ts,
                "type": event_type,
            }))
            .map_err(|err| format!("cannot serialize audit event: {err}"))?;
            let hash = format!("sha256:{}", sha256_hex(&format!("{prev}{canonical}")));

            let event = json!({
                "ts": ts,
                "seq": seq + 1,
                "session": session,
                "type": event_type,
                "detail": detail,
                "prev": prev,
                "hash": hash,
            });
            let line = serde_json::to_string(&event)
                .map_err(|err| format!("cannot serialize audit line: {err}"))?;
            file.write_all(format!("{line}\n").as_bytes())
                .and_then(|_| file.flush())
                .and_then(|_| file.sync_data())
                .map_err(|err| format!("cannot append audit event: {err}"))?;
            Ok(event)
        })();

        // SAFETY: releasing the lock we took above.
        unsafe {
            libc::flock(file.as_raw_fd(), libc::LOCK_UN);
        }
        result
    }
}

fn tail_state(content: &str) -> Result<(u64, String), String> {
    let last = content.lines().rfind(|line| !line.trim().is_empty());
    let Some(last) = last else {
        return Ok((0, GENESIS.to_string()));
    };
    let value: Value =
        serde_json::from_str(last).map_err(|err| format!("audit tail is not JSON: {err}"))?;
    let seq = value["seq"].as_u64().unwrap_or(0);
    let hash = value["hash"]
        .as_str()
        .ok_or("audit tail has no hash")?
        .to_string();
    Ok((seq, hash))
}

/// Read all events (no verification).
pub fn read_events(path: &Path) -> Result<Vec<Value>, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let mut events = Vec::new();
    for (index, line) in content.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line)
            .map_err(|err| format!("line {} is not JSON: {err}", index + 1))?;
        events.push(value);
    }
    Ok(events)
}

/// Verify the hash chain and sequence numbers.
pub fn verify(path: &Path) -> Result<VerifyReport, String> {
    let events = read_events(path)?;
    let mut prev = GENESIS.to_string();

    for (index, event) in events.iter().enumerate() {
        let expected_seq = index as u64 + 1;
        if event["seq"].as_u64() != Some(expected_seq) {
            return Ok(VerifyReport {
                events: events.len(),
                ok: false,
                error: Some(format!(
                    "line {}: expected seq {}, got {}",
                    index + 1,
                    expected_seq,
                    event["seq"]
                )),
            });
        }
        if event["prev"].as_str() != Some(prev.as_str()) {
            return Ok(VerifyReport {
                events: events.len(),
                ok: false,
                error: Some(format!("line {}: prev hash mismatch", index + 1)),
            });
        }
        let hash = event["hash"]
            .as_str()
            .ok_or_else(|| format!("line {}: missing hash", index + 1))?;
        let mut canonical = event.clone();
        if let Some(object) = canonical.as_object_mut() {
            object.remove("hash");
        }
        let canonical = serde_json::to_string(&canonical)
            .map_err(|err| format!("line {}: cannot serialize: {err}", index + 1))?;
        let expected = format!("sha256:{}", sha256_hex(&format!("{prev}{canonical}")));
        if hash != expected {
            return Ok(VerifyReport {
                events: events.len(),
                ok: false,
                error: Some(format!("line {}: hash mismatch", index + 1)),
            });
        }
        prev = hash.to_string();
    }

    Ok(VerifyReport {
        events: events.len(),
        ok: true,
        error: None,
    })
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_log() -> PathBuf {
        std::env::temp_dir().join(format!(
            "harnessos-audit-{}.jsonl",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ))
    }

    #[test]
    fn appends_and_verifies_chain() {
        let path = temp_log();
        let log = AuditLog::open(&path).expect("open");
        log.append("s-1", "session.start", json!({"model": "m"}))
            .expect("append 1");
        log.append("s-1", "tool.call", json!({"tool": "calc"}))
            .expect("append 2");
        log.append("s-2", "session.final", json!({"answer": "x"}))
            .expect("append 3");

        let report = verify(&path).expect("verify");
        assert!(report.ok, "chain must verify: {:?}", report.error);
        assert_eq!(report.events, 3);

        let events = read_events(&path).expect("read");
        assert_eq!(events[0]["seq"], 1);
        assert_eq!(events[2]["session"], "s-2");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reopens_and_continues_the_chain() {
        let path = temp_log();
        {
            let log = AuditLog::open(&path).expect("open");
            log.append("s-1", "session.start", json!({})).unwrap();
        }
        {
            let log = AuditLog::open(&path).expect("reopen");
            log.append("s-1", "session.final", json!({})).unwrap();
        }
        let report = verify(&path).unwrap();
        assert!(report.ok, "{:?}", report.error);
        assert_eq!(report.events, 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn detects_tampering() {
        let path = temp_log();
        let log = AuditLog::open(&path).expect("open");
        log.append("s-1", "tool.call", json!({"tool": "calc", "ok": true}))
            .unwrap();
        log.append("s-1", "session.final", json!({"answer": "4"}))
            .unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        let tampered = content.replace("\"ok\":true", "\"ok\":false");
        std::fs::write(&path, tampered).unwrap();

        let report = verify(&path).unwrap();
        assert!(!report.ok);
        assert!(report.error.unwrap().contains("hash mismatch"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn detects_sequence_gaps() {
        let path = temp_log();
        let log = AuditLog::open(&path).expect("open");
        log.append("s-1", "session.start", json!({})).unwrap();
        log.append("s-1", "session.final", json!({})).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        std::fs::write(&path, format!("{}\n", lines[1])).unwrap();
        let report = verify(&path).unwrap();
        assert!(!report.ok);
        let _ = std::fs::remove_file(&path);
        let _ = lines;
    }
}
