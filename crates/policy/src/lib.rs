//! Policy engine for HarnessOS (deny-by-default).
//!
//! The engine is intentionally small and data-driven: a `Policy` is built from
//! `harness.toml` and every tool request goes through `evaluate`. Every decision
//! is logged by the caller (`toold` / `agentd`) with the reason string.
//!
//! Stage 5 will extend this with: per-session grants, time-limited approvals,
//! and a capability model for devices.

/// Result of a policy evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Request is allowed.
    Allow,
    /// Request is denied with a human-readable reason.
    Deny(String),
    /// Request needs explicit human approval before it may proceed.
    RequireApproval(String),
}

impl Decision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Decision::Allow)
    }
}

/// A single tool invocation request, as seen by the policy engine.
#[derive(Debug, Clone, Default)]
pub struct ToolRequest<'a> {
    /// Tool id, e.g. `fs.write`.
    pub tool: &'a str,
    /// Paths the tool asks to read.
    pub read: &'a [&'a str],
    /// Paths the tool asks to write.
    pub write: &'a [&'a str],
    /// Host:port the tool asks to contact, if any.
    pub net: Option<&'a str>,
}

/// Compiled policy loaded from `harness.toml`.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    enabled: Vec<String>,
    require_approval: Vec<String>,
    deny_paths: Vec<String>,
    allow_net: Vec<String>,
    bash_allow: Vec<String>,
}

impl Policy {
    pub fn new(
        enabled: Vec<String>,
        require_approval: Vec<String>,
        deny_paths: Vec<String>,
        allow_net: Vec<String>,
    ) -> Self {
        Self {
            enabled,
            require_approval,
            deny_paths,
            allow_net,
            bash_allow: Vec::new(),
        }
    }

    pub fn with_bash_allow(mut self, rules: Vec<String>) -> Self {
        self.bash_allow = rules;
        self
    }

    pub fn bash_allowed(&self, command: &str) -> bool {
        if self.bash_allow.is_empty() {
            return true;
        }
        self.bash_allow.iter().any(|rule| {
            if rule == "*" {
                return true;
            }
            if let Some(prefix) = rule.strip_suffix('*') {
                command.starts_with(prefix)
            } else if rule.ends_with(' ') {
                command.starts_with(rule)
            } else {
                command == rule
            }
        })
    }

    /// Evaluate a request. Deny-by-default: anything not explicitly allowed is
    /// rejected.
    pub fn evaluate(&self, req: &ToolRequest<'_>) -> Decision {
        if !self
            .enabled
            .iter()
            .any(|t| t == "*" || t == req.tool || (t == "mcp.*" && req.tool.starts_with("mcp.")))
        {
            return Decision::Deny(format!("tool '{}' is not enabled", req.tool));
        }

        for path in req.read.iter().chain(req.write.iter()) {
            if !path.starts_with('/') {
                return Decision::Deny(format!("relative path not allowed: '{path}'"));
            }
            if has_parent_dir(path) {
                return Decision::Deny(format!("path traversal not allowed: '{path}'"));
            }
            if let Some(prefix) = self.deny_paths.iter().find(|p| under(path, p)) {
                return Decision::Deny(format!("path '{path}' is under denied prefix '{prefix}'"));
            }
        }

        if let Some(host) = req.net {
            if !harnessos_net_policy::allowlist_allows(&self.allow_net, host) {
                return Decision::Deny(format!("network destination '{host}' is not allowlisted"));
            }
        }

        if self.require_approval.iter().any(|t| t == req.tool) {
            return Decision::RequireApproval(format!("tool '{}' requires approval", req.tool));
        }

        Decision::Allow
    }
}

/// True when `path` contains a `..` component.
///
/// The policy engine rejects traversal outright instead of trying to normalize:
/// canonicalization is the caller's job (and a symlink can change the answer),
/// so anything that even looks like a traversal is denied by default.
pub fn has_parent_dir(path: &str) -> bool {
    std::path::Path::new(path)
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
}

/// True when `path` equals `prefix` or is inside it.
///
/// Compares on path-component boundaries so that `/work` does not match
/// `/work-evil`. Inputs are expected to be absolute and canonicalized by the
/// caller; `..` components are rejected before evaluation.
pub fn under(path: &str, prefix: &str) -> bool {
    if path == prefix {
        return true;
    }
    let prefix = prefix.trim_end_matches('/');
    path.len() > prefix.len()
        && path.starts_with(prefix)
        && path.as_bytes().get(prefix.len()) == Some(&b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_policy() -> Policy {
        Policy::new(
            vec![
                "fs.read".into(),
                "fs.write".into(),
                "calc".into(),
                "http.fetch".into(),
            ],
            vec!["fs.write".into(), "http.fetch".into()],
            vec!["/etc".into(), "/boot".into(), "/var/lib/harness".into()],
            vec!["api.example.com:443".into()],
        )
    }

    fn request<'a>(
        tool: &'a str,
        read: &'a [&'a str],
        write: &'a [&'a str],
        net: Option<&'a str>,
    ) -> ToolRequest<'a> {
        ToolRequest {
            tool,
            read,
            write,
            net,
        }
    }

    #[test]
    fn allows_read_under_work() {
        let d = default_policy().evaluate(&request("fs.read", &["/work/a.txt"], &[], None));
        assert_eq!(d, Decision::Allow);
    }

    #[test]
    fn wildcard_opens_any_net_destination() {
        let policy = Policy::new(vec!["http.fetch".into()], vec![], vec![], vec!["*".into()]);
        let d = policy.evaluate(&request("http.fetch", &[], &[], Some("ya.ru:443")));
        assert_eq!(d, Decision::Allow);
    }

    #[test]
    fn denies_disabled_tool() {
        let d = default_policy().evaluate(&request("shell.sandbox", &[], &[], None));
        assert!(matches!(d, Decision::Deny(_)));
    }

    #[test]
    fn allows_mcp_namespace_when_wildcard_enabled() {
        let mut policy = default_policy();
        policy = Policy::new(
            policy
                .enabled
                .iter()
                .cloned()
                .chain(["mcp.*".to_string()])
                .collect(),
            policy.require_approval.clone(),
            policy.deny_paths.clone(),
            policy.allow_net.clone(),
        );
        let d = policy.evaluate(&request("mcp.echo.echo", &[], &[], None));
        assert_eq!(d, Decision::Allow);
    }

    #[test]
    fn bash_allowlist_supports_prefix_and_exact_rules() {
        let policy = default_policy().with_bash_allow(vec!["git ".into(), "ls".into()]);
        assert!(policy.bash_allowed("git status"));
        assert!(policy.bash_allowed("ls"));
        assert!(!policy.bash_allowed("rm -rf /work"));
    }

    #[test]
    fn denies_shadow_read() {
        let d = default_policy().evaluate(&request("fs.read", &["/etc/shadow"], &[], None));
        assert!(matches!(d, Decision::Deny(_)));
    }

    #[test]
    fn denies_path_traversal_into_etc() {
        let d =
            default_policy().evaluate(&request("fs.read", &["/work/../../etc/passwd"], &[], None));
        assert!(matches!(d, Decision::Deny(_)));
    }

    #[test]
    fn path_prefix_boundary_is_respected() {
        assert!(under("/work", "/work"));
        assert!(under("/work/a", "/work"));
        assert!(!under("/work-evil", "/work"));
        assert!(!under("/workers", "/work"));
    }

    #[test]
    fn requires_approval_for_write() {
        let d = default_policy().evaluate(&request("fs.write", &[], &["/work/out.txt"], None));
        assert!(matches!(d, Decision::RequireApproval(_)));
    }

    #[test]
    fn denies_unlisted_network() {
        let d = default_policy().evaluate(&request(
            "http.fetch",
            &[],
            &[],
            Some("evil.example.com:443"),
        ));
        assert!(matches!(d, Decision::Deny(_)));
    }

    #[test]
    fn allows_network_then_asks_approval() {
        let d = default_policy().evaluate(&request(
            "http.fetch",
            &[],
            &[],
            Some("api.example.com:443"),
        ));
        assert!(matches!(d, Decision::RequireApproval(_)));
    }
}
