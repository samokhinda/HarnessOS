//! Append-only session transcript.
//!
//! This is the Stage-1 `v0` event log: one JSON object per line, one file per
//! session. It is intentionally independent of SQLite and of the hash-chain
//! audit. The transcript is the future source of truth for model-visible
//! history; SQLite remains a compatibility store while the runtime migrates.
//!
//! Invariants:
//!   - `seq` starts at 1 and strictly increases within a session;
//!   - files are never rewritten, only appended;
//!   - `data` is lossless JSON and must not contain API keys/passphrases.
//!
//! The agentd session lock serializes writers for one session; this API does
//! not take an inter-process lock itself.

use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SESSION_START: &str = "session.start";
pub const SESSION_FINAL: &str = "session.final";
pub const USER_MESSAGE: &str = "user.message";
pub const MODEL_REQUEST: &str = "model.request";
pub const MODEL_RESPONSE: &str = "model.response";
pub const ASSISTANT_MESSAGE: &str = "assistant.message";
pub const TOOL_CALL: &str = "tool.call";
pub const TOOL_RESULT: &str = "tool.result";
pub const APPROVAL_REQUEST: &str = "approval.request";
pub const APPROVAL_GRANTED: &str = "approval.granted";
pub const APPROVAL_DENIED: &str = "approval.denied";
/// Tool call let through by a session grant ("allow for session").
pub const APPROVAL_AUTO_GRANTED: &str = "approval.auto_granted";
pub const COMPACTION_SUMMARY: &str = "compaction.summary";
pub const ERROR: &str = "error";

/// `compaction.summary` payload policy written when the runtime replaced older
/// messages with a model-generated summary.
pub const COMPACTION_POLICY_SUMMARY: &str = "summary";
/// `compaction.summary` payload policy written when summarization failed and
/// the runtime fell back to dropping the oldest messages.
pub const COMPACTION_POLICY_TRUNCATE: &str = "truncate";

#[derive(Debug, Clone, PartialEq)]
pub struct SessionEvent {
    pub seq: u64,
    pub ts: i64,
    pub session: String,
    pub event_type: String,
    pub data: Value,
}

impl SessionEvent {
    pub fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "ts": self.ts,
            "session": self.session,
            "type": self.event_type,
            "data": self.data,
        })
    }

    pub fn from_json(value: Value) -> Result<Self, String> {
        let seq = value
            .get("seq")
            .and_then(Value::as_u64)
            .ok_or_else(|| "event: missing seq".to_string())?;
        let ts = value
            .get("ts")
            .and_then(Value::as_i64)
            .ok_or_else(|| "event: missing ts".to_string())?;
        let session = value
            .get("session")
            .and_then(Value::as_str)
            .ok_or_else(|| "event: missing session".to_string())?
            .to_string();
        let event_type = value
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| "event: missing type".to_string())?
            .to_string();
        let data = value
            .get("data")
            .cloned()
            .ok_or_else(|| "event: missing data".to_string())?;
        Ok(Self {
            seq,
            ts,
            session,
            event_type,
            data,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct SessionLog {
    root: PathBuf,
}

impl SessionLog {
    /// Open (or create) the transcript directory. No files are created until
    /// the first append.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, String> {
        let root = root.into();
        fs::create_dir_all(&root)
            .map_err(|err| format!("cannot create {}: {err}", root.display()))?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path(&self, session: &str) -> Result<PathBuf, String> {
        if session.is_empty()
            || !session
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(format!("invalid session id '{session}'"));
        }
        Ok(self.root.join(format!("{session}.jsonl")))
    }

    /// Append one event. The sequence is derived from the existing file; the
    /// caller is responsible for serializing writers per session.
    pub fn append(
        &self,
        session: &str,
        event_type: &str,
        data: Value,
    ) -> Result<SessionEvent, String> {
        let path = self.path(session)?;
        let seq = self.last_seq(&path)?.map_or(1, |seq| seq + 1);
        let event = SessionEvent {
            seq,
            ts: now_ms(),
            session: session.to_string(),
            event_type: event_type.to_string(),
            data,
        };
        let line = serde_json::to_string(&event.to_json())
            .map_err(|err| format!("serialize event: {err}"))?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|err| format!("open {}: {err}", path.display()))?;
        file.write_all(line.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            .and_then(|_| file.flush())
            .map_err(|err| format!("append {}: {err}", path.display()))?;
        Ok(event)
    }

    pub fn events(&self, session: &str) -> Result<Vec<SessionEvent>, String> {
        let path = self.path(session)?;
        if !path.exists() {
            return Ok(Vec::new());
        }
        let file =
            fs::File::open(&path).map_err(|err| format!("open {}: {err}", path.display()))?;
        let mut events = Vec::new();
        for (index, line) in BufReader::new(file).lines().enumerate() {
            let line = line.map_err(|err| format!("read {}: {err}", path.display()))?;
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(&line)
                .map_err(|err| format!("{}:{}: invalid json: {err}", path.display(), index + 1))?;
            events.push(SessionEvent::from_json(value)?);
        }
        Ok(events)
    }

    /// Project the model-visible conversation from the log. System prompts and
    /// raw model requests are not messages; they are represented by
    /// `model.request` events and assembled by the runtime.
    ///
    /// Compaction: a `compaction.summary` event with `policy:"summary"`
    /// replaces the first `covered_events` derived messages with a single
    /// system message carrying the summary, i.e. the model sees
    /// `[summary, retained tail]` in the original order. `policy:"truncate"`
    /// markers carry no summary (the runtime already clamped the tail) and are
    /// ignored here. A malformed event (missing/empty summary, unknown policy,
    /// `covered_events` beyond the current message count) is ignored instead of
    /// destroying model-visible history.
    pub fn derive_messages(&self, session: &str) -> Result<Vec<DerivedMessage>, String> {
        let mut messages = Vec::new();
        // Consecutive TOOL_CALL events belong to one model step and must be
        // replayed as a single assistant message with a `tools` array. Splitting
        // them into separate assistant messages loses the pairing with the
        // following tool results and native providers reject the history.
        let mut pending_calls: Vec<(String, Value)> = Vec::new();
        let mut pending_reasoning: Option<String> = None;
        for event in self.events(session)? {
            match event.event_type.as_str() {
                USER_MESSAGE | ASSISTANT_MESSAGE => {
                    flush_tool_calls(&mut messages, &mut pending_calls, &mut pending_reasoning);
                    let content = event
                        .data
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let role = if event.event_type == USER_MESSAGE {
                        "user"
                    } else {
                        "assistant"
                    };
                    messages.push(DerivedMessage {
                        role: role.to_string(),
                        content,
                    });
                }
                TOOL_CALL => {
                    let tool = event.data.get("tool").and_then(Value::as_str).unwrap_or("");
                    let arguments = event
                        .data
                        .get("arguments")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    if pending_reasoning.is_none() {
                        pending_reasoning = event
                            .data
                            .get("reasoning")
                            .and_then(Value::as_str)
                            .filter(|value| !value.is_empty())
                            .map(ToString::to_string);
                    }
                    pending_calls.push((tool.to_string(), arguments));
                }
                TOOL_RESULT => {
                    flush_tool_calls(&mut messages, &mut pending_calls, &mut pending_reasoning);
                    let content = event
                        .data
                        .get("observation")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    messages.push(DerivedMessage {
                        role: "tool".to_string(),
                        content,
                    });
                }
                COMPACTION_SUMMARY => {
                    flush_tool_calls(&mut messages, &mut pending_calls, &mut pending_reasoning);
                    let Some((summary, covered)) = summary_payload(&event.data) else {
                        continue;
                    };
                    if covered > messages.len() {
                        continue;
                    }
                    messages.drain(..covered);
                    messages.insert(
                        0,
                        DerivedMessage {
                            role: "system".to_string(),
                            content: summary_message_text(&summary),
                        },
                    );
                }
                _ => {}
            }
        }
        flush_tool_calls(&mut messages, &mut pending_calls, &mut pending_reasoning);
        Ok(messages)
    }

    pub fn last_seq(&self, path: &Path) -> Result<Option<u64>, String> {
        if !path.exists() {
            return Ok(None);
        }
        let file = fs::File::open(path).map_err(|err| format!("open {}: {err}", path.display()))?;
        let mut last = None;
        for line in BufReader::new(file).lines() {
            let line = line.map_err(|err| format!("read {}: {err}", path.display()))?;
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(&line)
                .map_err(|err| format!("{}: invalid json: {err}", path.display()))?;
            let seq = value
                .get("seq")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{}: missing seq", path.display()))?;
            last = Some(seq);
        }
        Ok(last)
    }
}

/// Model-visible text of the system message that replaces compacted events.
/// Shared with `agentd` so the live prompt and the resumed history agree.
/// Turn one run of TOOL_CALL events into the single assistant message the
/// model originally produced (one call or a batch).
fn flush_tool_calls(
    messages: &mut Vec<DerivedMessage>,
    pending: &mut Vec<(String, Value)>,
    reasoning: &mut Option<String>,
) {
    if pending.is_empty() {
        return;
    }
    let content = if pending.len() == 1 {
        let (name, arguments) = &pending[0];
        json!({ "tool": name, "arguments": arguments }).to_string()
    } else {
        json!({
            "tools": pending
                .iter()
                .map(|(name, arguments)| json!({ "tool": name, "arguments": arguments }))
                .collect::<Vec<_>>()
        })
        .to_string()
    };
    let content = match (serde_json::from_str::<Value>(&content), reasoning.take()) {
        (Ok(Value::Object(mut map)), Some(reasoning)) if !reasoning.is_empty() => {
            map.insert("reasoning_content".to_string(), json!(reasoning));
            Value::Object(map).to_string()
        }
        (_, Some(value)) => {
            *reasoning = Some(value);
            content
        }
        (_, None) => content,
    };
    messages.push(DerivedMessage {
        role: "assistant".to_string(),
        content,
    });
    pending.clear();
}

pub fn summary_message_text(summary: &str) -> String {
    format!(
        "Summary of the earlier conversation (compacted):\n{}",
        summary.trim()
    )
}

/// Extract `(summary, covered_events)` from a `compaction.summary` payload.
///
/// Only `policy:"summary"` payloads are actionable; everything else (truncate
/// markers, unknown policies, empty summaries, non-numeric counters) yields
/// `None` and the event is skipped by [`SessionLog::derive_messages`].
fn summary_payload(data: &Value) -> Option<(String, usize)> {
    if data.get("policy").and_then(Value::as_str) != Some(COMPACTION_POLICY_SUMMARY) {
        return None;
    }
    let summary = data.get("summary").and_then(Value::as_str)?.trim();
    if summary.is_empty() {
        return None;
    }
    let covered = usize::try_from(data.get("covered_events").and_then(Value::as_u64)?).ok()?;
    if covered == 0 {
        return None;
    }
    Some((summary.to_string(), covered))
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

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("harnessos-session-{nanos}"))
    }

    #[test]
    fn appends_and_reads_events() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        let first = log
            .append("s-abc", SESSION_START, json!({"model":"m"}))
            .expect("append");
        assert_eq!(first.seq, 1);
        let second = log
            .append("s-abc", USER_MESSAGE, json!({"content":"hello"}))
            .expect("append");
        assert_eq!(second.seq, 2);

        let events = log.events("s-abc").expect("events");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event_type, SESSION_START);
        assert_eq!(events[1].data["content"], "hello");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn derives_model_messages() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        log.append("s-abc", USER_MESSAGE, json!({"content":"hi"}))
            .unwrap();
        log.append("s-abc", ASSISTANT_MESSAGE, json!({"content":"hello"}))
            .unwrap();
        log.append("s-abc", TOOL_RESULT, json!({"observation":"42"}))
            .unwrap();
        let messages = log.derive_messages("s-abc").expect("derive");
        assert_eq!(
            messages,
            vec![
                DerivedMessage {
                    role: "user".into(),
                    content: "hi".into()
                },
                DerivedMessage {
                    role: "assistant".into(),
                    content: "hello".into()
                },
                DerivedMessage {
                    role: "tool".into(),
                    content: "42".into()
                },
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn derives_tool_call_as_assistant_message() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        log.append("s-abc", USER_MESSAGE, json!({"content":"do it"}))
            .unwrap();
        log.append(
            "s-abc",
            TOOL_CALL,
            json!({"tool":"calc","arguments":{"expression":"2+2"}}),
        )
        .unwrap();
        log.append(
            "s-abc",
            TOOL_RESULT,
            json!({"tool":"calc","ok":true,"observation":"4"}),
        )
        .unwrap();
        let messages = log.derive_messages("s-abc").expect("derive");
        assert_eq!(messages[1].role, "assistant");
        assert!(messages[1].content.contains("\"tool\":\"calc\""));
        assert_eq!(messages[2].role, "tool");
        assert_eq!(messages[2].content, "4");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn merges_consecutive_tool_calls_into_one_assistant_batch() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        log.append("s-abc", USER_MESSAGE, json!({"content":"do it"}))
            .unwrap();
        log.append(
            "s-abc",
            TOOL_CALL,
            json!({"tool":"tool.load","arguments":{"names":["skill"]}}),
        )
        .unwrap();
        log.append(
            "s-abc",
            TOOL_CALL,
            json!({"tool":"app.list","arguments":{}}),
        )
        .unwrap();
        log.append(
            "s-abc",
            TOOL_RESULT,
            json!({"tool":"tool.load","ok":true,"observation":"loaded"}),
        )
        .unwrap();
        log.append(
            "s-abc",
            TOOL_RESULT,
            json!({"tool":"app.list","ok":true,"observation":"{}"}),
        )
        .unwrap();
        let messages = log.derive_messages("s-abc").expect("derive");
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[1].role, "assistant");
        let batch: Value = serde_json::from_str(&messages[1].content).expect("batch json");
        assert_eq!(batch["tools"].as_array().map(Vec::len), Some(2));
        assert_eq!(messages[2].role, "tool");
        assert_eq!(messages[3].role, "tool");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn survives_reopen_and_continues_sequence() {
        let dir = temp_dir();
        {
            let log = SessionLog::open(&dir).expect("open");
            log.append("s-abc", USER_MESSAGE, json!({"content":"one"}))
                .unwrap();
        }
        let log = SessionLog::open(&dir).expect("reopen");
        let event = log
            .append("s-abc", ASSISTANT_MESSAGE, json!({"content":"two"}))
            .unwrap();
        assert_eq!(event.seq, 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_compaction_replaces_covered_messages_in_order() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        log.append("s-abc", USER_MESSAGE, json!({"content":"u1"}))
            .unwrap();
        log.append("s-abc", ASSISTANT_MESSAGE, json!({"content":"a1"}))
            .unwrap();
        log.append("s-abc", USER_MESSAGE, json!({"content":"u2"}))
            .unwrap();
        log.append("s-abc", ASSISTANT_MESSAGE, json!({"content":"a2"}))
            .unwrap();
        log.append(
            "s-abc",
            COMPACTION_SUMMARY,
            json!({"policy":"summary","summary":"goals: ship v1","covered_events":2}),
        )
        .unwrap();
        log.append("s-abc", USER_MESSAGE, json!({"content":"u3"}))
            .unwrap();
        let messages = log.derive_messages("s-abc").expect("derive");
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0].role, "system");
        assert_eq!(messages[0].content, summary_message_text("goals: ship v1"));
        assert_eq!(messages[1].content, "u2");
        assert_eq!(messages[2].content, "a2");
        assert_eq!(messages[3].content, "u3");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repeated_compaction_folds_previous_summary() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        log.append("s-abc", USER_MESSAGE, json!({"content":"u1"}))
            .unwrap();
        log.append("s-abc", ASSISTANT_MESSAGE, json!({"content":"a1"}))
            .unwrap();
        log.append(
            "s-abc",
            COMPACTION_SUMMARY,
            json!({"policy":"summary","summary":"first","covered_events":1}),
        )
        .unwrap();
        // Derivable order now: [system first, a1].
        log.append("s-abc", USER_MESSAGE, json!({"content":"u2"}))
            .unwrap();
        log.append(
            "s-abc",
            COMPACTION_SUMMARY,
            json!({"policy":"summary","summary":"second","covered_events":2}),
        )
        .unwrap();
        log.append("s-abc", USER_MESSAGE, json!({"content":"u3"}))
            .unwrap();
        let messages = log.derive_messages("s-abc").expect("derive");
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0].content, summary_message_text("second"));
        assert_eq!(messages[1].content, "u2");
        assert_eq!(messages[2].content, "u3");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncate_compaction_marker_is_ignored() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        log.append("s-abc", USER_MESSAGE, json!({"content":"keep me"}))
            .unwrap();
        log.append(
            "s-abc",
            COMPACTION_SUMMARY,
            json!({"policy":"truncate","omitted":7}),
        )
        .unwrap();
        let messages = log.derive_messages("s-abc").expect("derive");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].content, "keep me");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_compaction_events_are_ignored() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        log.append("s-abc", USER_MESSAGE, json!({"content":"u1"}))
            .unwrap();
        // Negative cases: summary with no policy, empty summary, non-string
        // summary, zero/overflowing counters, unknown policy.
        let bad = [
            json!({"summary":"x","covered_events":1}),
            json!({"policy":"summary","summary":"","covered_events":1}),
            json!({"policy":"summary","summary":42,"covered_events":1}),
            json!({"policy":"summary","summary":"x","covered_events":0}),
            json!({"policy":"summary","summary":"x","covered_events":99}),
            json!({"policy":"summary","summary":"x"}),
            json!({"policy":"everything","summary":"x","covered_events":1}),
        ];
        for payload in bad {
            log.append("s-abc", COMPACTION_SUMMARY, payload).unwrap();
        }
        let messages = log.derive_messages("s-abc").expect("derive");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[0].content, "u1");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_path_injection() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        assert!(log.path("../escape").is_err());
        assert!(log.path("s-abc/../../x").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_session_is_empty() {
        let dir = temp_dir();
        let log = SessionLog::open(&dir).expect("open");
        assert!(log.events("s-missing").unwrap().is_empty());
        assert!(log.derive_messages("s-missing").unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
