//! Minimal HTTP CONNECT/absolute-URI proxy for sandboxed network tools.
//!
//! Network tools run in a fresh network namespace (no route/DNS). They talk to
//! this proxy over a Unix socket; the proxy lives in toold's namespace, checks
//! the configured host allowlist and relays bytes. TLS stays end-to-end
//! (CONNECT), so the proxy never sees plaintext HTTPS.
use crate::server::NetPolicy;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

pub const SOCKET_PATH: &str = "/run/harness-netproxy.sock";

pub fn spawn(policy: NetPolicy) {
    let _ = std::fs::remove_file(SOCKET_PATH);
    let Ok(listener) = UnixListener::bind(SOCKET_PATH) else {
        return;
    };
    let _ = std::fs::set_permissions(SOCKET_PATH, std::fs::Permissions::from_mode(0o666));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let policy = policy.clone();
            std::thread::spawn(move || {
                let _ = handle(stream, &policy);
            });
        }
    });
}

fn handle(client: UnixStream, policy: &NetPolicy) -> Result<(), String> {
    let mut reader = BufReader::new(client.try_clone().map_err(|e| e.to_string())?);
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .map_err(|e| e.to_string())?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if method.eq_ignore_ascii_case("CONNECT") {
        if !policy.allows(target) {
            let _ = client_write(&client, "HTTP/1.1 403 Forbidden\r\n\r\n");
            return Ok(());
        }
        let upstream = TcpStream::connect(target).map_err(|e| format!("connect {target}: {e}"))?;
        let _ = upstream.set_read_timeout(Some(Duration::from_secs(300)));
        client_write(&client, "HTTP/1.1 200 Connection established\r\n\r\n")?;
        return relay(client, upstream);
    }

    // Absolute-form GET http://host:port/path -> origin-form for the server.
    let Some(rest) = target.strip_prefix("http://") else {
        let _ = client_write(&client, "HTTP/1.1 400 Bad Request\r\n\r\n");
        return Ok(());
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    let destination = if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{authority}:80")
    };
    if !policy.allows(&destination) {
        let _ = client_write(&client, "HTTP/1.1 403 Forbidden\r\n\r\n");
        return Ok(());
    }
    let path = format!(
        "/{}",
        rest.split_once('/').map(|(_, tail)| tail).unwrap_or("")
    );
    let upstream =
        TcpStream::connect(&destination).map_err(|e| format!("connect {destination}: {e}"))?;
    let mut request = format!("{method} {path} HTTP/1.1\r\n");
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        if line == "\r\n" {
            break;
        }
        if line.to_ascii_lowercase().starts_with("proxy-connection:") {
            continue;
        }
        request.push_str(&line);
    }
    request.push_str("\r\n");
    let mut upstream_writer = upstream.try_clone().map_err(|e| e.to_string())?;
    upstream_writer
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    relay(client, upstream)
}

fn client_write(client: &UnixStream, text: &str) -> Result<(), String> {
    let mut writer = client.try_clone().map_err(|e| e.to_string())?;
    writer.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

fn relay(client: UnixStream, upstream: TcpStream) -> Result<(), String> {
    let mut client_read = client.try_clone().map_err(|e| e.to_string())?;
    let mut upstream_write = upstream.try_clone().map_err(|e| e.to_string())?;
    let to_upstream = std::thread::spawn(move || {
        let _ = std::io::copy(&mut client_read, &mut upstream_write);
        // Propagate the client's half-close so the origin can finish its side.
        let _ = upstream_write.shutdown(Shutdown::Write);
    });
    let mut upstream_read = upstream;
    let mut client_write = client;
    let _ = std::io::copy(&mut upstream_read, &mut client_write);
    // Signal EOF to the tool. Without this the tool waits for the completed
    // HTTP response while the proxy waits for the tool to close (deadlock).
    let _ = client_write.shutdown(Shutdown::Write);
    let _ = to_upstream.join();
    Ok(())
}
