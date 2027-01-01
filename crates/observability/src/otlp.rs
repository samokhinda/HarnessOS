//! Optional OTLP/HTTP JSON exporter for local collectors.
//!
//! The canonical transport remains the local JSONL writer. This exporter is
//! opt-in (`HARNESS_OTEL_OTLP_ENDPOINT`) and deliberately accepts only
//! loopback HTTP endpoints: the OS does not ship a TLS stack for telemetry.

use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Loopback-only HTTP transport shared by the traces/metrics/logs exporters.
#[derive(Debug, Clone)]
pub struct OtlpHttp {
    host: String,
    port: u16,
    path: String,
    endpoint: String,
}

impl OtlpHttp {
    /// Parse `http://127.0.0.1:4318/...` (or localhost/::1).
    /// HTTPS is intentionally rejected until TLS is available.
    pub fn new(endpoint: &str) -> Result<Self, String> {
        let endpoint = endpoint.trim();
        let Some(rest) = endpoint.strip_prefix("http://") else {
            return Err("OTLP endpoint must use http:// (loopback only)".to_string());
        };
        let (authority, path) = match rest.split_once('/') {
            Some((authority, path)) => (authority, format!("/{path}")),
            None => (rest, "/v1/traces".to_string()),
        };
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (
                host,
                port.parse::<u16>()
                    .map_err(|_| "invalid OTLP port".to_string())?,
            ),
            None => (authority, 4318),
        };
        let host = host.trim_matches(['[', ']']).to_string();
        if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
            return Err("OTLP endpoint must be loopback".to_string());
        }
        Ok(Self {
            host,
            port,
            path,
            endpoint: endpoint.to_string(),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// POST a JSON payload. When `path` is empty the parsed endpoint path is
    /// used; otherwise `path` overrides it (e.g. `/v1/metrics`, `/v1/logs`).
    pub fn post(&self, path: &str, body: &Value) -> Result<(), String> {
        let body = serde_json::to_string(body).map_err(|err| err.to_string())?;
        let request_path = if path.is_empty() {
            self.path.clone()
        } else {
            path.to_string()
        };
        let address = format!("{}:{}", self.host, self.port);
        let mut stream = TcpStream::connect_timeout(
            &address
                .to_socket_addrs()
                .map_err(|err| err.to_string())?
                .next()
                .ok_or_else(|| "OTLP address did not resolve".to_string())?,
            Duration::from_secs(2),
        )
        .map_err(|err| format!("OTLP connect: {err}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
        let request = format!(
            "POST {request_path} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.host, self.port, body.len(), body
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|err| format!("OTLP write: {err}"))?;
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .map_err(|err| format!("OTLP read: {err}"))?;
        let status = response
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(format!("OTLP collector returned HTTP {status}"))
        }
    }
}

/// Bounded background OTLP poster. Producers drop payloads when the queue is
/// full instead of blocking the agent loop on a network round-trip.
pub struct OtlpHttpSender {
    tx: std::sync::mpsc::SyncSender<(String, String)>,
}

impl OtlpHttpSender {
    pub fn spawn(http: OtlpHttp) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel::<(String, String)>(256);
        std::thread::spawn(move || {
            for (path, body) in rx {
                let Ok(value) = serde_json::from_str::<Value>(&body) else {
                    continue;
                };
                let _ = http.post(&path, &value);
            }
        });
        Self { tx }
    }

    pub fn send(&self, path: &str, body: &Value) {
        if let Ok(body) = serde_json::to_string(body) {
            let _ = self.tx.try_send((path.to_string(), body));
        }
    }
}

#[derive(Debug, Clone)]
pub struct OtlpExporter {
    http: OtlpHttp,
}

impl OtlpExporter {
    pub fn new(endpoint: &str) -> Result<Self, String> {
        Ok(Self {
            http: OtlpHttp::new(endpoint)?,
        })
    }

    pub fn endpoint(&self) -> &str {
        self.http.endpoint()
    }

    /// POST one resource/scope/spans payload. Errors are returned to the
    /// caller; `SpanWriter` treats export as best-effort.
    pub fn export(&self, spans: &[Value]) -> Result<(), String> {
        if spans.is_empty() {
            return Ok(());
        }
        self.http.post("", &traces_payload(spans))
    }

    pub fn into_http(self) -> OtlpHttp {
        self.http
    }
}

pub fn traces_payload(spans: &[Value]) -> Value {
    let first = spans.first();
    let resource = first
        .and_then(|span| span.get("resource"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let scope = first
        .and_then(|span| span.get("instrumentation_scope"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let schema_url = first
        .and_then(|span| span.get("schema_url"))
        .and_then(Value::as_str)
        .unwrap_or("https://opentelemetry.io/schemas/1.45.0");
    let mut scope_value = Map::new();
    scope_value.insert(
        "name".to_string(),
        scope
            .get("name")
            .cloned()
            .unwrap_or_else(|| json!("harnessos.observability")),
    );
    scope_value.insert(
        "version".to_string(),
        scope
            .get("version")
            .cloned()
            .unwrap_or_else(|| json!(env!("CARGO_PKG_VERSION"))),
    );
    // `schemaUrl` belongs to `resourceSpans`/`scopeSpans`, not to
    // `InstrumentationScope` in the OTLP JSON model.
    json!({
        "resourceSpans": [{
            "resource": { "attributes": attributes(&resource) },
            "schemaUrl": schema_url,
            "scopeSpans": [{
                "scope": scope_value,
                "schemaUrl": schema_url,
                "spans": spans.iter().map(otlp_span).collect::<Vec<_>>(),
            }]
        }]
    })
}

fn otlp_span(span: &Value) -> Value {
    let mut value = Map::new();
    value.insert(
        "traceId".to_string(),
        span.get("trace_id").cloned().unwrap_or(Value::Null),
    );
    value.insert(
        "spanId".to_string(),
        span.get("span_id").cloned().unwrap_or(Value::Null),
    );
    if let Some(parent) = span.get("parent_span_id").and_then(Value::as_str) {
        value.insert("parentSpanId".to_string(), json!(parent));
    }
    value.insert(
        "name".to_string(),
        span.get("name").cloned().unwrap_or(Value::Null),
    );
    value.insert("kind".to_string(), json!(span_kind(span)));
    value.insert(
        "startTimeUnixNano".to_string(),
        json!(span
            .get("start_unix_nano")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .to_string()),
    );
    value.insert(
        "endTimeUnixNano".to_string(),
        json!(span
            .get("end_unix_nano")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .to_string()),
    );
    value.insert(
        "attributes".to_string(),
        json!(attributes(
            &span
                .get("attributes")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        )),
    );
    let mut status = json!({ "code": status_code(span) });
    if let Some(message) = span
        .get("status")
        .and_then(|status| status.get("message"))
        .and_then(Value::as_str)
    {
        status["message"] = json!(message);
    }
    value.insert("status".to_string(), status);
    value.insert(
        "events".to_string(),
        json!(span
            .get("events")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|event| json!({
                "name": event.get("name").cloned().unwrap_or(Value::Null),
                "timeUnixNano": event.get("time_unix_nano").and_then(Value::as_u64).unwrap_or(0).to_string(),
                "attributes": attributes(&event.get("attributes").and_then(Value::as_object).cloned().unwrap_or_default()),
            }))
            .collect::<Vec<_>>()),
    );
    value.insert(
        "links".to_string(),
        json!(span
            .get("links")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|link| json!({
                "traceId": link.get("trace_id").cloned().unwrap_or(Value::Null),
                "spanId": link.get("span_id").cloned().unwrap_or(Value::Null),
                "attributes": attributes(&link.get("attributes").and_then(Value::as_object).cloned().unwrap_or_default()),
            }))
            .collect::<Vec<_>>()),
    );
    Value::Object(value)
}

fn attributes(map: &Map<String, Value>) -> Vec<Value> {
    map.iter()
        .map(|(key, value)| json!({"key": key, "value": otlp_value(value)}))
        .collect()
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

fn span_kind(span: &Value) -> String {
    match span
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("INTERNAL")
    {
        "CLIENT" => "SPAN_KIND_CLIENT",
        "SERVER" => "SPAN_KIND_SERVER",
        "PRODUCER" => "SPAN_KIND_PRODUCER",
        "CONSUMER" => "SPAN_KIND_CONSUMER",
        _ => "SPAN_KIND_INTERNAL",
    }
    .to_string()
}

fn status_code(span: &Value) -> &'static str {
    match span
        .get("status")
        .and_then(|status| status.get("code"))
        .and_then(Value::as_str)
        .unwrap_or("UNSET")
    {
        "OK" => "STATUS_CODE_OK",
        "ERROR" => "STATUS_CODE_ERROR",
        _ => "STATUS_CODE_UNSET",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SpanKind, SpanWriter, StatusCode};
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::mpsc;

    #[test]
    fn rejects_non_loopback_endpoint() {
        assert!(OtlpExporter::new("http://example.com:4318/v1/traces").is_err());
        assert!(OtlpExporter::new("https://127.0.0.1:4318/v1/traces").is_err());
        assert!(OtlpExporter::new("http://127.0.0.1:4318/v1/traces").is_ok());
    }

    #[test]
    fn exports_otlp_json_to_mock_collector() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("addr");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = String::new();
            stream.read_to_string(&mut request).expect("read");
            let body = request.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            let _ = tx.send(body);
        });
        let dir = std::env::temp_dir().join(format!(
            "harness-otlp-{}-{}.jsonl",
            std::process::id(),
            crate::now_unix_nano()
        ));
        let exporter = OtlpExporter::new(&format!("http://127.0.0.1:{}/v1/traces", address.port()))
            .expect("exporter");
        let writer = SpanWriter::open_with_otlp(&dir, exporter).expect("writer");
        let mut span = writer.start(
            &crate::trace_id_for_session("s-otlp"),
            None,
            "execute_tool calc",
            Map::new(),
        );
        span.set_kind(SpanKind::Internal);
        span.set_status(StatusCode::Ok);
        span.end();
        let body = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("body");
        let value: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(
            value["resourceSpans"][0]["scopeSpans"][0]["spans"][0]["name"],
            "execute_tool calc"
        );
        assert_eq!(
            value["resourceSpans"][0]["scopeSpans"][0]["spans"][0]["kind"],
            "SPAN_KIND_INTERNAL"
        );
        let _ = std::fs::remove_file(dir);
    }
}
