//! Shared HTTP(S) transport for HarnessOS network tools.
//!
//! All network tools must use the same URL/allowlist semantics, TLS validation,
//! CONNECT-proxy path and same-origin redirect policy. Keeping the transport
//! here prevents tool-specific copies from drifting (for example, one tool
//! accepting `*` while another only compares exact `host:port` entries).

use harnessos_net_policy::{allowlist_allows, is_redirect_status, parse_url, resolve_redirect, same_origin, ParsedUrl};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

pub use harnessos_net_policy::{ParsedUrl as Url, MAX_REDIRECTS, MAX_URL_LENGTH};

/// Default maximum response body for `http.fetch`.
pub const MAX_FETCH_BYTES: usize = 5_000_000;
/// Default maximum decoded body for `http.fetch`.
pub const MAX_FETCH_CHARS: usize = 100_000;
/// Default connect timeout for network tools.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Default read timeout for network tools.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Options shared by network tool requests.
#[derive(Debug, Clone)]
pub struct HttpOptions {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub max_redirects: usize,
    pub user_agent: String,
    pub max_bytes: usize,
    pub max_chars: Option<usize>,
    /// HTTP method (GET, POST, PUT, PATCH, DELETE, HEAD).
    pub method: String,
    /// Caller-supplied headers (Host/Content-Length/Connection reserved).
    pub headers: Vec<(String, String)>,
    /// Request body for POST/PUT/PATCH/DELETE.
    pub body: Vec<u8>,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            connect_timeout: CONNECT_TIMEOUT,
            read_timeout: READ_TIMEOUT,
            max_redirects: MAX_REDIRECTS,
            user_agent: "harnessos-net-tool/0.1".to_string(),
            max_bytes: MAX_FETCH_BYTES,
            max_chars: Some(MAX_FETCH_CHARS),
            method: "GET".to_string(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

/// A fetched text response, already bounded by the transport limits.
#[derive(Debug, Clone)]
pub struct FetchedText {
    pub status: u16,
    pub final_url: ParsedUrl,
    pub headers: Vec<(String, String)>,
    /// Cookies collected from Set-Cookie across the redirect chain.
    pub cookies: Vec<String>,
    pub body: String,
    pub truncated: bool,
}

/// An open HTTP response whose body can be streamed by a tool.
pub struct HttpResponse {
    pub status: u16,
    pub final_url: ParsedUrl,
    pub headers: Vec<(String, String)>,
    /// Cookies collected from Set-Cookie across the redirect chain.
    pub cookies: Vec<String>,
    pub body: ResponseBody,
}

impl HttpResponse {
    /// Header value by case-insensitive name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

/// Read through a response body, decoding chunked transfer encoding when used.
pub struct ResponseBody {
    reader: BufReader<Box<dyn Stream>>,
    mode: BodyMode,
}

enum BodyMode {
    Raw { remaining: Option<u64> },
    Chunked { remaining: usize, state: ChunkState },
}

#[derive(Copy, Clone)]
enum ChunkState {
    Size,
    Data,
    Crlf,
    Trailers,
    Done,
}

impl ResponseBody {
    fn new(reader: BufReader<Box<dyn Stream>>, headers: &[(String, String)]) -> Result<Self, String> {
        let chunked = headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().split(',').any(|part| part.trim() == "chunked")
        });
        if chunked {
            return Ok(Self {
                reader,
                mode: BodyMode::Chunked {
                    remaining: 0,
                    state: ChunkState::Size,
                },
            });
        }
        let remaining = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .map(|(_, value)| {
                value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| "invalid Content-Length header".to_string())
            })
            .transpose()?;
        Ok(Self {
            reader,
            mode: BodyMode::Raw { remaining },
        })
    }

}

fn read_chunk_line(reader: &mut BufReader<Box<dyn Stream>>) -> std::io::Result<String> {
    let mut line = String::new();
    let n = reader.read_line(&mut line)?;
    if n == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "malformed chunked response",
        ));
    }
    if line.len() > 16 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "chunked header line too long",
        ));
    }
    Ok(line)
}

impl Read for ResponseBody {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        match &mut self.mode {
            BodyMode::Raw { remaining } => {
                if let Some(remaining) = remaining {
                    if *remaining == 0 {
                        return Ok(0);
                    }
                    let take = (*remaining).min(buf.len() as u64) as usize;
                    let n = self.reader.read(&mut buf[..take])?;
                    if n == 0 {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            "response ended before Content-Length",
                        ));
                    }
                    *remaining -= n as u64;
                    return Ok(n);
                }
                self.reader.read(buf)
            }
            BodyMode::Chunked { remaining, state } => loop {
                match *state {
                    ChunkState::Size => {
                        let line = read_chunk_line(&mut self.reader)?;
                        let raw = line.trim().split(';').next().unwrap_or("").trim();
                        let size = usize::from_str_radix(raw, 16).map_err(|_| {
                            std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid chunk size")
                        })?;
                        if size == 0 {
                            *state = ChunkState::Trailers;
                        } else {
                            *remaining = size;
                            *state = ChunkState::Data;
                        }
                    }
                    ChunkState::Data => {
                        if *remaining == 0 {
                            *state = ChunkState::Crlf;
                            continue;
                        }
                        let take = (*remaining).min(buf.len());
                        let n = self.reader.read(&mut buf[..take])?;
                        if n == 0 {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::UnexpectedEof,
                                "chunked response ended before chunk size",
                            ));
                        }
                        *remaining -= n;
                        return Ok(n);
                    }
                    ChunkState::Crlf => {
                        let _ = read_chunk_line(&mut self.reader)?;
                        *state = ChunkState::Size;
                    }
                    ChunkState::Trailers => {
                        let line = read_chunk_line(&mut self.reader)?;
                        if line == "\r\n" || line == "\n" {
                            *state = ChunkState::Done;
                        }
                    }
                    ChunkState::Done => return Ok(0),
                }
            },
        }
    }
}

fn allowlist_from_env() -> Vec<String> {
    std::env::var("TOOLD_CHILD_ALLOW_NET")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn ensure_allowed(destination: &str) -> Result<(), String> {
    if allowlist_allows(&allowlist_from_env(), destination) {
        Ok(())
    } else {
        Err(format!(
            "network destination '{destination}' is not allowlisted"
        ))
    }
}

/// Public roots plus an optional operator-provided CA (private endpoints).
fn root_store() -> Result<RootCertStore, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let ca_path = std::env::var("HARNESSOS_TLS_CA_FILE")
        .unwrap_or_else(|_| "/etc/harness/tls/ca.pem".to_string());
    match std::fs::read(&ca_path) {
        Ok(data) => {
            for cert in rustls_pemfile::certs(&mut Cursor::new(data)) {
                let cert = cert.map_err(|err| format!("invalid CA in {ca_path}: {err}"))?;
                roots
                    .add(cert)
                    .map_err(|err| format!("cannot add CA {ca_path}: {err}"))?;
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("cannot read {ca_path}: {err}")),
    }
    Ok(roots)
}

fn tls_connect<S: Read + Write>(
    stream: S,
    host: &str,
) -> Result<StreamOwned<ClientConnection, S>, String> {
    let roots = root_store()?;
    let config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|err| format!("invalid TLS server name '{host}': {err}"))?;
    let connection = ClientConnection::new(Arc::new(config), server_name)
        .map_err(|err| format!("TLS init failed: {err}"))?;
    Ok(StreamOwned::new(connection, stream))
}

fn connect(url: &ParsedUrl, options: &HttpOptions) -> Result<Box<dyn Stream>, String> {
    if let Ok(proxy) = std::env::var("HARNESSOS_HTTP_PROXY") {
        if !proxy.is_empty() {
            let mut unix = UnixStream::connect(&proxy)
                .map_err(|err| format!("connect netproxy {proxy}: {err}"))?;
            let _ = unix.set_read_timeout(Some(options.read_timeout));
            let _ = unix.set_write_timeout(Some(options.connect_timeout));
            let connect = format!(
                "CONNECT {} HTTP/1.1\r\nHost: {}\r\n\r\n",
                url.destination, url.destination
            );
            unix.write_all(connect.as_bytes())
                .map_err(|err| format!("netproxy write: {err}"))?;
            let mut status = Vec::new();
            let mut byte = [0u8; 1];
            while !status.ends_with(b"\r\n\r\n") {
                if unix.read(&mut byte).map_err(|err| err.to_string())? == 0 {
                    break;
                }
                status.push(byte[0]);
                if status.len() > 4096 {
                    return Err("netproxy response too large".to_string());
                }
            }
            if !String::from_utf8_lossy(&status).contains(" 200 ") {
                return Err(format!(
                    "netproxy denied {}: {}",
                    url.destination,
                    String::from_utf8_lossy(&status).trim()
                ));
            }
            if url.tls {
                let inner: Box<dyn Stream> = Box::new(unix);
                let tls = tls_connect(inner, &url.host)?;
                return Ok(Box::new(tls));
            }
            return Ok(Box::new(unix));
        }
    }

    let addresses: Vec<_> = (url.host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|err| format!("cannot resolve {}: {err}", url.host))?
        .collect();
    let mut last_error = format!("cannot resolve {}", url.host);
    for address in addresses {
        match TcpStream::connect_timeout(&address, options.connect_timeout) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(options.read_timeout));
                if url.tls {
                    let tls = tls_connect(stream, &url.host)?;
                    return Ok(Box::new(tls));
                }
                return Ok(Box::new(stream));
            }
            Err(err) => last_error = format!("connect to {address} failed: {err}"),
        }
    }
    Err(last_error)
}

fn normalize_method(method: &str) -> Result<String, String> {
    let method = method.trim().to_ascii_uppercase();
    if matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD") {
        Ok(method)
    } else {
        Err(format!("unsupported HTTP method '{method}'"))
    }
}

fn validate_header(name: &str, value: &str) -> Result<(), String> {
    let reserved = ["host", "content-length", "connection", "transfer-encoding", "proxy-connection"];
    if name.is_empty() || name.len() > 128 {
        return Err("invalid header name".to_string());
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return Err(format!("invalid header name '{name}'"));
    }
    if reserved.iter().any(|item| name.eq_ignore_ascii_case(item)) {
        return Err(format!("header '{name}' is managed by the client"));
    }
    if value.len() > 8192 || value.bytes().any(|byte| byte == b'\r' || byte == b'\n' || byte == 0) {
        return Err(format!("invalid header value for '{name}'"));
    }
    Ok(())
}

fn remember_cookies(cookies: &mut Vec<String>, headers: &[(String, String)]) {
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let Some(pair) = value.split(';').next().map(str::trim) else {
            continue;
        };
        if pair.is_empty() || !pair.contains('=') || pair.len() > 2048 {
            continue;
        }
        let cookie_name = pair.split('=').next().unwrap_or("");
        if let Some(existing) = cookies
            .iter_mut()
            .find(|existing| existing.split('=').next() == Some(cookie_name))
        {
            *existing = pair.to_string();
        } else if cookies.len() < 32 {
            cookies.push(pair.to_string());
        }
    }
}

/// Open one URL, following allowed same-origin redirects.
pub fn open(url: &str, options: &HttpOptions) -> Result<HttpResponse, String> {
    let mut current = parse_url(url)?;
    let mut method = normalize_method(&options.method)?;
    let mut body = options.body.clone();
    if body.len() > 1_048_576 {
        return Err("request body exceeds 1 MiB".to_string());
    }
    let mut extra_headers = Vec::new();
    if options.headers.len() > 64 {
        return Err("too many request headers".to_string());
    }
    for (name, value) in &options.headers {
        validate_header(name, value)?;
        extra_headers.push((name.clone(), value.clone()));
    }
    let mut cookies: Vec<String> = Vec::new();
    let mut redirects = 0usize;
    loop {
        ensure_allowed(&current.destination)?;
        let stream = connect(&current, options)?;
        let mut reader = BufReader::new(stream);
        let mut request = format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: */*\r\nConnection: close\r\n",
            current.path, current.destination, options.user_agent
        );
        for (name, value) in &extra_headers {
            request.push_str(name);
            request.push_str(": ");
            request.push_str(value);
            request.push_str("\r\n");
        }
        if !cookies.is_empty() {
            request.push_str("Cookie: ");
            request.push_str(&cookies.join("; "));
            request.push_str("\r\n");
        }
        if !body.is_empty() || matches!(method.as_str(), "POST" | "PUT" | "PATCH" | "DELETE") {
            request.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        request.push_str("\r\n");
        reader
            .get_mut()
            .write_all(request.as_bytes())
            .map_err(|err| format!("request failed: {err}"))?;
        if !body.is_empty() {
            reader
                .get_mut()
                .write_all(&body)
                .map_err(|err| format!("request body failed: {err}"))?;
        }
        let _ = reader.get_mut().flush();

        let mut status_line = String::new();
        if reader
            .read_line(&mut status_line)
            .map_err(|err| format!("read status line: {err}"))?
            == 0
        {
            return Err("empty HTTP response".to_string());
        }
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|value| value.parse::<u16>().ok())
            .ok_or_else(|| "malformed HTTP status line".to_string())?;
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            let n = reader
                .read_line(&mut line)
                .map_err(|err| format!("read HTTP headers: {err}"))?;
            if n == 0 {
                return Err("malformed HTTP headers".to_string());
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
            if line.len() > 64 * 1024 {
                return Err("HTTP header line too long".to_string());
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim().to_string(), value.trim().to_string()));
            }
        }
        remember_cookies(&mut cookies, &headers);

        if is_redirect_status(status) {
            if redirects >= options.max_redirects {
                return Err(format!(
                    "exceeded the maximum of {} redirects",
                    options.max_redirects
                ));
            }
            let location = headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("location"))
                .map(|(_, value)| value.as_str())
                .ok_or_else(|| "redirect response without a Location header".to_string())?;
            let target = resolve_redirect(&current, location)?;
            if !same_origin(&current, &target) {
                return Err(format!(
                    "cross-origin redirect to {} is not followed automatically",
                    target.to_origin()
                ));
            }
            ensure_allowed(&target.destination)?;
            if status == 303 || (matches!(status, 301 | 302) && method != "GET" && method != "HEAD") {
                method = "GET".to_string();
                body.clear();
                extra_headers.retain(|(name, _)| {
                    !name.eq_ignore_ascii_case("content-type") && !name.eq_ignore_ascii_case("content-length")
                });
            }
            current = target;
            redirects += 1;
            continue;
        }

        let body_reader = ResponseBody::new(reader, &headers)?;
        return Ok(HttpResponse {
            status,
            final_url: current,
            headers,
            cookies,
            body: body_reader,
        });
    }
}

/// Fetch a response into memory, enforcing byte and character limits.
pub fn fetch_text(url: &str, options: &HttpOptions) -> Result<FetchedText, String> {
    let mut response = open(url, options)?;
    let mut bytes = Vec::new();
    let max_bytes = options.max_bytes;
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let n = response
            .body
            .read(&mut chunk)
            .map_err(|err| format!("read response: {err}"))?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > max_bytes {
            let take = max_bytes.saturating_sub(bytes.len());
            bytes.extend_from_slice(&chunk[..take]);
            truncated = true;
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    let mut body = String::from_utf8_lossy(&bytes).into_owned();
    if let Some(max_chars) = options.max_chars {
        if body.chars().count() > max_chars {
            body = body.chars().take(max_chars).collect();
            truncated = true;
        }
    }
    Ok(FetchedText {
        status: response.status,
        final_url: response.final_url,
        headers: response.headers,
        cookies: response.cookies,
        body,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_allowlist_is_shared() {
        let entries = vec!["*".to_string()];
        assert!(allowlist_allows(&entries, "github.com:443"));
        assert!(!allowlist_allows(&["github.com:443".to_string()], "example.com:443"));
        assert!(parse_url("https://example.com:443/x").is_ok());
    }

    #[test]
    fn post_follows_same_origin_redirect_with_cookie() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let read = std::io::Read::read(&mut stream, &mut buffer).expect("read");
                    if read == 0 { break; }
                    request.extend_from_slice(&buffer[..read]);
                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                        if let Some(position) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                            let length = String::from_utf8_lossy(&request[..position])
                                .lines()
                                .find_map(|line| line.strip_prefix("Content-Length: "))
                                .and_then(|value| value.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            let body_start = position + 4;
                            while request.len() < body_start + length {
                                let read = std::io::Read::read(&mut stream, &mut buffer).expect("read");
                                if read == 0 { break; }
                                request.extend_from_slice(&buffer[..read]);
                            }
                            if index == 0 {
                                assert!(String::from_utf8_lossy(&request).starts_with("POST /login "));
                                assert!(String::from_utf8_lossy(&request).contains("X-Test: yes"));
                                assert!(String::from_utf8_lossy(&request).ends_with("username=alice&password=pw"));
                                let reply = "HTTP/1.1 302 Found\r\nLocation: /dashboard\r\nSet-Cookie: sid=abc; Path=/\r\n\r\n";
                                std::io::Write::write_all(&mut stream, reply.as_bytes()).expect("reply");
                            } else {
                                assert!(String::from_utf8_lossy(&request).starts_with("GET /dashboard "));
                                assert!(String::from_utf8_lossy(&request).contains("Cookie: sid=abc"));
                                let reply = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\ndashboard";
                                std::io::Write::write_all(&mut stream, reply.as_bytes()).expect("reply");
                            }
                            break;
                        }
                    }
                }
            }
        });
        std::env::set_var("TOOLD_CHILD_ALLOW_NET", "*");
        std::env::remove_var("HARNESSOS_HTTP_PROXY");
        let options = HttpOptions {
            method: "POST".to_string(),
            headers: vec![
                ("X-Test".to_string(), "yes".to_string()),
                ("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string()),
            ],
            body: b"username=alice&password=pw".to_vec(),
            ..HttpOptions::default()
        };
        let result = fetch_text(
            &format!("http://{}/login", addr),
            &options,
        )
        .expect("fetch");
        server.join().expect("server");
        assert_eq!(result.status, 200);
        assert_eq!(result.body, "dashboard");
        assert!(result.cookies.iter().any(|cookie| cookie == "sid=abc"));
    }

    #[test]
    fn decodes_chunked_body() {
        let payload = b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
        let mut body = ResponseBody {
            reader: BufReader::new(Box::new(Cursor::new(payload.to_vec()))),
            mode: BodyMode::Chunked {
                remaining: 0,
                state: ChunkState::Size,
            },
        };
        let mut out = Vec::new();
        body.read_to_end(&mut out).unwrap();
        assert_eq!(out, b"Wikipedia");
    }
}
