//! AG-UI v1 event adapter for the internal `chat_stream` events.
//!
//! The adapter is deliberately pure: it does not authorize approvals and does
//! not expose prompts or tool arguments beyond the event contract.

use serde_json::{json, Value};

pub struct Mapper<'a> {
    pub run_id: &'a str,
    /// Session id. The UI does not invent one: the first `start` event from
    /// agentd carries the real session and the mapper switches to it.
    pub thread_id: String,
    pub message_id: &'a str,
}

impl Mapper<'_> {
    /// Adopt the session id reported by agentd (`{"event":"start","session":…}`).
    pub fn adopt_session(&mut self, event: &Value) {
        if let Some(session) = event.get("session").and_then(Value::as_str) {
            if !session.is_empty() {
                self.thread_id = session.to_string();
            }
        }
    }

    pub fn map(&self, event: &Value) -> Vec<Value> {
        let kind = event.get("event").and_then(Value::as_str).unwrap_or("");
        match kind {
            "start" => vec![json!({
                "type": "RUN_STARTED",
                "threadId": self.thread_id,
                "runId": self.run_id
            })],
            "step" => vec![json!({
                "type": "STEP_STARTED",
                "step": event.get("step").cloned().unwrap_or(Value::Null)
            })],
            "token" => vec![json!({
                "type": "TEXT_MESSAGE_CONTENT",
                "messageId": self.message_id,
                "delta": event.get("text").and_then(Value::as_str).unwrap_or("")
            })],
            "reasoning" => vec![json!({
                "type": "CUSTOM",
                "name": "harness.reasoning",
                "value": { "delta": event.get("text").and_then(Value::as_str).unwrap_or("") }
            })],
            "tool" => {
                let name = event.get("name").and_then(Value::as_str).unwrap_or("tool");
                let id = event
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("call-{name}"));
                vec![
                    json!({
                        "type": "TOOL_CALL_START",
                        "toolCallId": id,
                        "toolCallName": name
                    }),
                    json!({
                        "type": "TOOL_CALL_ARGS",
                        "toolCallId": id,
                        "delta": event.get("arguments").cloned().unwrap_or_else(|| json!({})).to_string()
                    }),
                ]
            }
            "tool_result" => {
                let name = event.get("name").and_then(Value::as_str).unwrap_or("tool");
                let id = event
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("call-{name}"));
                vec![json!({
                    "type": "TOOL_CALL_RESULT",
                    "toolCallId": id,
                    "content": event.get("observation").and_then(Value::as_str).unwrap_or(""),
                    "isError": !event.get("ok").and_then(Value::as_bool).unwrap_or(false),
                    "meta": event.get("meta").cloned().unwrap_or(Value::Null)
                })]
            }
            "ui" => vec![json!({
                "type": "CUSTOM",
                "name": "harness.ui",
                "value": { "messages": event.get("messages").cloned().unwrap_or(Value::Null) }
            })],
            "todo_update" => vec![json!({
                "type": "CUSTOM",
                "name": "harness.todos",
                "value": { "todos": event.get("todos").cloned().unwrap_or(Value::Null) }
            })],
            "user_question" => vec![json!({
                "type": "CUSTOM",
                "name": "harness.user.question",
                "value": {
                    "question": event.get("question").cloned().unwrap_or(Value::Null),
                    "options": event.get("options").cloned().unwrap_or(Value::Null),
                    "session": event.get("session").cloned().unwrap_or(Value::Null)
                }
            })],
            "approval_required" => vec![json!({
                "type": "CUSTOM",
                "name": "harness.approval.required",
                "value": {
                    "tool": event.get("tool").cloned().unwrap_or(Value::Null),
                    "arguments": event.get("arguments").cloned().unwrap_or(Value::Null),
                    "state_digest": event.get("state_digest").cloned().unwrap_or(Value::Null),
                    "question": event.get("question").cloned().unwrap_or(Value::Null)
                }
            })],
            "final" => vec![
                json!({"type": "TEXT_MESSAGE_END", "messageId": self.message_id}),
                json!({
                    "type": "RUN_FINISHED",
                    "threadId": self.thread_id,
                    "runId": self.run_id,
                    "result": {
                        "answer": event.get("answer").cloned().unwrap_or(Value::Null),
                        "steps": event.get("steps").cloned().unwrap_or(Value::Null),
                        "tokensIn": event.get("tokens_in").cloned().unwrap_or(Value::Null),
                        "tokensOut": event.get("tokens_out").cloned().unwrap_or(Value::Null)
                    }
                }),
            ],
            "cancelled" | "run.cancelled" => vec![
                json!({
                    "type": "CUSTOM",
                    "name": "harness.cancelled",
                    "value": {
                        "session": event.get("session").cloned().unwrap_or_else(|| json!(self.thread_id)),
                    }
                }),
                json!({
                    "type": "RUN_FINISHED",
                    "threadId": self.thread_id,
                    "runId": self.run_id,
                    "result": {
                        "cancelled": true
                    }
                }),
            ],
            "error" => vec![json!({
                "type": "RUN_ERROR",
                "threadId": self.thread_id,
                "runId": self.run_id,
                "message": event.get("message").and_then(Value::as_str).unwrap_or("agent error")
            })],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapper() -> Mapper<'static> {
        Mapper {
            run_id: "run-1",
            thread_id: "s-1".to_string(),
            message_id: "msg-1",
        }
    }

    #[test]
    fn adopts_session_from_agent() {
        let mut m = mapper();
        m.adopt_session(&json!({"event":"start","session":"s-real"}));
        assert_eq!(m.thread_id, "s-real");
        let started = m.map(&json!({"event":"start","session":"s-real"}));
        assert_eq!(started[0]["threadId"], "s-real");
        // An empty/absent session must not clobber the current thread.
        m.adopt_session(&json!({"event":"step","step":1}));
        assert_eq!(m.thread_id, "s-real");
    }

    #[test]
    fn maps_core_events() {
        let events = mapper().map(&json!({"event":"start","session":"s-1"}));
        assert_eq!(events[0]["type"], "RUN_STARTED");
        let token = mapper().map(&json!({"event":"token","text":"hi"}));
        assert_eq!(token[0]["delta"], "hi");
        let tool =
            mapper().map(&json!({"event":"tool","name":"calc","arguments":{"expression":"2+2"}}));
        assert_eq!(tool[0]["type"], "TOOL_CALL_START");
        assert_eq!(tool[1]["type"], "TOOL_CALL_ARGS");
        let result =
            mapper().map(&json!({"event":"tool_result","name":"calc","ok":true,"observation":"4"}));
        assert_eq!(result[0]["type"], "TOOL_CALL_RESULT");
    }

    #[test]
    fn reasoning_maps_to_custom_delta() {
        let events = mapper().map(&json!({"event":"reasoning","text":"need a plan"}));
        assert_eq!(events[0]["type"], "CUSTOM");
        assert_eq!(events[0]["name"], "harness.reasoning");
        assert_eq!(events[0]["value"]["delta"], "need a plan");
    }

    #[test]
    fn approval_is_display_only() {
        let events = mapper().map(&json!({
            "event":"approval_required",
            "tool":"fs.write",
            "arguments":{"path":"/work/x"},
            "state_digest":"sha256:x"
        }));
        assert_eq!(events[0]["type"], "CUSTOM");
        assert_eq!(events[0]["name"], "harness.approval.required");
        assert_eq!(events[0]["value"]["state_digest"], "sha256:x");
        assert!(!events[0].to_string().contains("approved"));
    }

    #[test]
    fn todo_update_maps_to_checklist_event() {
        let events = mapper().map(&json!({
            "event":"todo_update",
            "todos":[{"content":"read","status":"pending"}]
        }));
        assert_eq!(events[0]["type"], "CUSTOM");
        assert_eq!(events[0]["name"], "harness.todos");
    }

    #[test]
    fn user_question_is_custom_and_finishes_run() {
        let events = mapper().map(&json!({
            "event":"user_question",
            "session":"s-1",
            "question":"Which file?",
            "options":["a","b"]
        }));
        assert_eq!(events[0]["type"], "CUSTOM");
        assert_eq!(events[0]["name"], "harness.user.question");
        assert_eq!(events[0]["value"]["session"], "s-1");
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn final_ends_message_and_run() {
        let events = mapper().map(&json!({"event":"final","answer":"ok","steps":1}));
        assert_eq!(events[0]["type"], "TEXT_MESSAGE_END");
        assert_eq!(events[1]["type"], "RUN_FINISHED");
    }

    #[test]
    fn cancelled_emits_custom_and_finished_with_flag() {
        let events = mapper().map(&json!({"event":"cancelled","session":"s-1"}));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["type"], "CUSTOM");
        assert_eq!(events[0]["name"], "harness.cancelled");
        assert_eq!(events[1]["type"], "RUN_FINISHED");
        assert_eq!(events[1]["result"]["cancelled"], true);
    }
}
