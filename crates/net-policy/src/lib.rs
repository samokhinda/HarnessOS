//! Shared URL parsing and network allowlist semantics.
//!
//! `agentd`, `toold`, the CONNECT proxy and sandboxed network tools must agree
//! on what a destination is and whether `allow_net` permits it. Keeping that
//! logic in one std-only crate avoids the kind of wildcard mismatch that used
//! to reject every `http.fetch` request when `allow_net = ["*"]`.

/// Maximum accepted URL length for tool arguments.
pub const MAX_URL_LENGTH: usize = 2048;

/// Maximum number of same-origin redirects a network tool follows.
pub const MAX_REDIRECTS: usize = 5;

/// A parsed HTTP(S) URL with the normalized destination used by `allow_net`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    /// True for `https://`.
    pub tls: bool,
    /// Lower-cased host without brackets.
    pub host: String,
    /// Effective port (default 80/443).
    pub port: u16,
    /// Origin-form request target, including query, without fragment.
    pub path: String,
    /// `host:port` (bracketed for IPv6 literals).
    pub destination: String,
}

impl ParsedUrl {
    /// Scheme (`http` or `https`).
    pub fn scheme(&self) -> &'static str {
        if self.tls {
            "https"
        } else {
            "http"
        }
    }

    /// URL reconstructed from parsed components.
    pub fn to_url(&self) -> String {
        format!(
            "{}://{}:{}{}",
            self.scheme(),
            self.host,
            self.port,
            self.path
        )
    }

    /// Scheme, host and port without a path.
    pub fn to_origin(&self) -> String {
        format!("{}://{}:{}", self.scheme(), self.host, self.port)
    }
}

/// Parse and validate an HTTP(S) URL.
///
/// Rejects non-http(s) schemes, embedded credentials, empty hosts, invalid
/// ports, and URLs over [`MAX_URL_LENGTH`]. Fragments are not sent to servers
/// and are removed from the request target.
pub fn parse_url(input: &str) -> Result<ParsedUrl, String> {
    if input.is_empty() {
        return Err("empty URL".to_string());
    }
    if input.len() > MAX_URL_LENGTH {
        return Err(format!(
            "URL exceeds the maximum length of {MAX_URL_LENGTH}"
        ));
    }
    let (tls, rest, default_port) = if let Some(rest) = input.strip_prefix("http://") {
        (false, rest, 80u16)
    } else if let Some(rest) = input.strip_prefix("https://") {
        (true, rest, 443u16)
    } else {
        return Err("only http:// and https:// URLs are supported".to_string());
    };
    let rest = rest.split_once('#').map(|(head, _)| head).unwrap_or(rest);
    let (authority, tail) = match rest.find(['/', '?']) {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return Err("URL has no host".to_string());
    }
    if authority.contains('@') {
        return Err("credentials in URLs are not allowed".to_string());
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let Some((host, after)) = stripped.split_once(']') else {
            return Err("unterminated IPv6 host".to_string());
        };
        if host.is_empty() {
            return Err("URL has no host".to_string());
        }
        let port = if let Some(port) = after.strip_prefix(':') {
            parse_port(port)?
        } else if after.is_empty() {
            default_port
        } else {
            return Err("invalid IPv6 authority".to_string());
        };
        (host.to_ascii_lowercase(), port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        if host.is_empty() || port.is_empty() {
            return Err("URL has an invalid host:port".to_string());
        }
        (host.to_ascii_lowercase(), parse_port(port)?)
    } else {
        (authority.to_ascii_lowercase(), default_port)
    };
    if host.is_empty() {
        return Err("URL has no host".to_string());
    }
    let path = if tail.is_empty() {
        "/".to_string()
    } else if tail.starts_with('/') {
        tail.to_string()
    } else {
        format!("/{tail}")
    };
    let destination = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    Ok(ParsedUrl {
        tls,
        host,
        port,
        path,
        destination,
    })
}

fn parse_port(raw: &str) -> Result<u16, String> {
    let port: u16 = raw
        .parse()
        .map_err(|_| format!("invalid port in URL: {raw}"))?;
    if port == 0 {
        return Err("invalid port 0 in URL".to_string());
    }
    Ok(port)
}

/// Match an `allow_net` destination against its configured entries.
///
/// Exact `host:port`, and the wildcard entries `*` / `*:*`, have identical
/// meaning in agentd policy, toold and every sandboxed network tool.
pub fn allowlist_allows(entries: &[String], destination: &str) -> bool {
    entries
        .iter()
        .any(|entry| entry == "*" || entry == "*:*" || entry == destination)
}

/// Return `host:port` for a URL, using the same parser as network tools.
pub fn url_destination(input: &str) -> Result<String, String> {
    Ok(parse_url(input)?.destination)
}

/// Whether two URLs share scheme, host and port.
pub fn same_origin(a: &ParsedUrl, b: &ParsedUrl) -> bool {
    a.tls == b.tls && a.host == b.host && a.port == b.port
}

/// Whether an HTTP status is a redirect we understand.
pub fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Resolve a `Location` header against the current URL.
///
/// Supports absolute http(s) URLs, scheme-relative URLs, absolute paths and
/// relative paths. The caller still applies the same-origin policy.
pub fn resolve_redirect(base: &ParsedUrl, location: &str) -> Result<ParsedUrl, String> {
    let location = location.trim();
    if location.is_empty() {
        return Err("redirect response without a Location header".to_string());
    }
    let location = location
        .split_once('#')
        .map(|(head, _)| head)
        .unwrap_or(location);
    if location.starts_with("http://") || location.starts_with("https://") {
        return parse_url(location);
    }
    if let Some(rest) = location.strip_prefix("//") {
        return parse_url(&format!("{}://{}", base.scheme(), rest));
    }
    if location.starts_with('/') {
        return parse_url(&format!(
            "{}://{}:{}{}",
            base.scheme(),
            base.host,
            base.port,
            location
        ));
    }
    let base_path = base.path.split('?').next().unwrap_or("/");
    let dir = match base_path.rfind('/') {
        Some(index) => &base_path[..=index],
        None => "/",
    };
    parse_url(&format!(
        "{}://{}:{}{}{}",
        base.scheme(),
        base.host,
        base.port,
        dir,
        location
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes_urls() {
        let url = parse_url("https://Example.COM/a/b?x=1#frag").unwrap();
        assert!(url.tls);
        assert_eq!(url.host, "example.com");
        assert_eq!(url.port, 443);
        assert_eq!(url.path, "/a/b?x=1");
        assert_eq!(url.destination, "example.com:443");
        assert_eq!(parse_url("http://127.0.0.1:8080").unwrap().path, "/");
        assert_eq!(
            parse_url("https://[::1]/x").unwrap().destination,
            "[::1]:443"
        );
    }

    #[test]
    fn rejects_unsafe_or_invalid_urls() {
        assert!(parse_url("ftp://example.com").is_err());
        assert!(parse_url("https://user:pass@example.com").is_err());
        assert!(parse_url("https://example.com:0").is_err());
        assert!(parse_url("https:///x").is_err());
        assert!(parse_url(&format!("https://{}", "a".repeat(MAX_URL_LENGTH))).is_err());
    }

    #[test]
    fn wildcard_allowlist_matches_every_destination() {
        let wildcard = vec!["*".to_string()];
        assert!(allowlist_allows(&wildcard, "github.com:443"));
        assert!(allowlist_allows(&wildcard, "127.0.0.1:8080"));
        let star_port = vec!["*:*".to_string()];
        assert!(allowlist_allows(&star_port, "example.com:80"));
        let exact = vec!["github.com:443".to_string()];
        assert!(allowlist_allows(&exact, "github.com:443"));
        assert!(!allowlist_allows(&exact, "raw.githubusercontent.com:443"));
        assert!(!allowlist_allows(&[], "github.com:443"));
    }

    #[test]
    fn resolves_redirects() {
        let base = parse_url("https://example.com/a/b?x=1").unwrap();
        assert_eq!(resolve_redirect(&base, "/c").unwrap().path, "/c");
        assert_eq!(resolve_redirect(&base, "d").unwrap().path, "/a/d");
        assert!(same_origin(&base, &resolve_redirect(&base, "/c").unwrap()));
        assert!(!same_origin(
            &base,
            &resolve_redirect(&base, "https://other.example/c").unwrap()
        ));
        assert_eq!(
            resolve_redirect(&base, "//other.example/c").unwrap().host,
            "other.example"
        );
    }
}
