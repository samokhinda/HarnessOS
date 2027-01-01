//! Minimal OTel metrics recorder with optional OTLP/HTTP JSON export.
//!
//! The OS keeps its own durable usage ledger (`usage.jsonl`) for billing; this
//! module exists to expose the GenAI semantic-convention metrics over OTLP
//! `/v1/metrics` for external collectors. It is deliberately small: counters
//! and histograms are aggregated in memory and flushed best-effort.

use crate::otlp::{OtlpHttp, OtlpHttpSender};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::sync::{Arc, Mutex};

/// Histogram advisory bucket boundaries used by HarnessOS until v0.2.0 pins
/// the `main` boundaries. Kept in one place so the change is a single edit.
pub const DEFAULT_HISTOGRAM_BOUNDARIES: [f64; 0] = [];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricKind {
    Counter,
    Histogram,
}

#[derive(Debug, Clone)]
pub struct Metric {
    pub name: String,
    pub description: String,
    pub unit: String,
    pub kind: MetricKind,
    pub value: f64,
    pub attributes: Map<String, Value>,
    pub time_unix_nano: u128,
}

#[derive(Clone)]
pub struct MetricsWriter {
    file: Option<Arc<Mutex<std::fs::File>>>,
    metrics: Arc<Mutex<Vec<Metric>>>,
    exporter: Option<Arc<OtlpHttpSender>>,
    resource: Value,
    scope: Value,
    schema_url: String,
}

impl MetricsWriter {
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
            metrics: Arc::new(Mutex::new(Vec::new())),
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

    pub fn record_counter(
        &self,
        name: &str,
        unit: &str,
        value: u64,
        attributes: Map<String, Value>,
    ) {
        self.record(Metric {
            name: name.to_string(),
            description: String::new(),
            unit: unit.to_string(),
            kind: MetricKind::Counter,
            value: value as f64,
            attributes,
            time_unix_nano: crate::now_unix_nano(),
        });
    }

    pub fn record_histogram(
        &self,
        name: &str,
        unit: &str,
        value: f64,
        attributes: Map<String, Value>,
    ) {
        self.record(Metric {
            name: name.to_string(),
            description: String::new(),
            unit: unit.to_string(),
            kind: MetricKind::Histogram,
            value,
            attributes,
            time_unix_nano: crate::now_unix_nano(),
        });
    }

    fn record(&self, metric: Metric) {
        let mut metrics = self
            .metrics
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(file) = &self.file {
            if let Ok(mut file) = file.lock() {
                let _ = writeln!(file, "{}", metric_to_json(&metric));
            }
        }
        metrics.push(metric);
    }

    /// Post the accumulated snapshot once and clear it. Call this at a natural
    /// boundary (end of an agent invocation) rather than on every record, so
    /// the exporter does not turn each metric into an O(n²) series of posts.
    pub fn flush(&self) {
        let mut metrics = self
            .metrics
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if metrics.is_empty() {
            return;
        }
        if let Some(exporter) = &self.exporter {
            let snapshot = metrics.clone();
            exporter.send("/v1/metrics", &payload(self, &snapshot));
        }
        metrics.clear();
    }
}

fn metric_to_json(metric: &Metric) -> Value {
    json!({
        "name": metric.name,
        "unit": metric.unit,
        "kind": if metric.kind == MetricKind::Counter { "counter" } else { "histogram" },
        "value": metric.value,
        "attributes": metric.attributes,
        "time_unix_nano": metric.time_unix_nano,
    })
}

#[derive(Clone)]
struct AggregatedMetric {
    name: String,
    unit: String,
    kind: MetricKind,
    attributes: Map<String, Value>,
    count: u64,
    sum: f64,
    start_time: u128,
    end_time: u128,
}

fn payload(writer: &MetricsWriter, metrics: &[Metric]) -> Value {
    let mut groups: std::collections::BTreeMap<String, AggregatedMetric> =
        std::collections::BTreeMap::new();
    for metric in metrics {
        let kind_marker = if metric.kind == MetricKind::Counter {
            "counter"
        } else {
            "histogram"
        };
        let attr_key =
            serde_json::to_string(&metric.attributes).unwrap_or_else(|_| "{}".to_string());
        let key = format!("{}|{}|{kind_marker}|{attr_key}", metric.name, metric.unit);
        let entry = groups.entry(key).or_insert_with(|| AggregatedMetric {
            name: metric.name.clone(),
            unit: metric.unit.clone(),
            kind: metric.kind,
            attributes: metric.attributes.clone(),
            count: 0,
            sum: 0.0,
            start_time: metric.time_unix_nano,
            end_time: metric.time_unix_nano,
        });
        entry.count += 1;
        entry.sum += metric.value;
        entry.start_time = entry.start_time.min(metric.time_unix_nano);
        entry.end_time = entry.end_time.max(metric.time_unix_nano);
    }

    let scope_value = writer.scope.clone();
    let schema_url = writer.schema_url.clone();
    let resource_attributes = otlp_attributes(&writer.resource);
    json!({
        "resourceMetrics": [{
            "resource": { "attributes": resource_attributes },
            "schemaUrl": schema_url,
            "scopeMetrics": [{
                "scope": scope_value,
                "schemaUrl": schema_url,
                "metrics": groups
                    .values()
                    .map(otlp_grouped_metric)
                    .collect::<Vec<_>>(),
            }]
        }]
    })
}

fn otlp_grouped_metric(metric: &AggregatedMetric) -> Value {
    let attributes = otlp_attributes(&Value::Object(metric.attributes.clone()));
    let count = metric.count.to_string();
    match metric.kind {
        MetricKind::Counter => json!({
            "name": metric.name,
            "unit": metric.unit,
            "sum": {
                "dataPoints": [{
                    "attributes": attributes,
                    "startTimeUnixNano": metric.start_time.to_string(),
                    "timeUnixNano": metric.end_time.to_string(),
                    "asDouble": metric.sum,
                }],
                "aggregationTemporality": 2,
                "isMonotonic": true,
            }
        }),
        MetricKind::Histogram => json!({
            "name": metric.name,
            "unit": metric.unit,
            "histogram": {
                "dataPoints": [{
                    "attributes": attributes,
                    "startTimeUnixNano": metric.start_time.to_string(),
                    "timeUnixNano": metric.end_time.to_string(),
                    "count": count,
                    "sum": metric.sum,
                    "bucketCounts": [count],
                    "explicitBounds": DEFAULT_HISTOGRAM_BOUNDARIES,
                }],
                "aggregationTemporality": 2,
            }
        }),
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
    use std::net::TcpListener;
    use std::path::PathBuf;

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!(
            "harness-metrics-{}-{}.jsonl",
            std::process::id(),
            crate::now_unix_nano()
        ))
    }

    #[test]
    fn writes_metric_jsonl() {
        let path = temp();
        let writer = MetricsWriter::open(Some(&path)).unwrap();
        writer.record_counter(
            "gen_ai.client.inference.usage.input_tokens",
            "{token}",
            10,
            Map::new(),
        );
        let text = std::fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(value["name"], "gen_ai.client.inference.usage.input_tokens");
        assert_eq!(value["unit"], "{token}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn builds_valid_otlp_metrics_shape() {
        let writer = MetricsWriter::open(None).unwrap();
        let metrics = vec![Metric {
            name: "gen_ai.client.inference.duration".to_string(),
            description: String::new(),
            unit: "s".to_string(),
            kind: MetricKind::Histogram,
            value: 1.0,
            attributes: Map::new(),
            time_unix_nano: crate::now_unix_nano(),
        }];
        let value = payload(&writer, &metrics);
        assert!(value["resourceMetrics"][0]["scopeMetrics"][0]["metrics"].is_array());
        assert_eq!(
            value["resourceMetrics"][0]["scopeMetrics"][0]["metrics"][0]["name"],
            "gen_ai.client.inference.duration"
        );
    }

    #[test]
    fn posts_metrics_to_mock_collector() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let received = Arc::new(AtomicBool::new(false));
        let received_server = Arc::clone(&received);
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = stream.read_to_end(&mut buf);
            let text = String::from_utf8_lossy(&buf);
            received_server.store(true, Ordering::SeqCst);
            let status = if text.contains("resourceMetrics") {
                "200 OK"
            } else {
                "400 Bad Request"
            };
            let body = "{}";
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            use std::io::Write;
            let _ = stream.write_all(response.as_bytes());
        });
        let exporter =
            OtlpHttp::new(&format!("http://127.0.0.1:{}/v1/metrics", address.port())).unwrap();
        let writer = MetricsWriter::open(None).unwrap().with_otlp(exporter);
        writer.record_counter(
            "gen_ai.client.inference.usage.input_tokens",
            "{token}",
            3,
            Map::new(),
        );
        writer.flush();
        for _ in 0..200 {
            if received.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            received.load(Ordering::SeqCst),
            "async exporter never posted"
        );
        server.join().unwrap();
    }
}
