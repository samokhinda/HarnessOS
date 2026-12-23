//! Preinstalled demo MCP server: Content-Length framed JSON-RPC over stdio.
//! Tools: `echo` and a deterministic offline `weather` lookup by city.

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn weather_for(city: &str) -> String {
    let city = city.trim();
    let lower = city.to_lowercase();
    let known = match lower.as_str() {
        "москва" | "moscow" => Some((12, "cloudy")),
        "санкт-петербург" | "saint petersburg" | "st petersburg" => {
            Some((9, "light rain"))
        }
        "сочи" | "sochi" => Some((21, "clear")),
        "лондон" | "london" => Some((11, "rain")),
        "нью-йорк" | "new york" => Some((14, "partly cloudy")),
        "токио" | "tokyo" => Some((16, "clear")),
        _ => None,
    };
    let (temperature, condition) = match known {
        Some(value) => value,
        None => {
            // Deterministic pseudo-weather for any other city (no network).
            let seed: u32 = city.bytes().fold(0u32, |acc, byte| {
                acc.wrapping_mul(31).wrapping_add(u32::from(byte))
            });
            let temperature = (seed % 36) as i32 - 5;
            let conditions = ["clear", "cloudy", "light rain", "windy", "fog"];
            (
                temperature,
                conditions[(seed as usize / 7) % conditions.len()],
            )
        }
    };
    format!("Weather in {city}: {temperature}°C, {condition} (demo data)")
}

fn handle(request: &Value) -> Result<Value, String> {
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "mcp-demo", "version": "0.1.0"}
        })),
        "tools/list" => Ok(json!({
            "tools": [
                {
                    "name": "echo",
                    "description": "Echo text back",
                    "inputSchema": {
                        "type": "object",
                        "properties": {"text": {"type": "string"}},
                        "required": ["text"],
                        "additionalProperties": false
                    }
                },
                {
                    "name": "weather",
                    "description": "Return simple deterministic demo weather for the given city (offline)",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "city": {"type": "string", "minLength": 1, "description": "City name, for example Moscow"}
                        },
                        "required": ["city"],
                        "additionalProperties": false
                    }
                }
            ]
        })),
        "tools/call" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let text = match name {
                "echo" => {
                    let text = arguments.get("text").and_then(Value::as_str).unwrap_or("");
                    format!("echo: {text}")
                }
                "weather" => {
                    let city = arguments
                        .get("city")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if city.is_empty() {
                        return Ok(json!({
                            "content": [{"type": "text", "text": "weather requires a non-empty city"}],
                            "isError": true
                        }));
                    }
                    weather_for(city)
                }
                other => return Err(format!("unknown tool: {other}")),
            };
            Ok(json!({
                "content": [{"type": "text", "text": text}],
                "isError": false
            }))
        }
        other => Err(format!("method not found: {other}")),
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    loop {
        let request = match read_frame(&mut reader) {
            Ok(value) => value,
            Err(_) => break,
        };
        let id = request.get("id").cloned();
        if id.is_none() {
            continue;
        }
        let response = match handle(&request) {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(message) => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":message}})
            }
        };
        if write_frame(&mut writer, &response).is_err() {
            break;
        }
    }
}

fn read_frame(reader: &mut impl BufRead) -> Result<Value, String> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|err| err.to_string())? == 0 {
            return Err("eof".to_string());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length.ok_or_else(|| "missing Content-Length".to_string())?;
    let mut body = vec![0u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|err| err.to_string())?;
    serde_json::from_slice(&body).map_err(|err| err.to_string())
}

fn write_frame(writer: &mut impl Write, value: &Value) -> Result<(), String> {
    let body = serde_json::to_vec(value).map_err(|err| err.to_string())?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len()).map_err(|err| err.to_string())?;
    writer.write_all(&body).map_err(|err| err.to_string())?;
    writer.flush().map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_is_deterministic_and_names_the_city() {
        let moscow = weather_for("Moscow");
        assert!(moscow.contains("Moscow"), "{moscow}");
        assert!(moscow.contains("12°C"), "{moscow}");
        assert_eq!(weather_for("Atlantis"), weather_for("Atlantis"));
        assert!(weather_for("Atlantis").contains("Atlantis"));
    }

    #[test]
    fn echo_and_weather_tools_are_listed_and_callable() {
        let listed = handle(&json!({"method":"tools/list"})).unwrap();
        let names: Vec<&str> = listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(names, vec!["echo", "weather"]);
        let echo = handle(&json!({
            "method":"tools/call",
            "params":{"name":"echo","arguments":{"text":"hi"}}
        }))
        .unwrap();
        assert_eq!(echo["content"][0]["text"], "echo: hi");
        let weather = handle(&json!({
            "method":"tools/call",
            "params":{"name":"weather","arguments":{"city":"Moscow"}}
        }))
        .unwrap();
        assert!(weather["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("12°C"));
    }
}
