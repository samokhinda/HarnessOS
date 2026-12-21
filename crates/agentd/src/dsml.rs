//! Parser for DeepSeek-style native tool-call markup (DSML).
//!
//! HarnessOS uses a strict JSON ReAct protocol. Local llama.cpp models are
//! constrained with GBNF, but cloud providers do not accept the grammar field
//! (llmgw strips it), so a cloud DeepSeek model may emit its native DSML tool
//! markup instead of the requested JSON object. This module recovers those
//! calls without ever treating the markup itself as an assistant answer.

use serde_json::{Map, Value};

/// One normalized DSML tool call.
#[derive(Debug, Clone, PartialEq)]
pub struct DsmlCall {
    pub name: String,
    pub arguments: Value,
}

struct Param {
    name: String,
    string: bool,
    content_start: usize,
}

struct Invoke {
    name: String,
    params: Map<String, Value>,
}

/// Parse all DSML invokes in a model reply. Returns an empty vector when the
/// text contains no recognizable DSML call.
pub fn parse_calls(content: &str) -> Vec<DsmlCall> {
    let mut calls = Vec::new();
    let mut cursor = 0usize;
    let mut invoke: Option<Invoke> = None;
    let mut parameter: Option<Param> = None;

    while let Some((start, end, inner)) = next_dsml_tag(content, cursor) {
        let Some((closing, name)) = tag_name(inner) else {
            cursor = end + 1;
            continue;
        };
        match (closing, name.as_str()) {
            (false, "invoke") | (false, "call") | (false, "tool_call") => {
                invoke = Some(Invoke {
                    name: attr(inner, "name").unwrap_or_default().trim().to_string(),
                    params: Map::new(),
                });
            }
            (true, "invoke") | (true, "call") | (true, "tool_call") => {
                if let Some(value) = invoke.take() {
                    push_call(&mut calls, value);
                }
            }
            (false, "parameter") | (false, "param") => {
                let name = attr(inner, "name").unwrap_or_default().trim().to_string();
                let string = attr(inner, "string")
                    .map(|value| value.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                parameter = Some(Param {
                    name,
                    string,
                    content_start: end + 1,
                });
            }
            (true, "parameter") | (true, "param") => {
                if let Some(param) = parameter.take() {
                    if let Some(invoke) = invoke.as_mut() {
                        let text = content.get(param.content_start..start).unwrap_or("");
                        invoke
                            .params
                            .insert(param.name, parse_param(text, param.string));
                    }
                }
            }
            _ => {}
        }
        cursor = end + 1;
    }
    if let Some(value) = invoke.take() {
        push_call(&mut calls, value);
    }
    calls
}

fn push_call(calls: &mut Vec<DsmlCall>, mut invoke: Invoke) {
    let mut arguments = Value::Object(Map::new());
    if let Some(value) = invoke.params.remove("arguments") {
        match value {
            Value::Object(map) => arguments = Value::Object(map),
            Value::String(text) => {
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text.trim()) {
                    arguments = Value::Object(map);
                }
            }
            _ => {}
        }
    }
    // Some cloud models mirror our JSON envelope and put the tool name into a
    // second `tool` parameter as well. Use it only as a fallback name and do
    // not leak it into the tool's arguments.
    if let Some(Value::String(name)) = invoke.params.remove("tool") {
        if invoke.name.is_empty() || name == invoke.name {
            invoke.name = name;
        }
    }
    if let Value::Object(map) = &mut arguments {
        for (key, value) in invoke.params {
            map.entry(key).or_insert(value);
        }
    }
    let name = invoke.name.trim();
    if name.is_empty() {
        return;
    }
    calls.push(DsmlCall {
        name: name.to_string(),
        arguments,
    });
}

fn parse_param(text: &str, is_string: bool) -> Value {
    let trimmed = text.trim();
    if is_string {
        return Value::String(trimmed.to_string());
    }
    serde_json::from_str::<Value>(trimmed).unwrap_or_else(|_| Value::String(trimmed.to_string()))
}

/// Find the next `<...>` tag containing `DSML`, returning its byte span and
/// inner text. Other `<`/`>` characters (for example shell operators or JSON
/// strings) are skipped.
fn next_dsml_tag(content: &str, from: usize) -> Option<(usize, usize, &str)> {
    let mut cursor = from;
    while let Some(relative) = content.get(cursor..)?.find('<') {
        let start = cursor + relative;
        let end_relative = content.get(start..)?.find('>')?;
        let end = start + end_relative;
        let inner = content.get(start + 1..end)?;
        if inner.contains("DSML") {
            return Some((start, end, inner));
        }
        cursor = end + 1;
    }
    None
}

/// Extract whether the tag is closing and its local name. The observed DSML
/// dialect wraps tags as `<｜｜DSML｜｜ calls>` / `</｜｜DSML｜｜ invoke>`, while
/// other DeepSeek templates use `<｜DSML｜...>`; both are accepted.
fn tag_name(inner: &str) -> Option<(bool, String)> {
    let closing = inner.trim_start().starts_with('/');
    let after_dsml = inner.split_once("DSML")?.1;
    let cleaned = after_dsml.trim_start_matches(|character: char| {
        character == '/' || character == '｜' || character == '|' || character.is_whitespace()
    });
    let name: String = cleaned
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
        .collect();
    if name.is_empty() {
        None
    } else {
        Some((closing, name))
    }
}

/// Read a quoted XML-like attribute such as `name="bash"`.
fn attr(inner: &str, key: &str) -> Option<String> {
    let mut search = 0usize;
    while let Some(relative) = inner.get(search..)?.find(key) {
        let start = search + relative;
        let before_ok = start == 0
            || inner[..start]
                .chars()
                .next_back()
                .is_some_and(|character| !character.is_ascii_alphanumeric() && character != '_');
        let after = inner.get(start + key.len()..)?.trim_start();
        if before_ok {
            if let Some(rest) = after.strip_prefix('=') {
                let rest = rest.trim_start();
                for quote in ['"', '\''] {
                    if let Some(rest) = rest.strip_prefix(quote) {
                        if let Some(end) = rest.find(quote) {
                            return Some(rest[..end].to_string());
                        }
                    }
                }
            }
        }
        search = start + key.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_observed_deepseek_dsml() {
        let text = r#"ответ:

<｜｜DSML｜｜ calls>
<｜｜DSML｜｜ invoke name="bash">
<｜｜DSML｜｜ parameter name="arguments" string="false">{"command": "cd /work/downloads && find . -type f | sort && echo --- && wc -l src/*.ts"}</｜｜DSML｜｜ parameter>
<｜｜DSML｜｜ parameter name="tool" string="true">bash</｜｜DSML｜｜ parameter>
</｜｜DSML｜｜ invoke>
</｜｜DSML｜｜ calls>"#;
        let calls = parse_calls(text);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "bash");
        assert_eq!(
            calls[0].arguments,
            json!({"command": "cd /work/downloads && find . -type f | sort && echo --- && wc -l src/*.ts"})
        );
    }

    #[test]
    fn parses_standard_dsml_parameters() {
        let text = r#"<｜DSML｜function_calls>
<｜DSML｜invoke name="fs.read">
<｜DSML｜parameter name="path" string="true">/work/ok.txt</｜DSML｜parameter>
</｜DSML｜invoke>
</｜DSML｜function_calls>"#;
        let calls = parse_calls(text);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "fs.read");
        assert_eq!(calls[0].arguments, json!({"path": "/work/ok.txt"}));
    }

    #[test]
    fn parses_multiple_invokes() {
        let text = r#"<｜DSML｜invoke name="calc">
<｜DSML｜parameter name="expression" string="true">2+2</｜DSML｜parameter>
</｜DSML｜invoke>
<｜DSML｜invoke name="fs.list">
<｜DSML｜parameter name="path" string="true">/work</｜DSML｜parameter>
</｜DSML｜invoke>"#;
        let calls = parse_calls(text);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "calc");
        assert_eq!(calls[1].name, "fs.list");
    }

    #[test]
    fn plain_prose_has_no_calls() {
        assert!(parse_calls("just prose with < and >").is_empty());
    }
}
