//! Minimal OTel log/event recorder with optional OTLP/HTTP JSON export.
//!
//! GenAI exception events are recorded here as OTel log records with WARN
//! severity and trace/span correlation. Content is not captured by default.

use crate::otlp::{OtlpHttp, OtlpHttpSender};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::sync::{Arc, Mutex};

pub const SEVERITY_WARN: i32 = 13;
pub const SEVERITY_DEBUG: i32 = 5;

#[derive(Debug, Clone)]
pub struct LogRecord {
    pub time_unix_nano: u128,
    pub severity_number: i32,
    pub severity_text: String,
    pub name: String,
    pub body: Value,
    pub attributes: Map<String, Value>,
    pub trace_id: Option<String>,
    pub span_id: Option<String>,
}

#[derive(Clone)]
pub struct LogWriter {
    file: Option<Arc<Mutex<std::fs::File>>>,
    exporter: Option<Arc<OtlpHttpSender>>,
    resource: Value,
    scope: Value,
    schema_url: String,
}

impl LogWriter {
    pub fn open(path: Option<&std::path::Path>) -> Result<Self, String> {
        let file = match path {
            Some(path) => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|err| format!("create {}: {err}", parent.display()))?;
                }
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .map_err(|err| format!("open {}: {err}", path.display()))?;
                Some(Arc::new(Mutex::new(file)))
            }
            None => None,
        };
        Ok(Self {
            file,
            exporter: None,
            resource: Value::Object(crate::Resource::default().attributes),
            scope: json!({
                "name": "harnessos.observability",
                "version": env!("CARGO_PKG_VERSION"),
            }),
            schema_url: crate::semconv::SCHEMA_URL.to_string(),
        })
    }

    pub fn with_otlp(mut self, exporter: OtlpHttp) -> Self {
        self.exporter = Some(Arc::new(OtlpHttpSender::spawn(exporter)));
        self
    }

    pub fn emit(&self, record: LogRecord) {
        if let Some(file) = &self.file {
            if let Ok(mut file) = file.lock() {
                let _ = writeln!(file, "{}", record_json(&record));
            }
        }
        if let Some(exporter) = &self.exporter {
            let payload = self.payload(&[record]);
            exporter.send("/v1/logs", &payload);
        }
    }

    fn payload(&self, records: &[LogRecord]) -> Value {
        let schema_url = self.schema_url.clone();
        json!({
            "resourceLogs": [{
                "resource": { "attributes": otlp_attributes(&self.resource) },
                "schemaUrl": schema_url,
                "scopeLogs": [{
                    "scope": self.scope,
                    "schemaUrl": schema_url,
                    "logRecords": records.iter().map(otlp_log).collect::<Vec<_>>(),
                }]
            }]
        })
    }
}

fn record_json(record: &LogRecord) -> Value {
    json!({
        "time_unix_nano": record.time_unix_nano,
        "severity_number": record.severity_number,
        "severity_text": record.severity_text,
        "name": record.name,
        "body": record.body,
        "attributes": record.attributes,
        "trace_id": record.trace_id,
        "span_id": record.span_id,
    })
}

fn otlp_log(record: &LogRecord) -> Value {
    let mut attributes = record.attributes.clone();
    attributes.insert("event.name".to_string(), json!(record.name));
    let mut value = json!({
        "timeUnixNano": record.time_unix_nano.to_string(),
        "severityNumber": record.severity_number,
        "severityText": record.severity_text,
        "body": body_value(&record.body),
        "attributes": otlp_attributes(&Value::Object(attributes)),
    });
    if let Some(trace_id) = &record.trace_id {
        value["traceId"] = json!(trace_id);
    }
    if let Some(span_id) = &record.span_id {
        value["spanId"] = json!(span_id);
    }
    value
}

fn body_value(body: &Value) -> Value {
    match body {
        Value::String(text) => json!({ "stringValue": text }),
        other => json!({ "stringValue": serde_json::to_string(other).unwrap_or_default() }),
    }
}

fn otlp_attributes(value: &Value) -> Vec<Value> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(key, value)| json!({"key": key, "value": otlp_value(value)}))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

fn otlp_value(value: &Value) -> Value {
    match value {
        Value::String(text) => json!({"stringValue": text}),
        Value::Bool(flag) => json!({"boolValue": flag}),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                json!({"intValue": integer.to_string()})
            } else {
                json!({"doubleValue": number.as_f64().unwrap_or(0.0)})
            }
        }
        Value::Null => json!({"stringValue": ""}),
        other => json!({"stringValue": serde_json::to_string(other).unwrap_or_default()}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_otlp_logs_shape() {
        let writer = LogWriter::open(None).unwrap();
        let record = LogRecord {
            time_unix_nano: crate::now_unix_nano(),
            severity_number: SEVERITY_WARN,
            severity_text: "WARN".to_string(),
            name: "gen_ai.client.inference.exception".to_string(),
            body: json!("model error"),
            attributes: Map::new(),
            trace_id: Some("a".repeat(32)),
            span_id: Some("b".repeat(16)),
        };
        let payload = writer.payload(&[record]);
        assert!(payload["resourceLogs"][0]["scopeLogs"][0]["logRecords"].is_array());
        assert_eq!(
            payload["resourceLogs"][0]["scopeLogs"][0]["logRecords"][0]["traceId"],
            "a".repeat(32)
        );
    }
}
