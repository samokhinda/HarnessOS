//! HTTP client for the local llama-server endpoint (health, completion, chat).
//!
//! Stage 2 needs three things from the LLM service: a health probe, a one-shot
//! self-test that proves the model actually generates, and a status record for
//! the control API. We deliberately avoid an HTTP dependency: the server is on
//! localhost and answers with `Content-Length`, so plain TCP is enough.
//!
//! Note: llama-server keeps the connection alive (`Keep-Alive`), therefore the
//! client stops at `Content-Length` bytes instead of waiting for EOF.

use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Low-cardinality `error.type` for a client error, derived from the
/// structured `LLM_HTTP_*` markers emitted on the error paths above.
pub fn error_kind(message: &str) -> &'static str {
    if message.contains("cancelled") {
        return "cancelled";
    }
    if let Some(index) = message.find("LLM_HTTP_") {
        let rest = &message[index + "LLM_HTTP_".len()..];
        let code = rest
            .split(|ch: char| !ch.is_ascii_digit())
            .next()
            .unwrap_or("");
        match code {
            "401" | "403" => return "authentication_error",
            "429" => return "rate_limit",
            c if c.starts_with('5') => return "http_5xx",
            _ => return "http_error",
        }
    }
    if message.contains("timed out")
        || message.contains("Would block")
        || message.contains("os error 11")
    {
        return "timeout";
    }
    if message.contains("empty chat completion")
        || message.contains("empty streamed completion")
        || message.contains("empty response from the LLM gateway")
    {
        return "empty_completion";
    }
    if message.contains("malformed http response") {
        return "malformed_response";
    }
    "_OTHER"
}

pub const LLM_ADDR: &str = "127.0.0.1:8080";
pub const LOCAL_LLM_ADDR: &str = "127.0.0.1:8081";
// Keep the self-test tiny: it must fit into the emulated/CI budget, and the
// chat template alone would add ~35 prompt tokens through /v1/chat/completions.
const SELFTEST_PROMPT: &str = "The capital of Russia is";
const SELFTEST_MAX_TOKENS: u32 = 3;

/// Default request/read budget for one model call. Generous on purpose: a CI
/// guest without KVM (pure TCG) needs many minutes to prefill a tool-call
/// prompt before the first streamed chunk arrives. The old 600 s budget killed
/// the Agent Forge run with `Resource temporarily unavailable`; 1800 s was
/// still too tight for the 16-tool create-agent prompt (~25-30 min of prefill
/// in TCG), so the whole chain (llm-client, llmgw, harnessctl, harnessd rpc)
/// now budgets 3600 s per call.
const DEFAULT_CHAT_TIMEOUT: Duration = Duration::from_secs(3600);

/// Per-call model authorization context. Agent runtime passes the profile and
/// session selected for the current run; legacy/admin callers omit it and fall
/// back to the process environment.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModelCall<'a> {
    pub profile: Option<&'a str>,
    pub session: Option<&'a str>,
    /// Per-session reasoning effort (low|medium|high); None means off.
    pub effort: Option<&'a str>,
}

fn header_value(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':')))
    .then_some(value)
}

/// Optional broker token for agent-originated model calls. The runtime gets a
/// token file path in its environment; admin/selftest calls omit it.
fn agent_auth_header(context: Option<&ModelCall<'_>>) -> String {
    let Ok(path) = std::env::var("HARNESS_AGENT_TOKEN_FILE") else {
        return String::new();
    };
    let Ok(token) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let token = token.trim();
    if token.is_empty() {
        return String::new();
    }
    let mut headers = format!("X-Harness-Agent-Token: {token}\r\n");
    let profile = context
        .and_then(|context| context.profile)
        .map(ToString::to_string)
        .or_else(|| std::env::var("HARNESS_AGENT_MODEL_PROFILE").ok());
    if let Some(profile) = profile.as_deref().and_then(header_value) {
        headers.push_str(&format!("X-Harness-Model-Profile: {profile}\r\n"));
    }
    if let Some(session) = context
        .and_then(|context| context.session)
        .and_then(header_value)
    {
        headers.push_str(&format!("X-Harness-Session: {session}\r\n"));
    }
    if let Ok(thinking) = std::env::var("HARNESS_AGENT_THINKING") {
        if let Some(thinking) = header_value(&thinking) {
            headers.push_str(&format!("X-Harness-Thinking: {thinking}\r\n"));
        }
    }
    if let Some(effort) = context
        .and_then(|context| context.effort)
        .and_then(header_value)
    {
        headers.push_str(&format!("X-Harness-Effort: {effort}\r\n"));
    }
    headers
}

/// One chat message in the OpenAI-compatible format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_string(),
            content: content.into(),
        }
    }
}

/// Native tool definition accepted by the unified model request. Agentd
/// builds these from its per-step `ToolStep`; local and cloud profiles receive
/// the same definitions.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// One canonical native tool call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// Result of one chat completion.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatReply {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// Provider-reported prompt cache hit tokens (OpenAI/DeepSeek/Anthropic).
    pub cache_read_tokens: u64,
    /// Provider-reported prompt cache write tokens (Anthropic).
    pub cache_write_tokens: u64,
    /// Input tokens not served from cache. Derived safely when a provider does
    /// not report it explicitly.
    pub uncached_input_tokens: u64,
    /// Hidden reasoning returned by thinking-capable providers (DeepSeek).
    /// It must be passed back on assistant tool-call messages.
    pub reasoning: String,
    /// Provider-assigned response/completion id (`gen_ai.response.id`).
    pub response_id: Option<String>,
    /// Model name returned by the provider (`gen_ai.response.model`).
    pub response_model: Option<String>,
    /// Stop reasons aligned with the provider's choices/candidates
    /// (`gen_ai.response.finish_reasons`).
    pub finish_reasons: Vec<String>,
    /// Full-response cache indicator (`gen_ai.response.cached`).
    pub cached: bool,
    /// Provider-reported service tier (`gen_ai.response.service_tier`).
    pub service_tier: Option<String>,
}

/// Normalize provider-specific cache usage into (read, write, uncached).
/// Unknown fields are ignored: an older gateway simply reports zero.
fn parse_cache_usage(usage: &Value, tokens_in: u64) -> (u64, u64, u64) {
    let mut read = usage
        .get("prompt_tokens_details")
        .and_then(|details| details.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let deepseek_hit = usage
        .get("prompt_cache_hit_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if deepseek_hit > read {
        read = deepseek_hit;
    }
    let anthropic_read = usage
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if anthropic_read > read {
        read = anthropic_read;
    }
    if let Some(generic) = usage.get("cache_read_tokens").and_then(Value::as_u64) {
        if generic > read {
            read = generic;
        }
    }
    let mut write = usage
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if let Some(generic) = usage.get("cache_write_tokens").and_then(Value::as_u64) {
        if generic > write {
            write = generic;
        }
    }
    let input = if tokens_in > 0 {
        tokens_in
    } else {
        usage
            .get("prompt_cache_hit_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .saturating_add(
                usage
                    .get("prompt_cache_miss_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
            )
    };
    let read = read.min(input);
    let write = write.min(input.saturating_sub(read));
    let uncached = input.saturating_sub(read + write);
    (read, write, uncached)
}

/// Call `/v1/chat/completions` and return the assistant message plus usage.
pub fn chat(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
) -> Result<ChatReply, String> {
    chat_with_grammar(addr, model, messages, max_tokens, temperature, None)
}

/// Like [`chat`], but optionally constrains the completion with a GBNF grammar.
pub fn chat_with_grammar(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    grammar: Option<&str>,
) -> Result<ChatReply, String> {
    chat_with_grammar_context(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        grammar,
        None,
    )
}

/// Like [`chat_with_grammar`], with an explicit per-run model/profile/session.
pub fn chat_with_grammar_context(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    grammar: Option<&str>,
    context: Option<&ModelCall<'_>>,
) -> Result<ChatReply, String> {
    chat_with_deadline(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        grammar,
        None,
        DEFAULT_CHAT_TIMEOUT,
        context,
        None,
    )
}

/// Chat with native tools. This is the model transport used by agentd for all
/// profiles: tool schemas travel in the request `tools` field and the response
/// tool calls are normalized into the internal JSON action envelope.
pub fn chat_with_tools_context(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    tools: &[ToolSchema],
    context: Option<&ModelCall<'_>>,
) -> Result<ChatReply, String> {
    chat_with_deadline(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        None,
        Some(tools),
        DEFAULT_CHAT_TIMEOUT,
        context,
        None,
    )
}

/// Native-tool chat with a cancellation probe. The probe is consulted before
/// the request and after the reply; callers that need mid-generation cancel
/// use the streaming variant.
#[allow(clippy::too_many_arguments)] // mirrors chat_with_tools_context plus one probe
pub fn chat_with_tools_context_cancel(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    tools: &[ToolSchema],
    context: Option<&ModelCall<'_>>,
    should_cancel: Option<&dyn Fn() -> bool>,
) -> Result<ChatReply, String> {
    chat_with_deadline(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        None,
        Some(tools),
        DEFAULT_CHAT_TIMEOUT,
        context,
        should_cancel,
    )
}

/// Like [`chat`], but bounded by an explicit timeout. Best-effort callers
/// (e.g. transcript compaction) use this so an overloaded/slow model cannot
/// block the main loop: the call fails fast and the caller falls back.
pub fn chat_with_timeout(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    timeout: Duration,
) -> Result<ChatReply, String> {
    chat_with_timeout_context(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        timeout,
        None,
    )
}

/// Like [`chat_with_timeout`], with an explicit per-run model/profile/session.
pub fn chat_with_timeout_context(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    timeout: Duration,
    context: Option<&ModelCall<'_>>,
) -> Result<ChatReply, String> {
    chat_with_deadline(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        None,
        None,
        timeout,
        context,
        None,
    )
}

fn parse_internal_tool_calls(content: &str) -> Option<Vec<(String, Value)>> {
    let value: Value = serde_json::from_str(content.trim()).ok()?;
    if let Some(name) = value.get("tool").and_then(Value::as_str) {
        let arguments = value.get("arguments").cloned().unwrap_or_else(|| json!({}));
        return Some(vec![(name.to_string(), arguments)]);
    }
    let items = value.get("tools")?.as_array()?;
    let calls = items
        .iter()
        .filter_map(|item| {
            let name = item.get("tool").and_then(Value::as_str)?;
            let arguments = item.get("arguments").cloned().unwrap_or_else(|| json!({}));
            Some((name.to_string(), arguments))
        })
        .collect::<Vec<_>>();
    (!calls.is_empty()).then_some(calls)
}

/// Convert agentd's internal assistant/tool history into native tool-call
/// messages. Historical JSON tool calls are mapped to assistant tool_calls
/// with stable per-request ids; following tool messages are paired with them.
/// Tool messages without a preceding call are flattened to user text so old
/// sessions remain valid input for native providers.
/// Provider-safe wire name. OpenAI-compatible APIs restrict function names to
/// [A-Za-z0-9_-], while HarnessOS keeps dotted names internally (web.search).
/// The mapping is deterministic; the response is mapped back before it reaches
/// agentd, so all internal logic keeps dotted names.
fn wire_tool_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
            out.push(character);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "tool".to_string()
    } else {
        out
    }
}

/// Deterministic internal→wire map for the current tool list, disambiguating
/// collisions such as `a.b` vs `a_b` with a stable numeric suffix.
fn wire_name_map(tools: &[ToolSchema]) -> std::collections::HashMap<String, String> {
    let mut used: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut map = std::collections::HashMap::new();
    for tool in tools {
        let base = wire_tool_name(&tool.name);
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while used.contains_key(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        used.insert(candidate.clone(), tool.name.clone());
        map.insert(tool.name.clone(), candidate);
    }
    map
}

fn wire_name_for(name: &str, tools: &[ToolSchema]) -> String {
    wire_name_map(tools)
        .get(name)
        .cloned()
        .unwrap_or_else(|| wire_tool_name(name))
}

fn internal_tool_name(wire: &str, tools: &[ToolSchema]) -> String {
    let mut used: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for tool in tools {
        let base = wire_tool_name(&tool.name);
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while used.contains_key(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        if candidate == wire {
            return tool.name.clone();
        }
        used.insert(candidate, tool.name.clone());
    }
    wire.to_string()
}

/// Whether the active model profile runs in thinking mode. DeepSeek rejects a
/// tool-call history without `reasoning_content` as soon as thinking is enabled,
/// even if earlier turns were generated while thinking was off.
fn profile_thinking_enabled(profile: Option<&str>) -> bool {
    if let Ok(flag) = std::env::var("HARNESS_AGENT_THINKING") {
        match flag.trim() {
            "enabled" => return true,
            "disabled" => return false,
            _ => {}
        }
    }
    let path = std::env::var("HARNESSOS_LLM_PROFILES")
        .unwrap_or_else(|_| "/var/lib/harness/llm/profiles.json".to_string());
    match profile_thinking_enabled_from(Path::new(&path), profile) {
        Some(enabled) => enabled,
        // The state overlay is root-only (0600 in a 0700 dir). Agent
        // processes cannot read it, so for cloud profiles assume thinking may
        // be enabled and always pass reasoning_content on tool-call history.
        // Local/DMR profiles keep the history-only heuristic.
        None => !matches!(profile, Some("local" | "dmr") | None),
    }
}

fn profile_thinking_enabled_from(path: &Path, profile: Option<&str>) -> Option<bool> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return None;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return None;
    };
    let active_file = value["active_file"]
        .as_str()
        .unwrap_or("/var/lib/harness/llm-active");
    let active = std::fs::read_to_string(active_file)
        .ok()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .or_else(|| value["default"].as_str().map(ToString::to_string));
    let name = match profile.map(ToString::to_string).or(active) {
        Some(name) => name,
        None => return Some(false),
    };
    let Some(profile_value) = value["profiles"].get(&name) else {
        return Some(false);
    };
    Some(match profile_value["thinking"].as_str() {
        Some("enabled") => true,
        Some("disabled") => false,
        _ => value["thinking"].as_bool().unwrap_or(false),
    })
}

fn native_request_messages(
    messages: &[ChatMessage],
    profile: Option<&str>,
    tools: &[ToolSchema],
) -> Vec<Value> {
    // DeepSeek thinking mode requires reasoning_content on assistant tool-call
    // messages. Once any assistant message in the history carries it, or the
    // active profile enables thinking, keep the field present even for steps
    // that produced no reasoning text.
    let history_reasoning = messages.iter().any(|message| {
        message.role == "assistant"
            && serde_json::from_str::<Value>(message.content.trim())
                .ok()
                .and_then(|value| value.get("reasoning_content").cloned())
                .is_some()
    });
    native_request_messages_with_tools(
        messages,
        history_reasoning || profile_thinking_enabled(profile),
        tools,
    )
}

#[cfg(test)]
fn native_request_messages_with_thinking(
    messages: &[ChatMessage],
    thinking_mode: bool,
) -> Vec<Value> {
    native_request_messages_with_tools(messages, thinking_mode, &[])
}

fn native_request_messages_with_tools(
    messages: &[ChatMessage],
    thinking_mode: bool,
    tools: &[ToolSchema],
) -> Vec<Value> {
    let mut out = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut counter = 0usize;
    for message in messages {
        // OpenAI-compatible APIs require every tool_call id to be answered
        // before the next non-tool message. Older transcript shapes (for
        // example a denied batch) can contain fewer tool messages; close the
        // gap with an explicit synthetic result instead of failing the whole
        // request.
        if message.role != "tool" && !pending.is_empty() {
            for id in pending.drain(..) {
                out.push(json!({
                    "role": "tool",
                    "tool_call_id": id,
                    "content": "tool call did not produce a result"
                }));
            }
        }
        match message.role.as_str() {
            "assistant" => {
                if let Some(calls) = parse_internal_tool_calls(&message.content) {
                    pending.clear();
                    let reasoning = serde_json::from_str::<Value>(message.content.trim())
                        .ok()
                        .and_then(|value| {
                            value
                                .get("reasoning_content")
                                .and_then(Value::as_str)
                                .map(ToString::to_string)
                        })
                        .unwrap_or_default();
                    let mut tool_calls = Vec::new();
                    for (name, arguments) in calls {
                        counter += 1;
                        let id = format!("call_{counter}");
                        pending.push(id.clone());
                        let raw_arguments =
                            serde_json::to_string(&arguments).unwrap_or_else(|_| "{}".to_string());
                        tool_calls.push(json!({
                            "id": id,
                            "type": "function",
                            "function": {"name": wire_name_for(&name, tools), "arguments": raw_arguments}
                        }));
                    }
                    let mut assistant = json!({
                        "role": "assistant",
                        "content": "",
                        "tool_calls": tool_calls
                    });
                    if !reasoning.is_empty() || thinking_mode {
                        assistant["reasoning_content"] = json!(reasoning);
                    }
                    out.push(assistant);
                } else {
                    pending.clear();
                    out.push(json!({"role": "assistant", "content": message.content}));
                }
            }
            "tool" => {
                if let Some(id) = (!pending.is_empty()).then(|| pending.remove(0)) {
                    out.push(json!({
                        "role": "tool",
                        "tool_call_id": id,
                        "content": message.content
                    }));
                } else {
                    out.push(json!({
                        "role": "user",
                        "content": format!("Tool result: {}", message.content)
                    }));
                }
            }
            role => out.push(json!({"role": role, "content": message.content})),
        }
    }
    for id in pending.drain(..) {
        out.push(json!({
            "role": "tool",
            "tool_call_id": id,
            "content": "tool call did not produce a result"
        }));
    }
    out
}

fn native_tool_json(tools: &[ToolSchema]) -> Vec<Value> {
    let names = wire_name_map(tools);
    // Cache one serialized tool entry per (wire name, description, schema).
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Value>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.len() > 512 {
        guard.clear();
    }
    tools
        .iter()
        .map(|tool| {
            let wire = names
                .get(&tool.name)
                .cloned()
                .unwrap_or_else(|| wire_tool_name(&tool.name));
            let key = format!(
                "{wire}||{}||{}",
                tool.description,
                serde_json::to_string(&tool.parameters).unwrap_or_default()
            );
            if let Some(entry) = guard.get(&key) {
                return entry.clone();
            }
            let entry = json!({
                "type": "function",
                "function": {
                    "name": wire,
                    "description": tool.description,
                    "parameters": tool.parameters
                }
            });
            guard.insert(key, entry.clone());
            entry
        })
        .collect()
}

fn response_tool_calls(message: &Value, tools: &[ToolSchema]) -> Vec<ToolCall> {
    let Some(items) = message.get("tool_calls").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let name = item
                .get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .or_else(|| item.get("name").and_then(Value::as_str))?;
            let raw = item
                .get("function")
                .and_then(|function| function.get("arguments"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            let arguments = match raw {
                Value::String(text) => {
                    serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text))
                }
                other => other,
            };
            let id = item["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("call_{}", index + 1));
            Some(ToolCall {
                id,
                name: internal_tool_name(name, tools),
                arguments,
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn chat_with_deadline(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    grammar: Option<&str>,
    tools: Option<&[ToolSchema]>,
    timeout: Duration,
    context: Option<&ModelCall<'_>>,
    should_cancel: Option<&dyn Fn() -> bool>,
) -> Result<ChatReply, String> {
    if should_cancel.is_some_and(|cancel| cancel()) {
        return Err("cancelled".to_string());
    }
    let message_values = if tools.is_some() {
        native_request_messages(
            messages,
            context.and_then(|call| call.profile),
            tools.unwrap_or(&[]),
        )
    } else {
        messages
            .iter()
            .map(|message| json!({"role": message.role, "content": message.content}))
            .collect::<Vec<_>>()
    };
    let mut payload = json!({
        "model": model,
        "messages": message_values,
        "max_tokens": max_tokens,
        "temperature": temperature,
        "stream": false,
    });
    if let Some(tools) = tools {
        payload["tools"] = Value::Array(native_tool_json(tools));
        payload["tool_choice"] = json!("auto");
    }
    if let Some(grammar) = grammar {
        payload["grammar"] = serde_json::Value::String(grammar.to_string());
    }
    let payload = payload.to_string();

    let raw = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n{token}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        payload.len(),
        payload,
        token = agent_auth_header(context)
    );
    let (status, body) = request(addr, &raw, timeout)?;
    if should_cancel.is_some_and(|cancel| cancel()) {
        return Err("cancelled".to_string());
    }
    if status != 200 {
        return Err(format!(
            "LLM_HTTP_{status}: {}",
            body.chars().take(200).collect::<String>()
        ));
    }

    let value: Value = serde_json::from_str(&body).map_err(|err| format!("invalid json: {err}"))?;
    let message = &value["choices"][0]["message"];
    let tool_calls = response_tool_calls(message, tools.unwrap_or(&[]));
    let content = message["content"].as_str().unwrap_or("").trim().to_string();
    if content.is_empty() && tool_calls.is_empty() {
        return Err(
            "empty chat completion (if thinking is enabled, reasoning may have used the whole max_tokens budget)"
                .to_string(),
        );
    }
    let tokens_in = value["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let tokens_out = value["usage"]["completion_tokens"].as_u64().unwrap_or(0);
    let (cache_read_tokens, cache_write_tokens, uncached_input_tokens) =
        parse_cache_usage(&value["usage"], tokens_in);
    let reasoning = message["reasoning_content"]
        .as_str()
        .or_else(|| message["reasoning"].as_str())
        .unwrap_or("")
        .to_string();
    let response_id = value["id"].as_str().map(str::to_string);
    let response_model = value["model"].as_str().map(str::to_string);
    let finish_reasons = value["choices"]
        .as_array()
        .map(|choices| {
            choices
                .iter()
                .filter_map(|choice| choice["finish_reason"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let service_tier = value["service_tier"]
        .as_str()
        .or_else(|| value["usage"]["service_tier"].as_str())
        .map(str::to_string);
    if should_cancel.is_some_and(|cancel| cancel()) {
        return Err("cancelled".to_string());
    }
    Ok(ChatReply {
        content,
        tool_calls,
        tokens_in,
        tokens_out,
        cache_read_tokens,
        cache_write_tokens,
        uncached_input_tokens,
        reasoning,
        response_id,
        response_model,
        finish_reasons,
        // HarnessOS does not serve full-response cache hits; prompt/prefix
        // caching is reported through `cache_read_tokens`/`cache_write_tokens`.
        cached: false,
        service_tier,
    })
}

/// Streaming chat: `on_token` receives incremental assistant deltas. Returns the
/// accumulated reply and usage. Uses SSE over HTTP/1.1 (chunked or close-delimited).
#[allow(clippy::too_many_arguments)] // stable public API: model, budget, grammar and two callbacks
pub fn chat_stream(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    grammar: Option<&str>,
    on_token: &mut dyn FnMut(&str),
    on_reasoning: &mut dyn FnMut(&str),
) -> Result<ChatReply, String> {
    chat_stream_context(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        grammar,
        on_token,
        on_reasoning,
        None,
    )
}

/// Streaming chat with an explicit per-run model/profile/session.
#[allow(clippy::too_many_arguments)]
pub fn chat_stream_context(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    grammar: Option<&str>,
    on_token: &mut dyn FnMut(&str),
    on_reasoning: &mut dyn FnMut(&str),
    context: Option<&ModelCall<'_>>,
) -> Result<ChatReply, String> {
    chat_stream_impl(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        grammar,
        None,
        on_token,
        on_reasoning,
        context,
        None,
    )
}

/// Streaming chat with native tools. Used by agentd for every model profile.
#[allow(clippy::too_many_arguments)]
pub fn chat_stream_tools_context(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    tools: &[ToolSchema],
    on_token: &mut dyn FnMut(&str),
    on_reasoning: &mut dyn FnMut(&str),
    context: Option<&ModelCall<'_>>,
) -> Result<ChatReply, String> {
    chat_stream_impl(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        None,
        Some(tools),
        on_token,
        on_reasoning,
        context,
        None,
    )
}

/// Streaming native-tool chat with a cancellation probe. The probe is checked
/// while reading the response so a cancelled run closes the LLM connection
/// promptly instead of waiting for the full generation.
#[allow(clippy::too_many_arguments)]
pub fn chat_stream_tools_context_cancel(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    tools: &[ToolSchema],
    on_token: &mut dyn FnMut(&str),
    on_reasoning: &mut dyn FnMut(&str),
    context: Option<&ModelCall<'_>>,
    should_cancel: Option<&dyn Fn() -> bool>,
) -> Result<ChatReply, String> {
    chat_stream_impl(
        addr,
        model,
        messages,
        max_tokens,
        temperature,
        None,
        Some(tools),
        on_token,
        on_reasoning,
        context,
        should_cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn chat_stream_impl(
    addr: &str,
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    temperature: f32,
    grammar: Option<&str>,
    tools: Option<&[ToolSchema]>,
    on_token: &mut dyn FnMut(&str),
    on_reasoning: &mut dyn FnMut(&str),
    context: Option<&ModelCall<'_>>,
    should_cancel: Option<&dyn Fn() -> bool>,
) -> Result<ChatReply, String> {
    if should_cancel.is_some_and(|cancel| cancel()) {
        return Err("cancelled".to_string());
    }
    let message_values = if tools.is_some() {
        native_request_messages(
            messages,
            context.and_then(|call| call.profile),
            tools.unwrap_or(&[]),
        )
    } else {
        messages
            .iter()
            .map(|message| json!({"role": message.role, "content": message.content}))
            .collect::<Vec<_>>()
    };
    let mut payload = json!({
        "model": model,
        "messages": message_values,
        "max_tokens": max_tokens,
        "temperature": temperature,
        "stream": true,
    });
    if let Some(tools) = tools {
        payload["tools"] = Value::Array(native_tool_json(tools));
        payload["tool_choice"] = json!("auto");
    }
    if let Some(grammar) = grammar {
        payload["grammar"] = serde_json::Value::String(grammar.to_string());
    }
    let payload = payload.to_string();
    let raw = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n{token}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        payload.len(),
        payload,
        token = agent_auth_header(context)
    );

    let stream =
        TcpStream::connect(addr).map_err(|err| format!("cannot connect to {addr}: {err}"))?;
    let _ = stream.set_read_timeout(Some(DEFAULT_CHAT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut writer = stream.try_clone().map_err(|err| err.to_string())?;
    writer
        .write_all(raw.as_bytes())
        .map_err(|err| format!("write failed: {err}"))?;
    writer.flush().ok();

    let mut reader = std::io::BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|err| format!("read status: {err}"))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let mut chunked = false;
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|err| format!("read header: {err}"))?;
        if line == "\r\n" || line.is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        }
        if let Some(value) = lower.strip_prefix("content-length:") {
            content_length = value.trim().parse().ok();
        }
    }
    if status == 0 || status_line.trim().is_empty() {
        return Err(
            "empty response from the LLM gateway (is llama-server ready? check harnessctl health)"
                .to_string(),
        );
    }
    if status != 200 {
        return Err(format!(
            "LLM_HTTP_{status}: {} (check harnessctl health / llama-server log)",
            status_line.trim()
        ));
    }

    let cancelled = || should_cancel.is_some_and(|cancel| cancel());
    let mut body = Vec::new();
    if chunked {
        loop {
            if cancelled() {
                return Err("cancelled".to_string());
            }
            let mut size_line = String::new();
            reader
                .read_line(&mut size_line)
                .map_err(|err| format!("read chunk size: {err}"))?;
            let size = usize::from_str_radix(size_line.trim(), 16).unwrap_or(0);
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size];
            reader
                .read_exact(&mut chunk)
                .map_err(|err| format!("read chunk: {err}"))?;
            body.extend_from_slice(&chunk);
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
        }
    } else if let Some(length) = content_length {
        body.resize(length, 0);
        let mut offset = 0usize;
        while offset < length {
            if cancelled() {
                return Err("cancelled".to_string());
            }
            let read = reader
                .read(&mut body[offset..])
                .map_err(|err| format!("read body: {err}"))?;
            if read == 0 {
                break;
            }
            offset += read;
        }
        body.truncate(offset);
    } else {
        let mut offset = 0usize;
        loop {
            if cancelled() {
                return Err("cancelled".to_string());
            }
            let mut chunk = [0u8; 8192];
            let read = reader
                .read(&mut chunk)
                .map_err(|err| format!("read body: {err}"))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read]);
            offset += read;
            if offset > 64 * 1024 * 1024 {
                return Err("stream response is too large".to_string());
            }
        }
    }

    if cancelled() {
        return Err("cancelled".to_string());
    }
    let text = String::from_utf8_lossy(&body);
    let mut content = String::new();
    let mut reasoning_content = String::new();
    let mut tokens_in = 0u64;
    let mut tokens_out = 0u64;
    let mut usage_value = Value::Null;
    let mut response_id: Option<String> = None;
    let mut response_model: Option<String> = None;
    let mut service_tier: Option<String> = None;
    let mut finish_reasons: Vec<String> = Vec::new();
    let mut tool_acc: std::collections::BTreeMap<u64, (String, String, String)> =
        std::collections::BTreeMap::new();
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if response_id.is_none() {
            response_id = value["id"].as_str().map(str::to_string);
        }
        if response_model.is_none() {
            response_model = value["model"].as_str().map(str::to_string);
        }
        if service_tier.is_none() {
            service_tier = value["service_tier"]
                .as_str()
                .or_else(|| value["usage"]["service_tier"].as_str())
                .map(str::to_string);
        }
        if let Some(choices) = value["choices"].as_array() {
            for choice in choices {
                if let Some(reason) = choice["finish_reason"].as_str() {
                    if !reason.is_empty() && !finish_reasons.contains(&reason.to_string()) {
                        finish_reasons.push(reason.to_string());
                    }
                }
            }
        }
        let delta = &value["choices"][0]["delta"];
        if let Some(reasoning) = delta["reasoning_content"]
            .as_str()
            .or_else(|| delta["reasoning"].as_str())
        {
            if !reasoning.is_empty() {
                reasoning_content.push_str(reasoning);
                on_reasoning(reasoning);
            }
        }
        if let Some(part) = delta["content"].as_str() {
            content.push_str(part);
            on_token(part);
        }
        if let Some(items) = delta["tool_calls"].as_array() {
            for item in items {
                let index = item["index"].as_u64().unwrap_or(0);
                let entry = tool_acc.entry(index).or_default();
                if let Some(id) = item["id"].as_str() {
                    entry.0.push_str(id);
                }
                if let Some(name) = item["function"]["name"].as_str() {
                    entry.1.push_str(name);
                }
                if let Some(arguments) = item["function"]["arguments"].as_str() {
                    entry.2.push_str(arguments);
                }
            }
        }
        if let Some(tokens) = value["usage"]["prompt_tokens"].as_u64() {
            tokens_in = tokens;
        }
        if let Some(tokens) = value["usage"]["completion_tokens"].as_u64() {
            tokens_out = tokens;
        }
        if value.get("usage").is_some_and(|usage| !usage.is_null()) {
            usage_value = value["usage"].clone();
        }
    }
    let tool_calls = tool_acc
        .values()
        .enumerate()
        .map(|(index, (id, name, raw))| {
            let arguments =
                serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.clone()));
            ToolCall {
                id: if id.is_empty() {
                    format!("call_{}", index + 1)
                } else {
                    id.clone()
                },
                name: internal_tool_name(name, tools.unwrap_or(&[])),
                arguments,
            }
        })
        .collect::<Vec<_>>();
    if cancelled() {
        return Err("cancelled".to_string());
    }
    let (cache_read_tokens, cache_write_tokens, uncached_input_tokens) =
        parse_cache_usage(&usage_value, tokens_in);
    let final_content = content.trim().to_string();
    if final_content.is_empty() && tool_calls.is_empty() {
        return Err(
            "empty streamed completion (if thinking is enabled, reasoning may have used the whole max_tokens budget)"
                .to_string(),
        );
    }
    Ok(ChatReply {
        content: final_content,
        tool_calls,
        tokens_in,
        tokens_out,
        cache_read_tokens,
        cache_write_tokens,
        uncached_input_tokens,
        reasoning: reasoning_content,
        response_id,
        response_model,
        finish_reasons,
        // HarnessOS does not serve full-response cache hits; prompt/prefix
        // caching is reported through `cache_read_tokens`/`cache_write_tokens`.
        cached: false,
        service_tier,
    })
}

#[derive(Debug, Default)]
pub struct LlmState {
    pub ready: bool,
    pub sample: Option<String>,
    pub last_error: Option<String>,
}

pub type SharedLlmState = Arc<Mutex<LlmState>>;

/// Probe `GET /health`. llama-server answers 200 only when the model is loaded.
pub fn health(addr: &str) -> bool {
    health_path(addr, "/health")
}

fn health_path(addr: &str, path: &str) -> bool {
    let raw = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    matches!(request(addr, &raw, Duration::from_secs(3)), Ok((200, _)))
}

/// Run a tiny completion through the native `/completion` endpoint.
pub fn selftest(addr: &str, model: &str) -> Result<String, String> {
    let body = json!({
        "prompt": SELFTEST_PROMPT,
        "n_predict": SELFTEST_MAX_TOKENS,
        "temperature": 0,
        "stream": false,
    })
    .to_string();

    let raw = format!(
        "POST /completion HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let started = Instant::now();
    let (status, body) = request(addr, &raw, Duration::from_secs(300))?;
    if status != 200 {
        return Err(format!(
            "LLM_HTTP_{status}: {}",
            body.chars().take(160).collect::<String>()
        ));
    }

    let value: Value = serde_json::from_str(&body).map_err(|err| format!("invalid json: {err}"))?;
    let content = value["content"].as_str().unwrap_or("").trim().to_string();
    if content.is_empty() {
        return Err(format!(
            "empty completion after {:.1}s",
            started.elapsed().as_secs_f32()
        ));
    }
    // Normalize the sample for logs/status: "Moscow." -> "Moscow".
    let sample = content.trim_end_matches('.').trim().to_string();
    if sample.is_empty() {
        return Err(format!(
            "unusable completion after {:.1}s: {content:?}",
            started.elapsed().as_secs_f32()
        ));
    }
    let _ = model; // the /completion endpoint is model-agnostic
    Ok(sample)
}

/// Wait for the model to become healthy, then run the self-test once.
/// Fetch the gateway's active profile/model and availability flags.
pub fn gateway_status(addr: &str) -> Result<Value, String> {
    let raw = format!("GET /status HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    let (status, body) = request(addr, &raw, Duration::from_secs(5))?;
    if status != 200 {
        return Err(format!("gateway /status returned HTTP {status}"));
    }
    serde_json::from_str(&body).map_err(|err| format!("gateway /status invalid json: {err}"))
}

pub fn wait_ready(addr: &str, model: &str, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let mut last_error = String::from("llama-server not reachable");

    while Instant::now() < deadline {
        if health(addr) {
            match selftest(addr, model) {
                Ok(sample) => return Ok(sample),
                Err(err) => {
                    println!("llm: self-test attempt failed: {err}");
                    last_error = err;
                }
            }
        } else {
            last_error = "health check not ok (model still loading?)".to_string();
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    Err(last_error)
}

/// Wait for Docker Model Runner's OpenAI-compatible endpoint. DMR has no
/// llama-server `/health` or `/completion`; `/engines/v1/models` is the
/// readiness signal.
pub fn wait_ready_dmr(addr: &str, model: &str, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let mut last_error = String::from("Docker Model Runner not reachable");
    while Instant::now() < deadline {
        if health_path(addr, "/engines/v1/models") {
            let sample = if model.is_empty() {
                "docker-model-runner".to_string()
            } else {
                model.to_string()
            };
            return Ok(sample);
        }
        last_error = "DMR /engines/v1/models is not ready".to_string();
        std::thread::sleep(Duration::from_secs(2));
    }
    Err(last_error)
}

fn request(addr: &str, raw: &str, timeout: Duration) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(addr).map_err(|err| format!("connect {addr}: {err}"))?;
    let _ = stream.set_write_timeout(Some(timeout));
    let _ = stream.set_read_timeout(Some(timeout));
    stream
        .write_all(raw.as_bytes())
        .map_err(|err| format!("write: {err}"))?;

    let mut buffer: Vec<u8> = Vec::new();
    let mut head_end: Option<usize> = None;
    let mut expected_total: Option<usize> = None;

    loop {
        let mut chunk = [0u8; 4096];
        let read = stream
            .read(&mut chunk)
            .map_err(|err| format!("read: {err}"))?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);

        if head_end.is_none() {
            if let Some(position) = find_bytes(&buffer, b"\r\n\r\n") {
                let end = position + 4;
                head_end = Some(end);
                let head = String::from_utf8_lossy(&buffer[..end]);
                expected_total = content_length(&head).map(|length| end + length);
            }
        }

        if let (Some(_end), Some(total)) = (head_end, expected_total) {
            if buffer.len() >= total {
                break;
            }
        }
    }

    let end = head_end.ok_or_else(|| {
        let sample = String::from_utf8_lossy(&buffer[..buffer.len().min(120)]).to_string();
        format!(
            "malformed http response from the LLM gateway ({} bytes: {sample:?}); is llama-server ready?",
            buffer.len()
        )
    })?;
    let head = String::from_utf8_lossy(&buffer[..end]).to_string();
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "missing http status".to_string())?;

    let mut body: Vec<u8> = buffer[end..].to_vec();
    if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        body = decode_chunked(&body)?;
    } else if let Some(total) = expected_total {
        let length = total.saturating_sub(end);
        if body.len() > length {
            body.truncate(length);
        }
    }
    Ok((status, String::from_utf8_lossy(&body).to_string()))
}

fn decode_chunked(mut body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = body
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| "chunked: missing size line".to_string())?;
        let size_line = String::from_utf8_lossy(&body[..line_end]);
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| format!("chunked: bad size '{size_text}'"))?;
        body = &body[line_end + 2..];
        if size == 0 {
            break;
        }
        if body.len() < size {
            return Err("chunked: truncated chunk".to_string());
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size..];
        if body.starts_with(b"\r\n") {
            body = &body[2..];
        }
    }
    Ok(out)
}

fn content_length(head: &str) -> Option<usize> {
    head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn unreachable_server_is_not_healthy() {
        assert!(!health("127.0.0.1:1"));
    }

    #[test]
    fn native_history_closes_unanswered_tool_calls() {
        let messages = vec![
            ChatMessage::new("user", "go"),
            ChatMessage::new(
                "assistant",
                r#"{"arguments":{"query":"x"},"reasoning_content":"think","tool":"tool.search"}"#,
            ),
            ChatMessage::new("tool", "result"),
            ChatMessage::new(
                "assistant",
                r#"{"tools":[{"tool":"skill","arguments":{"name":"x"}},{"tool":"app.list","arguments":{}}]}"#,
            ),
            ChatMessage::new("tool", "batch denied"),
            ChatMessage::new("assistant", "next"),
        ];
        let wire = native_request_messages_with_thinking(&messages, true);
        let assistants: Vec<&Value> = wire
            .iter()
            .filter(|message| message["role"] == "assistant" && message.get("tool_calls").is_some())
            .collect();
        assert_eq!(assistants.len(), 2);
        assert_eq!(assistants[0]["reasoning_content"], "think");
        assert_eq!(assistants[1]["reasoning_content"], "");
        let assistant = assistants[1];
        assert_eq!(assistant["tool_calls"].as_array().map(Vec::len), Some(2));
        let ids: Vec<&str> = assistants
            .iter()
            .flat_map(|assistant| assistant["tool_calls"].as_array().unwrap().iter())
            .map(|call| call["id"].as_str().unwrap())
            .collect();
        let tool_ids: Vec<&str> = wire
            .iter()
            .filter(|message| message["role"] == "tool")
            .filter_map(|message| message["tool_call_id"].as_str())
            .collect();
        assert_eq!(tool_ids, ids);
    }

    #[test]
    fn selftest_reports_connect_error() {
        let error = selftest("127.0.0.1:1", "test").unwrap_err();
        assert!(error.contains("connect"));
    }

    #[test]
    fn wait_ready_times_out_fast_for_dead_endpoint() {
        let error = wait_ready("127.0.0.1:1", "test", Duration::from_millis(300)).unwrap_err();
        assert!(!error.is_empty());
    }

    #[test]
    fn parses_content_length_without_waiting_for_eof() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            let body = r#"{"status":"ok"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nKeep-Alive: timeout=5\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
            // Keep the connection open: the client must stop at Content-Length.
            std::thread::sleep(Duration::from_secs(1));
        });

        let raw = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        let (status, body) = request(&addr, &raw, Duration::from_millis(800)).expect("response");
        assert_eq!(status, 200);
        assert_eq!(body, r#"{"status":"ok"}"#);

        server.join().expect("server thread");
    }

    #[test]
    fn decodes_chunked_chat_response() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let part1 = r#"{"choices":[{"message":{"role":"assistant","#;
            let part2 =
                r#""content":"Paris"}}],"usage":{"prompt_tokens":7,"completion_tokens":2}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                part1.len(),
                part1,
                part2.len(),
                part2
            );
            stream.write_all(response.as_bytes()).expect("write");
        });

        let reply = chat(
            &addr,
            "test",
            &[ChatMessage::new("user", "capital of France?")],
            8,
            0.0,
        )
        .expect("chat");
        assert_eq!(reply.content, "Paris");
        assert_eq!(reply.tokens_out, 2);
        server.join().expect("server thread");
    }

    #[test]
    fn chat_with_timeout_fails_fast_on_silent_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            // Never answer: the caller's timeout must fire.
            std::thread::sleep(Duration::from_millis(1500));
        });

        let started = Instant::now();
        let error = chat_with_timeout(
            &addr,
            "test",
            &[ChatMessage::new("user", "summarize")],
            16,
            0.0,
            Duration::from_millis(300),
        )
        .unwrap_err();
        assert!(!error.is_empty());
        assert!(
            started.elapsed() < Duration::from_millis(1400),
            "timeout not honored: {error}"
        );
        server.join().expect("server thread");
    }

    #[test]
    fn selftest_normalizes_sentence_period() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let body = r#"{"content":" Moscow.\n","stop":true}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });

        let sample = selftest(&addr, "test").expect("selftest");
        assert_eq!(sample, "Moscow");
        server.join().expect("server thread");
    }

    #[test]
    fn native_tools_request_pairs_history_and_normalizes_tool_calls() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 8192];
            let read = stream.read(&mut request).expect("read");
            let request = String::from_utf8_lossy(&request[..read]).to_string();
            assert!(request.contains("\"tools\""), "{request}");
            assert!(request.contains("web_search"), "{request}");
            assert!(request.contains("tool_call_id"), "{request}");
            assert!(!request.contains("\"grammar\""), "{request}");
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"","tool_calls":[{"id":"call_1","type":"function","function":{"name":"web_search","arguments":"{\"queries\":[\"rust\"],\"max_results\":5}"}}]}}],"usage":{"prompt_tokens":11,"completion_tokens":4}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });
        let tools = vec![ToolSchema {
            name: "web.search".to_string(),
            description: "Search the web.".to_string(),
            parameters: json!({"type": "object"}),
        }];
        let messages = vec![
            ChatMessage::new("user", "find rust"),
            ChatMessage::new(
                "assistant",
                r#"{"tool":"web.search","arguments":{"queries":["rust"],"max_results":5}}"#,
            ),
            ChatMessage::new("tool", "result"),
        ];
        let reply = chat_with_tools_context(&addr, "model", &messages, 128, 0.0, &tools, None)
            .expect("native chat");
        assert_eq!(reply.content, "");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].name, "web.search");
        assert_eq!(reply.tool_calls[0].id, "call_1");
        assert_eq!(reply.tokens_in, 11);
        assert_eq!(reply.tokens_out, 4);
        server.join().expect("server thread");
    }

    #[test]
    fn wire_names_disambiguate_dot_underscore_collisions() {
        let tools = vec![
            ToolSchema {
                name: "a.b".to_string(),
                description: "dot".to_string(),
                parameters: json!({"type": "object"}),
            },
            ToolSchema {
                name: "a_b".to_string(),
                description: "underscore".to_string(),
                parameters: json!({"type": "object"}),
            },
        ];
        let json = native_tool_json(&tools);
        let names: Vec<&str> = json
            .iter()
            .map(|entry| entry["function"]["name"].as_str().unwrap())
            .collect();
        assert_ne!(names[0], names[1], "{names:?}");
        assert_eq!(names[0], "a_b");
        assert_eq!(names[1], "a_b_2");
        assert_eq!(internal_tool_name("a_b", &tools), "a.b");
        assert_eq!(internal_tool_name("a_b_2", &tools), "a_b");
        assert_eq!(wire_name_for("a_b", &tools), "a_b_2");
    }

    #[test]
    fn native_streaming_tool_call_deltas_are_accumulated() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 8192];
            let read = stream.read(&mut request).expect("read");
            let request = String::from_utf8_lossy(&request[..read]).to_string();
            assert!(request.contains("\"tools\""), "{request}");
            let body = concat!(
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"web_search\",\"arguments\":\"{\\\"queries\\\":\"}}]}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\" [\\\"rust\\\"], \\\"max_results\\\":5}\"}}]}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });
        let tools = vec![ToolSchema {
            name: "web.search".to_string(),
            description: "Search the web.".to_string(),
            parameters: json!({"type": "object"}),
        }];
        let messages = vec![ChatMessage::new("user", "find rust")];
        let mut tokens = 0usize;
        let reply = chat_stream_tools_context(
            &addr,
            "model",
            &messages,
            128,
            0.0,
            &tools,
            &mut |_| tokens += 1,
            &mut |_| {},
            None,
        )
        .expect("streaming native chat");
        assert_eq!(reply.content, "");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].name, "web.search");
        assert_eq!(reply.tool_calls[0].arguments["queries"][0], "rust");
        assert_eq!(reply.tool_calls[0].arguments["max_results"], 5);
        assert_eq!(tokens, 0);
        server.join().expect("server thread");
    }

    #[test]
    fn dmr_readiness_probes_models_endpoint() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 4096];
            let read = stream.read(&mut request).expect("read");
            let request = String::from_utf8_lossy(&request[..read]).to_string();
            assert!(request.starts_with("GET /engines/v1/models "), "{request}");
            let body = r#"{"data":[{"id":"ai/smollm2"}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });
        let sample =
            wait_ready_dmr(&addr, "ai/smollm2", Duration::from_secs(2)).expect("dmr ready");
        assert_eq!(sample, "ai/smollm2");
        server.join().expect("server");
    }

    #[test]
    fn parses_chat_completion_with_usage() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"Paris"}}],"usage":{"prompt_tokens":7,"completion_tokens":2}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });

        let messages = vec![ChatMessage::new("user", "Capital of France?")];
        let reply = chat(&addr, "test", &messages, 8, 0.0).expect("chat");
        assert_eq!(reply.content, "Paris");
        assert_eq!(reply.tokens_in, 7);
        assert_eq!(reply.tokens_out, 2);

        server.join().expect("server thread");
    }

    #[test]
    fn content_length_is_case_insensitive() {
        assert_eq!(
            content_length("HTTP/1.1 200 OK\r\ncontent-length: 42\r\n"),
            Some(42)
        );
        assert_eq!(content_length("HTTP/1.1 200 OK\r\n"), None);
    }
    #[test]
    fn thinking_profile_passes_empty_reasoning_content_on_old_tool_turns() {
        let messages = vec![
            ChatMessage::new("system", "s"),
            ChatMessage::new("user", "u"),
            ChatMessage::new(
                "assistant",
                r#"{"tools":[{"tool":"tool.search","arguments":{"query":"x"}}]}"#,
            ),
            ChatMessage::new("tool", "{}"),
        ];
        let wire = native_request_messages_with_thinking(&messages, true);
        let assistant = wire
            .iter()
            .find(|message| message["role"] == "assistant")
            .expect("assistant");
        assert!(
            assistant.get("reasoning_content").is_some(),
            "thinking mode must include reasoning_content even if the old turn had none"
        );
        let wire = native_request_messages_with_thinking(&messages, false);
        let assistant = wire
            .iter()
            .find(|message| message["role"] == "assistant")
            .expect("assistant");
        assert!(assistant.get("reasoning_content").is_none());
    }

    #[test]
    fn profile_thinking_reads_per_profile_setting() {
        let path = std::env::temp_dir().join(format!(
            "harnessos-llm-profiles-{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(
            &path,
            r#"{"default":"deepseek","active_file":"/nonexistent-active","profiles":{
                "deepseek":{"thinking":"enabled"},"local":{"thinking":"disabled"}}}"#,
        )
        .unwrap();
        assert_eq!(
            profile_thinking_enabled_from(&path, Some("deepseek")),
            Some(true)
        );
        assert_eq!(
            profile_thinking_enabled_from(&path, Some("local")),
            Some(false)
        );
        assert_eq!(
            profile_thinking_enabled_from(&path, Some("missing")),
            Some(false)
        );
        assert_eq!(
            profile_thinking_enabled_from(
                Path::new("/nonexistent/profiles.json"),
                Some("deepseek")
            ),
            None
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn parses_provider_cache_usage_safely() {
        // OpenAI prompt_tokens_details.cached_tokens with total input.
        let (read, write, uncached) = super::parse_cache_usage(
            &json!({"prompt_tokens":100,"prompt_tokens_details":{"cached_tokens":40}}),
            100,
        );
        assert_eq!((read, write, uncached), (40, 0, 60));
        // DeepSeek prompt_cache_hit/miss.
        let (read, write, uncached) = super::parse_cache_usage(
            &json!({"prompt_tokens":90,"prompt_cache_hit_tokens":30,"prompt_cache_miss_tokens":60}),
            90,
        );
        assert_eq!((read, write, uncached), (30, 0, 60));
        // Anthropic cache read + creation tokens.
        let (read, write, uncached) = super::parse_cache_usage(
            &json!({"input_tokens":110,"cache_read_input_tokens":50,"cache_creation_input_tokens":20}),
            110,
        );
        assert_eq!((read, write, uncached), (50, 20, 40));
        // Unknown/absent usage stays zero and cache fields never exceed input.
        let (read, write, uncached) = super::parse_cache_usage(&json!({}), 0);
        assert_eq!((read, write, uncached), (0, 0, 0));
        let (read, write, uncached) = super::parse_cache_usage(
            &json!({"cache_read_input_tokens":500,"cache_creation_input_tokens":500}),
            10,
        );
        assert_eq!((read, write, uncached), (10, 0, 0));
    }
}
