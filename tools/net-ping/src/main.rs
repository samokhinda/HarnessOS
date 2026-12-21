//! net.ping — TCP reachability check for sandboxed agents.
//!
//! The tool never opens raw ICMP sockets. It measures TCP connect latency
//! (directly when unsandboxed, or via toold's CONNECT proxy in the sandbox).
//! The destination comes from a URL and is checked by toold's allow_net.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

fn main() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(err) => {
                let _ = writeln!(out, "{}", error(Value::Null, -32700, format!("parse error: {err}")));
                let _ = out.flush();
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let response = match method {
            "initialize" => Ok(json!({
                "protocolVersion": "harnessos/1",
                "serverInfo": { "name": "net.ping", "version": env!("CARGO_PKG_VERSION") }
            })),
            "tools/list" => Ok(json!({ "tools": [descriptor()] })),
            "tools/call" => handle_call(request.get("params").cloned().unwrap_or(Value::Null)),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        let payload = match response {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error(id, code, message),
        };
        if writeln!(out, "{payload}").is_err() {
            break;
        }
        let _ = out.flush();
    }
}

fn error(id: Value, code: i32, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn descriptor() -> Value {
    json!({
        "name": "net.ping",
        "description": "TCP-ping an allowlisted URL destination (host:port) and report latency",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": { "type": "string", "description": "http(s) URL; destination must be in allow_net" },
                "count": { "type": "integer", "minimum": 1, "maximum": 5, "default": 3 },
                "timeout_ms": { "type": "integer", "minimum": 100, "maximum": 5000, "default": 1500 }
            },
            "required": ["url"],
            "additionalProperties": false
        }
    })
}

fn handle_call(params: Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "net.ping" {
        return Err((-32601, format!("unknown tool '{name}'")));
    }
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let url = args.get("url").and_then(Value::as_str)
        .ok_or_else(|| (-32602, "url is required".to_string()))?;
    let (host, port) = parse_url(url).map_err(|err| (-32602, err))?;
    let count = args.get("count").and_then(Value::as_u64).unwrap_or(3).clamp(1, 5);
    let timeout_ms = args.get("timeout_ms").and_then(Value::as_u64).unwrap_or(1500).clamp(100, 5000);
    let timeout = Duration::from_millis(timeout_ms);

    let mut attempts = Vec::new();
    let mut ok = 0u64;
    for _ in 0..count {
        let started = Instant::now();
        let result = connect(&host, port, timeout);
        let latency = started.elapsed().as_millis() as u64;
        match result {
            Ok(()) => {
                ok += 1;
                attempts.push(json!({"ok": true, "latency_ms": latency}));
            }
            Err(err) => attempts.push(json!({"ok": false, "error": err, "latency_ms": latency})),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(json!({
        "ok": ok == count,
        "host": host,
        "port": port,
        "count": count,
        "success": ok,
        "attempts": attempts,
        "summary": format!("{ok}/{count} TCP connects passed")
    }))
}

fn parse_url(url: &str) -> Result<(String, u16), String> {
    let (rest, default_port) = if let Some(rest) = url.strip_prefix("https://") {
        (rest, 443)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (rest, 80)
    } else {
        return Err("url must start with http:// or https://".to_string());
    };
    let authority = rest.split(['/', '?']).next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if authority.is_empty() {
        return Err("url has no host".to_string());
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        let port = port.parse::<u16>().map_err(|_| "invalid port".to_string())?;
        Ok((host.to_string(), port))
    } else {
        Ok((authority.to_string(), default_port))
    }
}

fn connect(host: &str, port: u16, timeout: Duration) -> Result<(), String> {
    if let Ok(proxy) = std::env::var("HARNESSOS_HTTP_PROXY") {
        if !proxy.is_empty() {
            let mut unix = UnixStream::connect(&proxy).map_err(|err| format!("proxy: {err}"))?;
            let _ = unix.set_read_timeout(Some(timeout));
            let _ = unix.set_write_timeout(Some(timeout));
            let destination = format!("{host}:{port}");
            unix.write_all(format!("CONNECT {destination} HTTP/1.1\r\nHost: {destination}\r\n\r\n").as_bytes())
                .map_err(|err| format!("proxy write: {err}"))?;
            let mut reader = BufReader::new(unix.try_clone().map_err(|err| err.to_string())?);
            let mut status = String::new();
            reader.read_line(&mut status).map_err(|err| format!("proxy read: {err}"))?;
            if !status.contains(" 200 ") {
                return Err(format!("proxy denied: {}", status.trim()));
            }
            // Do not read further: the proxy may keep the tunnel open; a TCP
            // CONNECT is enough to measure reachability.
            return Ok(());
        }
    }
    let address = format!("{host}:{port}");
    let mut addrs = address.to_socket_addrs().map_err(|err| format!("resolve: {err}"))?;
    let Some(addr) = addrs.next() else {
        return Err("no address".to_string());
    };
    TcpStream::connect_timeout(&addr, timeout)
        .map(|_| ())
        .map_err(|err| format!("connect: {err}"))
}
