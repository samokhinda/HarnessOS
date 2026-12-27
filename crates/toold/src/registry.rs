//! Tool registry: system layer (`/usr/lib/harness/tools`) and user layer
//! (`/var/lib/harness/tools`). User tools override system tools by name.
//!
//! Installed packages are `.tool` archives (gzip tar) extracted into the user
//! layer; installation verifies archive paths and the manifest before the
//! staging directory is renamed into place.

use crate::manifest::ToolManifest;
use harnessos_packages::{verify_package, PackageKind, TrustStore, VerifiedPackage};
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
        self.install_with_trust(package, &TrustStore::default_store())
    }

    pub fn install_with_trust(
        &self,
        package: &Path,
        trust: &TrustStore,
    ) -> Result<InstalledTool, String> {
        self.install_inner(package, trust, false)
    }

    pub fn update(&self, package: &Path) -> Result<InstalledTool, String> {
        self.update_with_trust(package, &TrustStore::default_store())
    }

    pub fn update_with_trust(
        &self,
        package: &Path,
        trust: &TrustStore,
    ) -> Result<InstalledTool, String> {
        self.install_inner(package, trust, true)
    }

    fn install_inner(
        &self,
        package: &Path,
        trust: &TrustStore,
        update: bool,
    ) -> Result<InstalledTool, String> {
        if !package.is_file() {
            return Err(format!("package not found: {}", package.display()));
        }
        // Verify the detached `.tool.sig` BEFORE touching the archive contents
        // or the user layer. A missing/tampered/revoked package never extracts.
        let verified = verify_package(PackageKind::Tool, package, trust)
            .map_err(|err| format!("tool package verify: {err}"))?;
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

        let result = self.finish_install(&staging, &verified, update);
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result
    }

    fn finish_install(
        &self,
        staging: &Path,
        verified: &VerifiedPackage,
        update: bool,
    ) -> Result<InstalledTool, String> {
        reject_escaping_symlinks(staging)?;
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
        let mut metadata = verified.to_json();
        metadata["name"] = serde_json::json!(manifest.name);
        metadata["version"] = serde_json::json!(manifest.version);
        std::fs::write(
            staging.join(".package.json"),
            serde_json::to_vec_pretty(&metadata).map_err(|err| err.to_string())?,
        )
        .map_err(|err| format!("write package metadata: {err}"))?;

        let dest = self.user_dir.join(&manifest.name);
        let mut backup: Option<PathBuf> = None;
        if dest.exists() {
            if !update {
                return Err(format!(
                    "tool '{}' is already installed; use toold update",
                    manifest.name
                ));
            }
            let backup_dir =
                self.user_dir
                    .join(format!(".backup-{}-{}", manifest.name, unique_suffix()));
            std::fs::rename(&dest, &backup_dir)
                .map_err(|err| format!("cannot backup {}: {err}", dest.display()))?;
            backup = Some(backup_dir);
        }
        if let Err(err) = std::fs::rename(staging, &dest) {
            if let Some(backup_dir) = backup.clone() {
                let _ = std::fs::rename(&backup_dir, &dest);
            }
            return Err(format!("cannot install into {}: {err}", dest.display()));
        }

        Ok(InstalledTool {
            manifest,
            dir: dest,
            system: false,
        })
    }

    /// Roll back the newest verified update of a user tool.
    pub fn rollback(&self, name: &str) -> Result<InstalledTool, String> {
        if name.contains('/') || name.contains("..") {
            return Err(format!("invalid tool name: {name}"));
        }
        let prefix = format!(".backup-{name}-");
        let mut backups: Vec<PathBuf> = std::fs::read_dir(&self.user_dir)
            .map_err(|err| format!("cannot read {}: {err}", self.user_dir.display()))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(|value| value.starts_with(&prefix))
                    .unwrap_or(false)
            })
            .collect();
        backups.sort();
        let backup = backups
            .pop()
            .ok_or_else(|| format!("tool '{name}' has no previous version"))?;
        let dest = self.user_dir.join(name);
        let current = self
            .user_dir
            .join(format!(".rolled-{}-{}", name, unique_suffix()));
        if dest.exists() {
            std::fs::rename(&dest, &current)
                .map_err(|err| format!("cannot move current tool: {err}"))?;
        }
        if let Err(err) = std::fs::rename(&backup, &dest) {
            let _ = std::fs::rename(&current, &dest);
            return Err(format!("cannot restore previous tool: {err}"));
        }
        if current.exists() {
            let _ = std::fs::remove_dir_all(&current);
        }
        self.find(name)?
            .ok_or_else(|| format!("tool '{name}' is not installed after rollback"))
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
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.starts_with('.'))
            .unwrap_or(false)
        {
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

fn reject_escaping_symlinks(root: &Path) -> Result<(), String> {
    fn walk(root: &Path, dir: &Path) -> Result<(), String> {
        for entry in std::fs::read_dir(dir).map_err(|err| format!("read staging: {err}"))? {
            let entry = entry.map_err(|err| format!("read staging entry: {err}"))?;
            let path = entry.path();
            let file_type = entry.file_type().map_err(|err| err.to_string())?;
            if file_type.is_dir() {
                walk(root, &path)?;
            } else if file_type.is_symlink() {
                let target = std::fs::read_link(&path).map_err(|err| err.to_string())?;
                if target.is_absolute() {
                    return Err(format!(
                        "package contains absolute symlink: {}",
                        path.display()
                    ));
                }
                let depth = path
                    .strip_prefix(root)
                    .map(|relative| relative.components().count())
                    .unwrap_or(0);
                let mut up = 0usize;
                for component in target.components() {
                    match component {
                        std::path::Component::ParentDir => up += 1,
                        std::path::Component::Normal(_) => {
                            if up == 0 {
                                // escapes from the tool's own directory are
                                // checked against the whole staging tree.
                            }
                        }
                        _ => {}
                    }
                }
                if up > depth {
                    return Err(format!(
                        "package symlink escapes the package root: {}",
                        path.display()
                    ));
                }
            }
        }
        Ok(())
    }
    walk(root, root)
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
    use harnessos_packages::sign_package;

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

    fn tool_archive(root: &Path, name: &str, version: &str, marker: &str) -> PathBuf {
        let staging = root.join(format!("staging-{name}-{version}-{marker}"));
        write_tool(&staging, name);
        std::fs::write(
            staging.join("tool.toml"),
            format!(
                "name = \"{name}\"\nversion = \"{version}\"\ndescription = \"test tool\"\nexec = \"/usr/lib/harness/tools/{name}/{name}\"\ntransport = \"stdio\"\n\n[permissions]\nread = []\nwrite = []\nnet = false\n\n[limits]\nmem_mb = 32\ncpu_ms = 1000\npids = 2\nfsize_mb = 1\n"
            ),
        )
        .unwrap();
        std::fs::write(staging.join(name), format!("#!/bin/sh\n# {marker}\n")).unwrap();
        let archive = root.join(format!("{name}-{version}-{marker}.tool"));
        let status = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&staging)
            .arg(".")
            .status()
            .unwrap();
        assert!(status.success());
        archive
    }

    fn trust_for(root: &Path, key_id: &str, seed: &[u8; 32]) -> TrustStore {
        let trust = TrustStore::new(root.join("trust"));
        std::fs::create_dir_all(trust.root()).unwrap();
        std::fs::write(
            trust.key_path(key_id),
            harnessos_packages::hex_lower(&harnessos_packages::public_key_from_seed(seed)),
        )
        .unwrap();
        trust
    }

    #[test]
    fn signed_install_update_and_rollback() {
        let root = temp_dir("registry-signed");
        let user = root.join("user");
        let registry = Registry::new(root.join("system"), user.clone());
        let seed = [3u8; 32];
        let trust = trust_for(&root, "tool", &seed);

        let v1 = tool_archive(&root, "demo", "1.0.0", "v1");
        let unsigned = registry.install_with_trust(&v1, &trust);
        assert!(unsigned.is_err(), "unsigned .tool must be rejected");
        assert!(!user.join("demo").exists());

        sign_package(PackageKind::Tool, &v1, "tool", &seed).unwrap();
        let installed = registry.install_with_trust(&v1, &trust).unwrap();
        assert_eq!(installed.manifest.version, "1.0.0");
        assert!(user.join("demo/.package.json").is_file());

        // Tampered archive is rejected and leaves the installed tool intact.
        let v2 = tool_archive(&root, "demo", "2.0.0", "v2");
        sign_package(PackageKind::Tool, &v2, "tool", &seed).unwrap();
        std::fs::write(&v2, b"tampered").unwrap();
        assert!(registry.update_with_trust(&v2, &trust).is_err());
        assert_eq!(
            registry.find("demo").unwrap().unwrap().manifest.version,
            "1.0.0"
        );

        let v2 = tool_archive(&root, "demo", "2.0.0", "v2");
        sign_package(PackageKind::Tool, &v2, "tool", &seed).unwrap();
        let updated = registry.update_with_trust(&v2, &trust).unwrap();
        assert_eq!(updated.manifest.version, "2.0.0");
        let rolled = registry.rollback("demo").unwrap();
        assert_eq!(rolled.manifest.version, "1.0.0");
        assert!(std::fs::read_to_string(user.join("demo/demo"))
            .unwrap()
            .contains("v1"));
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
