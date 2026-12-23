//! Runtime layer resolution (Stage 1 M3).
//!
//! Runtimes live under `/usr/lib/harness/runtimes/<name>/<version>` and are
//! resolved from `RuntimeRequirement { name, version? }`. An unresolved
//! runtime fails the service/tool before launch. The actual toolchain contents
//! are installed by the image build or by Stage 3 runtime packages; this module
//! owns resolution and the `harnessctl runtime status` surface.

use harnessos_agent_core::manifest::RuntimeRequirement;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct ResolvedRuntime {
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
}

pub struct RuntimeManager {
    root: PathBuf,
}

impl RuntimeManager {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn installed(&self) -> BTreeMap<String, Vec<String>> {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let Ok(names) = fs::read_dir(&self.root) else {
            return map;
        };
        for name in names.flatten() {
            if !name.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            let name_text = name.file_name().to_string_lossy().into_owned();
            let mut versions = Vec::new();
            if let Ok(versions_dir) = fs::read_dir(name.path()) {
                for version in versions_dir.flatten() {
                    if version
                        .file_type()
                        .map(|kind| kind.is_dir())
                        .unwrap_or(false)
                    {
                        versions.push(version.file_name().to_string_lossy().into_owned());
                    }
                }
            }
            versions.sort();
            map.insert(name_text, versions);
        }
        map
    }

    #[allow(dead_code)]
    pub fn resolve(&self, requirement: &RuntimeRequirement) -> Result<ResolvedRuntime, String> {
        let installed = self.installed();
        let versions = installed
            .get(&requirement.name)
            .ok_or_else(|| format!("runtime '{}' is not installed", requirement.name))?;
        let version = match &requirement.version {
            Some(wanted) if versions.iter().any(|version| version == wanted) => wanted.clone(),
            Some(wanted) => {
                return Err(format!(
                    "runtime '{}' version '{wanted}' is not installed (available: {})",
                    requirement.name,
                    versions.join(", ")
                ))
            }
            None => versions
                .last()
                .cloned()
                .ok_or_else(|| format!("runtime '{}' has no versions", requirement.name))?,
        };
        Ok(ResolvedRuntime {
            name: requirement.name.clone(),
            version: version.clone(),
            dir: self.root.join(&requirement.name).join(&version),
        })
    }

    #[allow(dead_code)]
    pub fn resolve_all(
        &self,
        requirements: &[RuntimeRequirement],
    ) -> Result<Vec<ResolvedRuntime>, String> {
        requirements.iter().map(|req| self.resolve(req)).collect()
    }

    #[allow(dead_code)]
    pub fn path_env(&self, requirements: &[RuntimeRequirement]) -> Result<String, String> {
        let resolved = self.resolve_all(requirements)?;
        let mut paths: Vec<String> = resolved
            .iter()
            .flat_map(|runtime| {
                vec![
                    runtime.dir.join("bin").to_string_lossy().into_owned(),
                    runtime.dir.to_string_lossy().into_owned(),
                ]
            })
            .collect();
        if let Ok(current) = std::env::var("PATH") {
            paths.push(current);
        }
        Ok(paths.join(":"))
    }

    pub fn status(&self) -> Value {
        let installed: BTreeMap<String, Value> = self
            .installed()
            .into_iter()
            .map(|(name, versions)| (name, json!(versions)))
            .collect();
        json!({
            "root": self.root,
            "runtimes": installed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(root: &std::path::Path) {
        fs::create_dir_all(root.join("rust/1.92.0/bin")).unwrap();
        fs::create_dir_all(root.join("c/1.0.0/bin")).unwrap();
    }

    #[test]
    fn resolves_latest_when_version_omitted() {
        let root = std::env::temp_dir().join(format!("rt-{}", std::process::id()));
        seed(&root);
        let manager = RuntimeManager::new(root.clone());
        let resolved = manager
            .resolve(&RuntimeRequirement {
                name: "rust".to_string(),
                version: None,
            })
            .unwrap();
        assert_eq!(resolved.version, "1.92.0");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_runtime_is_an_error() {
        let manager = RuntimeManager::new(std::env::temp_dir().join("rt-missing"));
        assert!(manager
            .resolve(&RuntimeRequirement {
                name: "python".to_string(),
                version: None,
            })
            .is_err());
    }
}
