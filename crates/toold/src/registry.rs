//! Tool registry: system layer (`/usr/lib/harness/tools`) and user layer
//! (`/var/lib/harness/tools`). User tools override system tools by name.
//!
//! Installed packages are `.tool` archives (gzip tar) extracted into the user
//! layer; installation verifies archive paths and the manifest before the
//! staging directory is renamed into place.

use crate::manifest::ToolManifest;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct InstalledTool {
    pub manifest: ToolManifest,
    pub dir: PathBuf,
    pub system: bool,
}

impl InstalledTool {
    pub fn exec(&self) -> PathBuf {
        self.manifest.exec_in(&self.dir)
    }
}

#[derive(Debug, Clone)]
pub struct Registry {
    pub system_dir: PathBuf,
    pub user_dir: PathBuf,
}

impl Registry {
    pub fn new(system_dir: PathBuf, user_dir: PathBuf) -> Self {
        Self {
            system_dir,
            user_dir,
        }
    }

    pub fn list(&self) -> Result<Vec<InstalledTool>, String> {
        let mut tools: BTreeMap<String, InstalledTool> = BTreeMap::new();
        for (dir, system) in [(&self.system_dir, true), (&self.user_dir, false)] {
            for tool in scan(dir, system)? {
                tools.insert(tool.manifest.name.clone(), tool);
            }
        }
        Ok(tools.into_values().collect())
    }

    pub fn find(&self, name: &str) -> Result<Option<InstalledTool>, String> {
        Ok(self
            .list()?
            .into_iter()
            .find(|tool| tool.manifest.name == name))
    }

    pub fn install(&self, package: &Path) -> Result<InstalledTool, String> {
        if !package.is_file() {
            return Err(format!("package not found: {}", package.display()));
        }
        for entry in list_package(package)? {
            if entry.starts_with('/') || entry.split('/').any(|component| component == "..") {
                return Err(format!("package contains an unsafe path: {entry}"));
            }
        }

        std::fs::create_dir_all(&self.user_dir)
            .map_err(|err| format!("cannot create {}: {err}", self.user_dir.display()))?;
        let staging = self.user_dir.join(format!(".staging-{}", unique_suffix()));
        if let Err(err) = std::fs::create_dir_all(&staging) {
            return Err(format!(
                "cannot create staging {}: {err}",
                staging.display()
            ));
        }

        let extract = Command::new("tar")
            .arg("-xzf")
            .arg(package)
            .arg("-C")
            .arg(&staging)
            .status();
        let status = match extract {
            Ok(status) if status.success() => status,
            Ok(status) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(format!("tar extraction failed with {status}"));
            }
            Err(err) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(format!("cannot run tar: {err}"));
            }
        };
        let _ = status;

        let result = self.finish_install(&staging);
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result
    }

    fn finish_install(&self, staging: &Path) -> Result<InstalledTool, String> {
        let manifest = ToolManifest::load(&staging.join("tool.toml"))?;
        let filename = manifest
            .exec
            .file_name()
            .ok_or_else(|| "manifest exec has no file name".to_string())?;
        let packaged_exec = staging.join(filename);
        if !packaged_exec.is_file() {
            return Err(format!(
                "package has no executable '{}'",
                filename.to_string_lossy()
            ));
        }

        let dest = self.user_dir.join(&manifest.name);
        if dest.exists() {
            return Err(format!(
                "tool '{}' is already installed; remove it first",
                manifest.name
            ));
        }
        std::fs::rename(staging, &dest)
            .map_err(|err| format!("cannot install into {}: {err}", dest.display()))?;

        Ok(InstalledTool {
            manifest,
            dir: dest,
            system: false,
        })
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        if name.contains('/') || name.contains("..") {
            return Err(format!("invalid tool name: {name}"));
        }
        let dir = self.user_dir.join(name);
        if !dir.is_dir() {
            if self.system_dir.join(name).is_dir() {
                return Err(format!(
                    "tool '{name}' is a system tool; remove it by rebuilding the image"
                ));
            }
            return Err(format!("tool '{name}' is not installed"));
        }
        std::fs::remove_dir_all(&dir)
            .map_err(|err| format!("cannot remove {}: {err}", dir.display()))
    }
}

fn scan(dir: &Path, system: bool) -> Result<Vec<InstalledTool>, String> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries =
        std::fs::read_dir(dir).map_err(|err| format!("cannot read {}: {err}", dir.display()))?;
    let mut tools = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| format!("read_dir failed: {err}"))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("tool.toml");
        if !manifest_path.is_file() {
            continue;
        }
        match ToolManifest::load(&manifest_path) {
            Ok(manifest) => tools.push(InstalledTool {
                manifest,
                dir: path,
                system,
            }),
            Err(err) => eprintln!("toold: skipping {}: {err}", path.display()),
        }
    }
    Ok(tools)
}

fn list_package(package: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("tar")
        .arg("-tzf")
        .arg(package)
        .output()
        .map_err(|err| format!("cannot list package: {err}"))?;
    if !output.status.success() {
        return Err("package is not a readable gzip tar archive".to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect())
}

fn unique_suffix() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "harnessos-{prefix}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn write_tool(dir: &Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join("tool.toml"),
            format!(
                "name = \"{name}\"\nversion = \"0.1.0\"\ndescription = \"test tool\"\nexec = \"/usr/lib/harness/tools/{name}/{name}\"\ntransport = \"stdio\"\n\n[permissions]\nread = []\nwrite = []\nnet = false\n\n[limits]\nmem_mb = 32\ncpu_ms = 1000\npids = 2\nfsize_mb = 1\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join(name), b"#!/bin/sh\n").unwrap();
    }

    #[test]
    fn user_layer_overrides_system_layer() {
        let root = temp_dir("registry");
        let system = root.join("system");
        let user = root.join("user");
        write_tool(&system.join("calc"), "calc");
        write_tool(&user.join("calc"), "calc");
        write_tool(&system.join("fs.read"), "fs.read");

        let registry = Registry::new(system, user);
        let tools = registry.list().unwrap();
        assert_eq!(tools.len(), 2);
        let calc = tools
            .iter()
            .find(|tool| tool.manifest.name == "calc")
            .unwrap();
        assert!(!calc.system);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn user_layer_is_rescanned_without_restart() {
        let root = temp_dir("registry-dynamic");
        let system = root.join("system");
        let user = root.join("user");
        let registry = Registry::new(system, user.clone());
        assert!(registry.list().unwrap().is_empty());
        write_tool(&user.join("late"), "late");
        let tools = registry.list().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].manifest.name, "late");
        registry.remove("late").unwrap();
        assert!(registry.list().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removes_only_user_tools() {
        let root = temp_dir("registry-remove");
        let system = root.join("system");
        let user = root.join("user");
        write_tool(&system.join("calc"), "calc");
        let registry = Registry::new(system, user);
        assert!(registry.remove("calc").is_err());
        assert!(registry.remove("missing").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
