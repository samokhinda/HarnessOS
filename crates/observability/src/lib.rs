//! Minimal local span recorder.
//!
//! This is the first OTel GenAI layer: JSONL spans with W3C-compatible
//! trace/span ids, no network exporter and no prompt content by default.
//! A later stage can add an OTLP exporter without changing call sites.

use serde_json::{json, Map, Value};
use sha2::{Digest as _, Sha256};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

mod otlp;
pub use otlp::{OtlpExporter, OtlpHttp, OtlpHttpSender};

pub mod logs;
pub mod metrics;
pub mod semconv;

static SPAN_COUNTER: AtomicU64 = AtomicU64::new(1);

/// OTel span kind. HarnessOS agents/tools are internal operations; remote
/// model/tool calls can be marked client/server by their caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    Internal,
    Client,
    Server,
    Producer,
    Consumer,
}

impl SpanKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Internal => "INTERNAL",
            Self::Client => "CLIENT",
            Self::Server => "SERVER",
            Self::Producer => "PRODUCER",
            Self::Consumer => "CONSUMER",
        }
    }
}

/// OTel span status (the GenAI contract maps failures to ERROR + error.type).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusCode {
    Unset,
    Ok,
    Error,
}

impl StatusCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unset => "UNSET",
            Self::Ok => "OK",
            Self::Error => "ERROR",
        }
    }
}

/// Resource attributes shared by every span in one writer.
#[derive(Debug, Clone)]
pub struct Resource {
    pub attributes: Map<String, Value>,
}

impl Default for Resource {
    fn default() -> Self {
        let mut attributes = Map::new();
        attributes.insert("service.name".to_string(), json!("harnessos"));
        attributes.insert(
            "service.version".to_string(),
            json!(env!("CARGO_PKG_VERSION")),
        );
        attributes.insert(
            "service.instance.id".to_string(),
            json!(std::process::id().to_string()),
        );
        attributes.insert(
            "telemetry.sdk.name".to_string(),
            json!("harnessos.observability"),
        );
        attributes.insert("telemetry.sdk.language".to_string(), json!("rust"));
        attributes.insert(
            "telemetry.sdk.version".to_string(),
            json!(env!("CARGO_PKG_VERSION")),
        );
        Self { attributes }
    }
}

/// OTel instrumentation scope, including the semconv schema URL.
#[derive(Debug, Clone)]
pub struct InstrumentationScope {
    pub name: String,
    pub version: String,
    pub schema_url: String,
}

impl Default for InstrumentationScope {
    fn default() -> Self {
        Self {
            name: "harnessos.observability".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            schema_url: std::env::var("OTEL_SCHEMA_URL")
                .unwrap_or_else(|_| semconv::SCHEMA_URL.to_string()),
        }
    }
}

/// One span event (OTel event model).
#[derive(Debug, Clone)]
pub struct SpanEvent {
    pub name: String,
    pub time_unix_nano: u128,
    pub attributes: Map<String, Value>,
}

/// One span link to another trace/span.
#[derive(Debug, Clone)]
pub struct SpanLink {
    pub trace_id: String,
    pub span_id: String,
    pub attributes: Map<String, Value>,
}

#[derive(Clone)]
pub struct SpanWriter {
    file: Arc<Mutex<File>>,
    path: PathBuf,
    resource: Value,
    scope: Value,
    schema_url: String,
    exporter: Option<Arc<OtlpHttpSender>>,
}

pub struct Span {
    writer: Arc<Mutex<File>>,
    trace_id: String,
    span_id: String,
    parent_span_id: Option<String>,
    name: String,
    kind: SpanKind,
    status: StatusCode,
    status_message: Option<String>,
    start_unix_nano: u128,
    attributes: Map<String, Value>,
    events: Vec<SpanEvent>,
    links: Vec<SpanLink>,
    resource: Value,
    scope: Value,
    schema_url: String,
    exporter: Option<Arc<OtlpHttpSender>>,
    ended: bool,
}

impl SpanWriter {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, String> {
        Self::open_with_scope(path, Resource::default(), InstrumentationScope::default())
    }

    /// Open a writer with explicit OTel resource and instrumentation scope.
    pub fn open_with_scope(
        path: impl Into<PathBuf>,
        resource: Resource,
        scope: InstrumentationScope,
    ) -> Result<Self, String> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|err| format!("open {}: {err}", path.display()))?;
        Ok(Self {
            file: Arc::new(Mutex::new(file)),
            path,
            resource: Value::Object(resource.attributes),
            scope: json!({
                "name": scope.name,
                "version": scope.version,
            }),
            schema_url: scope.schema_url,
            exporter: None,
        })
    }

    /// Enable best-effort OTLP/HTTP export of each closed span.
    pub fn open_with_otlp(
        path: impl Into<PathBuf>,
        exporter: OtlpExporter,
    ) -> Result<Self, String> {
        let mut writer = Self::open(path)?;
        writer.exporter = Some(Arc::new(OtlpHttpSender::spawn(exporter.into_http())));
        Ok(writer)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn start(
        &self,
        trace_id: &str,
        parent_span_id: Option<&str>,
        name: &str,
        attributes: Map<String, Value>,
    ) -> Span {
        self.start_at(trace_id, parent_span_id, name, attributes, now_unix_nano())
    }

    pub fn start_at(
        &self,
        trace_id: &str,
        parent_span_id: Option<&str>,
        name: &str,
        attributes: Map<String, Value>,
        start_unix_nano: u128,
    ) -> Span {
        Span {
            writer: self.file.clone(),
            trace_id: trace_id.to_string(),
            span_id: next_span_id(),
            parent_span_id: parent_span_id.map(ToString::to_string),
            name: name.to_string(),
            kind: SpanKind::Internal,
            status: StatusCode::Unset,
            status_message: None,
            start_unix_nano,
            attributes,
            events: Vec::new(),
            links: Vec::new(),
            resource: self.resource.clone(),
            scope: self.scope.clone(),
            schema_url: self.schema_url.clone(),
            exporter: self.exporter.clone(),
            ended: false,
        }
    }
}

impl Span {
    pub fn span_id(&self) -> &str {
        &self.span_id
    }

    pub fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.attributes.insert(key.to_string(), value.into());
    }

    pub fn set_kind(&mut self, kind: SpanKind) {
        self.kind = kind;
    }

    pub fn set_status(&mut self, status: StatusCode) {
        self.status = status;
    }

    pub fn set_status_message(&mut self, message: impl Into<String>) {
        self.status_message = Some(message.into());
    }

    pub fn add_event(&mut self, name: impl Into<String>, attributes: Map<String, Value>) {
        self.events.push(SpanEvent {
            name: name.into(),
            time_unix_nano: now_unix_nano(),
            attributes,
        });
    }

    pub fn add_link(&mut self, trace_id: impl Into<String>, span_id: impl Into<String>) {
        self.links.push(SpanLink {
            trace_id: trace_id.into(),
            span_id: span_id.into(),
            attributes: Map::new(),
        });
    }

    pub fn end(mut self) {
        self.end_inner();
    }

    pub fn end_with(mut self, attributes: impl IntoIterator<Item = (String, Value)>) {
        for (key, value) in attributes {
            self.attributes.insert(key, value);
        }
        self.end_inner();
    }

    fn end_inner(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        let end_unix_nano = now_unix_nano();
        let duration_ns = end_unix_nano.saturating_sub(self.start_unix_nano);
        let events: Vec<Value> = self
            .events
            .iter()
            .map(|event| {
                json!({
                    "name": event.name,
                    "time_unix_nano": event.time_unix_nano,
                    "attributes": event.attributes,
                })
            })
            .collect();
        let links: Vec<Value> = self
            .links
            .iter()
            .map(|link| {
                json!({
                    "trace_id": link.trace_id,
                    "span_id": link.span_id,
                    "attributes": link.attributes,
                })
            })
            .collect();
        let record = json!({
            "trace_id": self.trace_id,
            "span_id": self.span_id,
            "parent_span_id": self.parent_span_id,
            "name": self.name,
            "kind": self.kind.as_str(),
            "status": {
                "code": self.status.as_str(),
                "message": self.status_message,
            },
            "start_unix_nano": self.start_unix_nano,
            "end_unix_nano": end_unix_nano,
            "duration_ns": duration_ns,
            "attributes": self.attributes,
            "events": events,
            "links": links,
            "resource": self.resource,
            "instrumentation_scope": self.scope,
            "schema_url": self.schema_url,
        });
        if let Ok(mut file) = self.writer.lock() {
            let _ = writeln!(file, "{record}");
        }
        if let Some(exporter) = &self.exporter {
            exporter.send(
                "/v1/traces",
                &otlp::traces_payload(std::slice::from_ref(&record)),
            );
        }
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        self.end_inner();
    }
}

/// Deterministic trace id for a session, so `harnessctl trace <session>` can
/// find the trace without a separate lookup table.
pub fn trace_id_for_session(session: &str) -> String {
    let digest = Sha256::digest(format!("harness-session:{session}").as_bytes());
    hex(&digest[..16])
}

pub fn trace_id_for_agent(agent: &str) -> String {
    let digest = Sha256::digest(format!("harness-agent:{agent}").as_bytes());
    hex(&digest[..16])
}

/// A fresh, non-deterministic trace id for one operation/request.
///
/// Session-scoped tracing must use this rather than `trace_id_for_session`,
/// otherwise several independent runs in one conversation share a single
/// trace with multiple root spans. `gen_ai.conversation.id` carries the
/// conversation correlation instead.
pub fn new_trace_id() -> String {
    let counter = SPAN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = now_unix_nano();
    let digest = Sha256::digest(format!("{nanos}:{counter}:{}", std::process::id()).as_bytes());
    hex(&digest[..16])
}

pub fn traceparent(trace_id: &str, span_id: &str) -> Result<String, String> {
    if trace_id.len() != 32 || span_id.len() != 16 {
        return Err("traceparent requires 32-hex trace id and 16-hex span id".to_string());
    }
    if !is_hex(trace_id) || !is_hex(span_id) {
        return Err("traceparent ids must be lowercase hex".to_string());
    }
    Ok(format!("00-{trace_id}-{span_id}-01"))
}

pub fn parse_traceparent(value: &str) -> Result<(String, String), String> {
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() != 4 || parts[0] != "00" {
        return Err("invalid traceparent".to_string());
    }
    if parts[1].len() != 32 || parts[2].len() != 16 {
        return Err("invalid traceparent ids".to_string());
    }
    if !is_hex(parts[1]) || !is_hex(parts[2]) {
        return Err("invalid traceparent hex".to_string());
    }
    Ok((parts[1].to_string(), parts[2].to_string()))
}

fn next_span_id() -> String {
    let counter = SPAN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = now_unix_nano();
    let digest = Sha256::digest(format!("{nanos}:{counter}:{}", std::process::id()).as_bytes());
    hex(&digest[..8])
}

pub fn now_unix_nano() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn is_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traceparent_roundtrip() {
        let trace = "a".repeat(32);
        let span = "b".repeat(16);
        let value = traceparent(&trace, &span).unwrap();
        assert_eq!(parse_traceparent(&value).unwrap(), (trace, span));
    }

    #[test]
    fn session_trace_is_deterministic() {
        assert_eq!(trace_id_for_session("s-1"), trace_id_for_session("s-1"));
        assert_ne!(trace_id_for_session("s-1"), trace_id_for_session("s-2"));
        assert_eq!(trace_id_for_session("s-1").len(), 32);
    }

    #[test]
    fn span_payload_is_bounded() {
        let path = std::env::temp_dir().join(format!(
            "harness-otel-bounded-{}-{}.jsonl",
            std::process::id(),
            now_unix_nano()
        ));
        let writer = SpanWriter::open(&path).unwrap();
        for _ in 0..100 {
            writer
                .start(
                    &trace_id_for_session("s-bounded"),
                    None,
                    "execute_tool calc",
                    Map::new(),
                )
                .end();
        }
        let bytes = std::fs::metadata(&path).unwrap().len();
        assert!(bytes < 128 * 1024, "100 spans used {bytes} bytes");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn writes_otel_span_shape() {
        let path = std::env::temp_dir().join(format!(
            "harness-otel-shape-{}-{}.jsonl",
            std::process::id(),
            now_unix_nano()
        ));
        let writer = SpanWriter::open(&path).unwrap();
        let mut span = writer.start(
            &trace_id_for_session("s-shape"),
            None,
            "execute_tool calc",
            Map::new(),
        );
        span.set_kind(SpanKind::Internal);
        span.set_status(StatusCode::Error);
        span.add_event("harness.tool.spill", Map::new());
        span.add_link("a".repeat(32), "b".repeat(16));
        span.end();
        let text = std::fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(value["kind"], "INTERNAL");
        assert_eq!(value["status"]["code"], "ERROR");
        assert_eq!(value["events"][0]["name"], "harness.tool.spill");
        assert_eq!(value["links"][0]["trace_id"].as_str().unwrap().len(), 32);
        assert_eq!(value["resource"]["service.name"], "harnessos");
        assert_eq!(
            value["instrumentation_scope"]["name"],
            "harnessos.observability"
        );
        assert!(value["schema_url"]
            .as_str()
            .unwrap()
            .contains("opentelemetry"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn writes_span_jsonl() {
        let path = std::env::temp_dir().join(format!(
            "harness-otel-{}-{}.jsonl",
            std::process::id(),
            now_unix_nano()
        ));
        let writer = SpanWriter::open(&path).unwrap();
        let span = writer.start(&trace_id_for_session("s-1"), None, "agent.step", Map::new());
        span.end();
        let text = std::fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(value["name"], "agent.step");
        assert_eq!(value["trace_id"].as_str().unwrap().len(), 32);
        let _ = std::fs::remove_file(path);
    }
}
