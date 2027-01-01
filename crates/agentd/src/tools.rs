//! Client for `toold` (JSON-RPC 2.0 over a unix socket).
//!
//! Stage 3 keeps the tool layer behind this module: the agent only needs
//! `tools/call`, and a missing `toold` becomes a tool error observation instead
//! of a crash. The real sandbox lands in stage 4.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

const TOOL_TIMEOUT: Duration = Duration::from_secs(120);

/// Toolhub owns the per-tool budget; unknown/external names keep the legacy
/// 120-second default.
fn timeout_for_tool(name: &str) -> Duration {
    harnessos_toolhub::definition(name)
        .map(|definition| Duration::from_millis(definition.timeout_ms.max(1_000)))
        .unwrap_or(TOOL_TIMEOUT)
}

pub fn call_tool(
    socket: &Path,
    session: &str,
    name: &str,
    arguments: &Value,
    agent_token: Option<&str>,
    call_id: Option<&str>,
) -> Result<String, String> {
    call_tool_max(
        socket,
        session,
        name,
        arguments,
        agent_token,
        call_id,
        timeout_for_tool(name),
    )
}

/// Same as [`call_tool`] but keeps the full tool output (used by declarative
/// `ui.sources`, which maps a bounded HTTP response into the UI data model).
pub fn call_tool_raw(
    socket: &Path,
    session: &str,
    name: &str,
    arguments: &Value,
    agent_token: Option<&str>,
    call_id: Option<&str>,
) -> Result<String, String> {
    call_tool_max(
        socket,
        session,
        name,
        arguments,
        agent_token,
        call_id,
        timeout_for_tool(name),
    )
}

fn call_tool_max(
    socket: &Path,
    session: &str,
    name: &str,
    arguments: &Value,
    agent_token: Option<&str>,
    call_id: Option<&str>,
    timeout: Duration,
) -> Result<String, String> {
    let stream = UnixStream::connect(socket)
        .map_err(|err| format!("toold unavailable at {}: {err}", socket.display()))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let mut params = json!({ "name": name, "arguments": arguments, "session": session });
    if let Some(call_id) = call_id {
        params["call_id"] = Value::String(call_id.to_string());
    }
    if let Some(token) = agent_token {
        params["agent_token"] = Value::String(token.to_string());
    }
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": params,
    });
    let mut writer = stream
        .try_clone()
        .map_err(|err| format!("socket clone failed: {err}"))?;
    writer
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| format!("write to toold failed: {err}"))?;
    writer.flush().ok();

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("read from toold failed: {err}"))?;
    if line.trim().is_empty() {
        return Err("empty response from toold".to_string());
    }
    let response: Value =
        serde_json::from_str(line.trim()).map_err(|err| format!("invalid toold json: {err}"))?;
    if let Some(error) = response.get("error") {
        return Err(format!("tool error: {error}"));
    }
    // Keep the complete observation. `toold` already spills oversized output
    // to /work/.harness/spill and appends a locator; agentd must not silently
    // cut what the model and UI see.
    let result = &response["result"];
    let text = extract_text(result);
    // GenAI semconv [M] rule: a structured tool result that signals an error
    // (MCP `isError`, Anthropic `is_error`) is an error outcome, not `Ok`.
    if result.get("isError").and_then(Value::as_bool) == Some(true)
        || result.get("is_error").and_then(Value::as_bool) == Some(true)
    {
        return Err(format!("tool error [is_error]: {text}"));
    }
    Ok(text)
}

/// Discover MCP tools exposed by `toold`. MCP servers are started lazily by
/// `tools/list`; a failure simply yields no external tools for this step.
pub fn mcp_descriptors(socket: &Path) -> Vec<Value> {
    mcp_descriptors_for(socket, None)
}

/// Discover MCP tools for the requested servers only. `None` asks for every
/// installed MCP server; `Some(empty)` asks for none and starts no server.
pub fn mcp_descriptors_for(socket: &Path, servers: Option<&[String]>) -> Vec<Value> {
    let Ok(stream) = UnixStream::connect(socket) else {
        return Vec::new();
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(mut writer) = stream.try_clone() else {
        return Vec::new();
    };
    let params = match servers {
        Some(servers) => json!({ "mcp_servers": servers }),
        None => json!({}),
    };
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":params});
    if writer.write_all(format!("{request}\n").as_bytes()).is_err() {
        return Vec::new();
    }
    let _ = writer.flush();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return Vec::new();
    }
    let Ok(response) = serde_json::from_str::<Value>(line.trim()) else {
        return Vec::new();
    };
    response
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .filter(|tool| {
                    tool.get("name")
                        .and_then(Value::as_str)
                        .map(|name| name.starts_with("mcp."))
                        .unwrap_or(false)
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn extract_text(result: &Value) -> String {
    if let Some(items) = result.get("content").and_then(Value::as_array) {
        let parts: Vec<String> = items
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .collect();
        if !parts.is_empty() {
            return parts.join("\n");
        }
    }
    if let Some(text) = result.get("text").and_then(Value::as_str) {
        return text.to_string();
    }
    result.to_string()
}

/// Human-readable tool list for the system prompt.
///
/// Built-in definitions come from `harnessos-toolhub`, so the model sees the
/// same JSON Schema that the pre-execution validator enforces. `time` and
/// external `.tool`/MCP names keep a small fallback until their own contract
/// lands.
pub fn describe_tools(enabled: &[String]) -> String {
    let mut lines = Vec::new();
    for name in enabled {
        if let Some(description) = harnessos_toolhub::describe(name) {
            lines.push(format!("- {description}"));
            continue;
        }
        let description = match name.as_str() {
            "time" => "return the current time (no arguments)",
            _ => "tool registered by the system",
        };
        lines.push(format!("- {name}: {description}"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixListener;

    fn temp_socket() -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("harnessos-toold-{nanos}.sock"))
    }

    #[test]
    fn calls_tool_and_extracts_text() {
        let socket = temp_socket();
        let listener = UnixListener::bind(&socket).expect("bind");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response =
                r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"4"}]}}"#;
            stream.write_all(response.as_bytes()).expect("write");
            stream.write_all(b"\n").expect("newline");
        });

        let result = call_tool(
            &socket,
            "s-test",
            "calc",
            &json!({"expression":"2+2"}),
            None,
            None,
        )
        .expect("tool call");
        assert_eq!(result, "4");
        server.join().expect("server thread");
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn structured_result_is_error_becomes_tool_error() {
        let socket = temp_socket();
        let listener = UnixListener::bind(&socket).expect("bind");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"boom"}],"isError":true}}"#;
            stream.write_all(response.as_bytes()).expect("write");
            stream.write_all(b"\n").expect("newline");
        });
        let error = call_tool(&socket, "s-test", "mcp.srv.tool", &json!({}), None, None)
            .expect_err("isError result must be an error");
        assert!(error.contains("[is_error]"));
        server.join().expect("server thread");
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn keeps_large_tool_output_without_truncation() {
        let socket = temp_socket();
        let listener = UnixListener::bind(&socket).expect("bind");
        let big = "x".repeat(6000);
        let payload = big.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"content": [{"type": "text", "text": payload}]}
            });
            stream
                .write_all(response.to_string().as_bytes())
                .expect("write");
            stream.write_all(b"\n").expect("newline");
        });
        let result = call_tool(
            &socket,
            "s-test",
            "bash",
            &json!({"command":"cat big"}),
            None,
            None,
        )
        .expect("tool call");
        assert_eq!(result.len(), 6000);
        assert!(!result.contains("truncated"));
        server.join().expect("server thread");
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn missing_toold_is_a_tool_error() {
        let socket = temp_socket();
        let error = call_tool(&socket, "s-test", "calc", &json!({}), None, None).unwrap_err();
        assert!(error.contains("toold unavailable"));
    }

    #[test]
    fn describes_only_enabled_tools() {
        let description = describe_tools(&["calc".to_string(), "fs.read".to_string()]);
        assert!(description.contains("calc"));
        assert!(description.contains("fs.read"));
        assert!(!description.contains("fs.write"));
    }
}
