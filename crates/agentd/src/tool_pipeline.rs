//! A2 tool execution pipeline.
//!
//! The pipeline owns the ordered pre-execution decisions that used to be
//! scattered through the ReAct loop:
//!
//! 1. `ToolStep` admission + JSON Schema validation;
//! 2. deny-by-default policy (paths/network/enabled);
//! 3. approval request classification.
//!
//! Execution, observation, approvals and presentation remain owned by the
//! agent loop; this module is the single contract those stages call.

use harnessos_policy::{Decision, Policy, ToolRequest};
use harnessos_toolhub::{codes, ToolError, ToolResult, ToolStep};
use serde_json::Value;

/// One admitted call after pre-execution checks.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedToolCall {
    pub name: String,
    pub arguments: Value,
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub net: Option<String>,
}

/// Result of the pre-execution pipeline.
#[derive(Debug, Clone, PartialEq)]
pub enum PipelineDecision {
    /// The call may execute.
    Allow(PreparedToolCall),
    /// The call is refused; the error carries a stable domain code.
    Deny(ToolError),
    /// The call needs the console/root approval principal.
    RequireApproval {
        call: PreparedToolCall,
        question: String,
    },
}

/// Pre/post tool pipeline for one model step.
pub struct ToolPipeline<'a> {
    step: &'a ToolStep,
    policy: &'a Policy,
}

impl<'a> ToolPipeline<'a> {
    pub fn new(step: &'a ToolStep, policy: &'a Policy) -> Self {
        Self { step, policy }
    }

    /// Run admission, schema validation and policy. This is the only place
    /// that decides whether a model call may reach the tool body.
    pub fn prepare(&self, name: &str, arguments: &Value) -> PipelineDecision {
        if let Err(error) = self.step.validate(name, arguments) {
            return PipelineDecision::Deny(error);
        }
        if name == "bash" {
            let command = arguments
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !self.policy.bash_allowed(command) {
                return PipelineDecision::Deny(ToolError::new(
                    codes::POLICY_DENIED,
                    format!("bash command is not allowlisted: {command}"),
                ));
            }
        }
        let external = self.step.external(name);
        let (read, write, net) = if let Some(tool) = external {
            (tool.read.clone(), tool.write.clone(), None)
        } else {
            policy_targets(name, arguments)
        };
        let read_refs: Vec<&str> = read.iter().map(String::as_str).collect();
        let write_refs: Vec<&str> = write.iter().map(String::as_str).collect();
        let decision = {
            let request = ToolRequest {
                tool: name,
                read: &read_refs,
                write: &write_refs,
                net: net.as_deref(),
            };
            self.policy.evaluate(&request)
        };
        let call = PreparedToolCall {
            name: name.to_string(),
            arguments: arguments.clone(),
            read,
            write,
            net,
        };
        let external_approval = external.map(|tool| tool.requires_approval).unwrap_or(false);
        let catalog_approval = self.step.requires_approval(name);
        match decision {
            Decision::Deny(reason) => {
                PipelineDecision::Deny(ToolError::new(error_code_for_denial(&reason), reason))
            }
            _ if external_approval => PipelineDecision::RequireApproval {
                call,
                question: format!("Allow external MCP tool '{name}'?"),
            },
            _ if catalog_approval => PipelineDecision::RequireApproval {
                call,
                question: format!("Allow tool '{name}'?"),
            },
            Decision::Allow => PipelineDecision::Allow(call),
            Decision::RequireApproval(question) => {
                PipelineDecision::RequireApproval { call, question }
            }
        }
    }

    /// Run a prepared call through a timing/finalize wrapper. The executor
    /// owns sandbox/approval; this wrapper owns duration and normalization.
    pub fn execute<F>(&self, call: &PreparedToolCall, execute: F) -> ToolResult
    where
        F: FnOnce(&PreparedToolCall) -> Result<String, String>,
    {
        let started = std::time::Instant::now();
        let result = self.finish(execute(call));
        let mut result = result;
        result.meta = Some(serde_json::json!({
            "duration_ms": started.elapsed().as_millis() as u64,
            "tool": call.name,
        }));
        result
    }

    /// Normalize an execution result into the shared result envelope.
    pub fn finish(&self, result: Result<String, String>) -> ToolResult {
        match result {
            Ok(text) => ToolResult::text(text),
            Err(error) => {
                ToolResult::failure(ToolError::new(codes::TOOL_UNAVAILABLE, error).retryable(true))
            }
        }
    }
}

fn error_code_for_denial(reason: &str) -> &'static str {
    if reason.contains("network") {
        codes::NET_HOST_DENIED
    } else if reason.contains("path") {
        codes::PATH_DENIED
    } else if reason.contains("not enabled") {
        codes::TOOL_DISABLED
    } else {
        codes::PATH_DENIED
    }
}

/// Extract the capability request from a tool call so policy can apply
/// `deny_paths`, write prefixes and network allowlists.
pub(crate) fn policy_targets(
    name: &str,
    arguments: &Value,
) -> (Vec<String>, Vec<String>, Option<String>) {
    let mut read = Vec::new();
    let mut write = Vec::new();
    let mut net = None;

    if let Some(path) = arguments.get("path").and_then(Value::as_str) {
        if name == "fs.read" || name == "fs.list" || name == "pkg.install" {
            read.push(path.to_string());
        } else if matches!(
            name,
            "fs.write" | "fs.edit" | "fs.mkdir" | "fs.delete" | "http.download" | "git.fetch"
        ) {
            write.push(path.to_string());
        }
    }
    if name == "app.pack" {
        if let Some(out) = arguments.get("out").and_then(Value::as_str) {
            write.push(out.to_string());
        }
        if let Some(rootfs) = arguments.get("rootfs").and_then(Value::as_str) {
            read.push(rootfs.to_string());
        }
    }
    if name == "fs.move" {
        if let Some(from) = arguments.get("from").and_then(Value::as_str) {
            write.push(from.to_string());
        }
        if let Some(to) = arguments.get("to").and_then(Value::as_str) {
            write.push(to.to_string());
        }
    }
    if name == "apply_patch" {
        if let Some(operations) = arguments.get("operations").and_then(Value::as_array) {
            for operation in operations {
                for key in ["path", "from", "to"] {
                    if let Some(path) = operation.get(key).and_then(Value::as_str) {
                        write.push(path.to_string());
                    }
                }
            }
        }
    }

    for (key, is_read) in [("read", true), ("write", false)] {
        if let Some(items) = arguments.get(key).and_then(Value::as_array) {
            for item in items {
                if let Some(path) = item.as_str() {
                    if is_read {
                        read.push(path.to_string());
                    } else {
                        write.push(path.to_string());
                    }
                }
            }
        } else if let Some(path) = arguments.get(key).and_then(Value::as_str) {
            if is_read {
                read.push(path.to_string());
            } else {
                write.push(path.to_string());
            }
        }
    }

    if let Some(url) = arguments.get("url").and_then(Value::as_str) {
        net = Some(host_port(url));
    }
    if let Some(host) = arguments.get("host").and_then(Value::as_str) {
        net = Some(host.to_string());
    }

    (read, write, net)
}

fn host_port(url: &str) -> String {
    harnessos_net_policy::url_destination(url).unwrap_or_else(|_| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnessos_toolhub::ToolRegistry;
    use serde_json::json;

    fn pipeline(step: ToolStep, policy: Policy) -> ToolPipeline<'static> {
        // Leak test-only values so the borrowed pipeline can be returned.
        let step = Box::leak(Box::new(step));
        let policy = Box::leak(Box::new(policy));
        ToolPipeline::new(step, policy)
    }

    fn policy() -> Policy {
        Policy::new(
            vec!["calc".into(), "fs.write".into(), "http.fetch".into()],
            vec!["fs.write".into(), "http.fetch".into()],
            vec!["/etc".into()],
            vec!["api.example.com:443".into()],
        )
    }

    #[test]
    fn denies_bash_outside_allowlist() {
        let mut policy = policy();
        policy = policy.with_bash_allow(vec!["git ".into()]);
        let step = ToolRegistry::new(["bash".to_string()]).snapshot();
        let pipeline = pipeline(step, policy);
        match pipeline.prepare("bash", &json!({"command": "rm -rf /work"})) {
            PipelineDecision::Deny(error) => assert_eq!(error.code, codes::POLICY_DENIED),
            other => panic!("expected deny, got {other:?}"),
        }
    }

    #[test]
    fn allows_a_valid_calc() {
        let step = ToolRegistry::new(["calc".to_string()]).snapshot();
        let pipeline = pipeline(step, policy());
        match pipeline.prepare("calc", &json!({"expression": "2+2"})) {
            PipelineDecision::Allow(call) => assert_eq!(call.name, "calc"),
            other => panic!("expected allow, got {other:?}"),
        }
    }

    #[test]
    fn denies_unknown_step_tool_with_stable_code() {
        let step = ToolRegistry::new(["calc".to_string()]).snapshot();
        let pipeline = pipeline(step, policy());
        match pipeline.prepare("fs.write", &json!({"path": "/work/a", "content": "x"})) {
            PipelineDecision::Deny(error) => assert_eq!(error.code, codes::UNKNOWN_TOOL),
            other => panic!("expected deny, got {other:?}"),
        }
    }

    #[test]
    fn catalog_approval_flag_gates_builtin_tool_without_config_list() {
        let step = ToolRegistry::new(["storage.cleanup".to_string()]).snapshot();
        // Empty require_approval list: the catalog flag alone must gate it.
        let policy = Policy::new(vec!["storage.cleanup".to_string()], vec![], vec![], vec![]);
        let pipeline = pipeline(step, policy);
        match pipeline.prepare("storage.cleanup", &json!({})) {
            PipelineDecision::RequireApproval { call, .. } => {
                assert_eq!(call.name, "storage.cleanup")
            }
            other => panic!("expected catalog approval, got {other:?}"),
        }
    }

    #[test]
    fn asks_approval_for_write() {
        let step = ToolRegistry::new(["fs.write".to_string()]).snapshot();
        let pipeline = pipeline(step, policy());
        match pipeline.prepare("fs.write", &json!({"path": "/work/a", "content": "x"})) {
            PipelineDecision::RequireApproval { call, .. } => {
                assert_eq!(call.write, vec!["/work/a"])
            }
            other => panic!("expected approval, got {other:?}"),
        }
    }

    #[test]
    fn denies_network_outside_allowlist() {
        let step = ToolRegistry::new(["http.fetch".to_string()]).snapshot();
        let pipeline = pipeline(step, policy());
        match pipeline.prepare("http.fetch", &json!({"url": "https://evil.example/x"})) {
            PipelineDecision::Deny(error) => assert_eq!(error.code, codes::NET_HOST_DENIED),
            other => panic!("expected deny, got {other:?}"),
        }
    }

    #[test]
    fn external_mcp_requires_approval_and_uses_manifest_permissions() {
        let step = ToolStep::from_names([] as [String; 0]).with_external([json!({
            "name": "mcp.echo.echo",
            "description": "echo",
            "inputSchema": {"type":"object","properties":{"text":{"type":"string"}},"required":["text"]},
            "permissions": {"read": [], "write": [], "net": false},
            "requires_approval": true
        })]);
        let policy = Policy::new(vec!["mcp.echo.echo".into()], vec![], vec![], vec![]);
        let pipeline = pipeline(step, policy);
        match pipeline.prepare("mcp.echo.echo", &json!({"text":"hi"})) {
            PipelineDecision::RequireApproval { call, .. } => {
                assert_eq!(call.name, "mcp.echo.echo")
            }
            other => panic!("expected MCP approval, got {other:?}"),
        }
    }

    #[test]
    fn execute_wrapper_records_duration_and_normalizes() {
        let step = ToolRegistry::new(["calc".to_string()]).snapshot();
        let pipeline = pipeline(step, policy());
        let call = PreparedToolCall {
            name: "calc".to_string(),
            arguments: json!({"expression":"2+2"}),
            read: vec![],
            write: vec![],
            net: None,
        };
        let result = pipeline.execute(&call, |_| Ok("4".to_string()));
        assert!(!result.is_error);
        assert!(result.meta.expect("meta")["duration_ms"].is_number());
    }

    #[test]
    fn finish_preserves_structured_failure() {
        let step = ToolRegistry::new(["calc".to_string()]).snapshot();
        let pipeline = pipeline(step, policy());
        let result = pipeline.finish(Err("timeout".into()));
        assert!(result.is_error);
        assert_eq!(result.error.expect("error").code, codes::TOOL_UNAVAILABLE);
    }
}
