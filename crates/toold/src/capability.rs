//! A4 capability seams for native tool adapters.
//!
//! A tool is a model-facing adapter; the capability owns the effect. These
//! traits keep the `toold` dispatch independent of a concrete file/search,
//! shell or job backend, so providers can be swapped without changing the
//! JSON-RPC surface.

use serde_json::Value;

pub trait FileCapability {
    fn descriptors(&self) -> Vec<Value>;
    #[allow(dead_code)]
    fn call(&self, name: &str, arguments: &Value) -> Result<String, String>;
}

pub trait ShellCapability {
    fn call(
        &self,
        arguments: &Value,
        session: &str,
        call_id: &str,
        owner_uid: Option<u32>,
    ) -> Result<String, String>;
}

pub trait JobCapability {
    fn descriptors(&self) -> Vec<Value>;
    fn call(&self, session: &str, name: &str, arguments: &Value) -> Result<String, String>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NativeFiles;

impl FileCapability for NativeFiles {
    fn descriptors(&self) -> Vec<Value> {
        crate::filetools::descriptors()
    }

    fn call(&self, name: &str, arguments: &Value) -> Result<String, String> {
        crate::filetools::handle(name, arguments)
    }
}

impl NativeFiles {
    /// Dispatch a file/schedule tool with the verified agent identity so that
    /// schedule ownership can be scoped per agent.
    /// Dispatch with the verified agent identity and optional skill allowlist
    /// from the capability token. `None` keeps the legacy "all skills" view.
    pub fn call_with_agent_skills(
        &self,
        name: &str,
        arguments: &Value,
        agent: &str,
        skills: Option<&[String]>,
    ) -> Result<String, String> {
        crate::filetools::handle_with_agent_skills(name, arguments, agent, skills)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NativeShell;

impl ShellCapability for NativeShell {
    fn call(
        &self,
        arguments: &Value,
        session: &str,
        call_id: &str,
        owner_uid: Option<u32>,
    ) -> Result<String, String> {
        crate::server::shell_call(arguments, session, call_id, owner_uid)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NativeJobs;

impl JobCapability for NativeJobs {
    fn descriptors(&self) -> Vec<Value> {
        crate::jobs::descriptors()
    }

    fn call(&self, session: &str, name: &str, arguments: &Value) -> Result<String, String> {
        crate::jobs::handle(session, name, arguments)
    }
}

/// Concrete adapters used by the current image. Swapping a provider means
/// replacing these fields, not rewriting the tool dispatcher.
#[derive(Debug, Default, Clone, Copy)]
pub struct ToolCapabilities<
    F: FileCapability = NativeFiles,
    S: ShellCapability = NativeShell,
    J: JobCapability = NativeJobs,
> {
    pub files: F,
    pub shell: S,
    pub jobs: J,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_provider_can_be_swapped_without_touching_dispatch() {
        struct MockFiles;
        impl FileCapability for MockFiles {
            fn descriptors(&self) -> Vec<Value> {
                vec![serde_json::json!({"name": "mock.read"})]
            }
            fn call(&self, _name: &str, _arguments: &Value) -> Result<String, String> {
                Ok("mock".to_string())
            }
        }
        let caps: ToolCapabilities<MockFiles, NativeShell, NativeJobs> = ToolCapabilities {
            files: MockFiles,
            shell: NativeShell,
            jobs: NativeJobs,
        };
        assert_eq!(caps.files.call("mock.read", &Value::Null).unwrap(), "mock");
        assert_eq!(caps.files.descriptors()[0]["name"], "mock.read");
    }

    #[test]
    fn native_adapters_expose_the_expected_surface() {
        let files = NativeFiles;
        let descriptors = files.descriptors();
        let names: Vec<&str> = descriptors
            .iter()
            .filter_map(|descriptor| descriptor["name"].as_str())
            .collect();
        assert!(names.contains(&"glob"));
        assert!(names.contains(&"grep"));

        let jobs = NativeJobs;
        let job_names: Vec<String> = jobs
            .descriptors()
            .iter()
            .filter_map(|descriptor| descriptor["name"].as_str().map(ToString::to_string))
            .collect();
        assert!(job_names.iter().any(|name| name == "job_output"));
    }
}
