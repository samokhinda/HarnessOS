//! servicegw — reverse proxy for application services (Stage 1 M2 ingress).
//!
//! Publishes app services on the stable path:
//!   /api/apps/<agent>/<service>/<port>/<path>
//! and tunnels HTTP/1.1 and WebSocket traffic to the loopback port the
//! `AppServiceManager` allocated. Requests must carry the HarnessUI token.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

const DEFAULT_LISTEN: &str = "127.0.0.1:8091";
const DEFAULT_TOKEN: &str = "/run/harness/ui.token";
const MAX_HEADER: usize = 32 * 1024;

fn log(text: String) {
    let _ = writeln!(std::io::stderr(), "servicegw: {text}");
}

fn read_token(token_file: &str) -> Option<String> {
    std::fs::read_to_string(token_file)
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn authorized(head: &str, token: &str) -> bool {
    let lower = head.to_ascii_lowercase();
    for line in lower.lines() {
        if let Some(value) = line.strip_prefix("cookie:") {
            for part in value.split(';') {
                if let Some(cookie) = part.trim().strip_prefix("harnessui_token=") {
                    if cookie == token {
                        return true;
                    }
                }
            }
        }
        if let Some(value) = line.strip_prefix("x-harnessui-token:") {
            if value.trim() == token {
                return true;
            }
        }
    }
    false
}

fn handle_client(mut client: TcpStream, token: &str) {
    let _ = client.set_read_timeout(Some(Duration::from_secs(30)));
    let mut reader = BufReader::new(client.try_clone().unwrap());
    let mut head = Vec::new();
    // Read the request head up to the blank line.
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        head.extend_from_slice(line.as_bytes());
        if head.len() > MAX_HEADER {
            let _ = client.write_all(
                b"HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n",
            );
            return;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
    }

    let head_text = String::from_utf8_lossy(&head);
    if !authorized(&head_text, token) {
        let _ = client.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 12\r\nConnection: close\r\n\r\nunauthorized");
        return;
    }

    let mut lines = head_text.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");

    // Parse /api/apps/<agent>/<service>/<port>/...
    let rest = target.strip_prefix("/api/apps/").unwrap_or("");
    let mut segments = rest.splitn(4, '/');
    let _agent = segments.next().unwrap_or("");
    let _service = segments.next().unwrap_or("");
    let port_text = segments.next().unwrap_or("");
    let Ok(port) = port_text.parse::<u16>() else {
        let _ = client.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    };
    let upstream_path = format!("/{}", segments.next().unwrap_or(""));

    let mut upstream = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(stream) => stream,
        Err(_) => {
            let _ = client.write_all(
                b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            return;
        }
    };

    // Rebuild the head: keep every header except Host/Proxy-Connection and
    // replace Host with the upstream authority.
    let mut out = format!("{method} {upstream_path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for line in head_text.lines().skip(1) {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("host:") || lower.starts_with("proxy-connection:") {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    if upstream.write_all(out.as_bytes()).is_err() {
        return;
    }

    // Tunnel the remaining bytes bidirectionally. This carries both a request
    // body and an upgraded WebSocket/stream.
    let mut client_read = client.try_clone().unwrap();
    let mut upstream_write = upstream.try_clone().unwrap();
    let a = std::thread::spawn(move || {
        let _ = std::io::copy(&mut client_read, &mut upstream_write);
        let _ = upstream_write.shutdown(std::net::Shutdown::Write);
    });
    let mut upstream_read = upstream;
    let mut client_write = client;
    let _ = std::io::copy(&mut upstream_read, &mut client_write);
    let _ = client_write.shutdown(std::net::Shutdown::Write);
    let _ = a.join();
}

fn main() -> ExitCode {
    let mut listen =
        std::env::var("HARNESS_SERVICEGW_LISTEN").unwrap_or_else(|_| DEFAULT_LISTEN.to_string());
    let token_file =
        std::env::var("HARNESS_UI_TOKEN").unwrap_or_else(|_| DEFAULT_TOKEN.to_string());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--listen" => {
                index += 1;
                listen = args.get(index).cloned().unwrap_or(listen);
            }
            "--token-file" => {
                index += 1;
                let _ = args.get(index).cloned().unwrap_or(token_file.clone());
            }
            other => {
                eprintln!("servicegw: unknown argument {other}");
                return ExitCode::FAILURE;
            }
        }
        index += 1;
    }

    let Some(token) = read_token(&token_file) else {
        eprintln!("servicegw: token file {token_file} is not ready");
        return ExitCode::FAILURE;
    };

    let listener = match TcpListener::bind(&listen) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("servicegw: bind {listen}: {err}");
            return ExitCode::FAILURE;
        }
    };
    log(format!("listening on {listen}"));

    for stream in listener.incoming().flatten() {
        let token = token.clone();
        std::thread::spawn(move || handle_client(stream, &token));
    }
    ExitCode::SUCCESS
}
