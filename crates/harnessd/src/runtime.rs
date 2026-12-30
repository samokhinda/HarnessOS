//! Runtime layer resolution (Stage 1 M3).
//!
//! Runtimes are resolved from `RuntimeRequirement { name, version? }` against
//! the system layer `/usr/lib/harness/runtimes` and the verified user layer
//! `/var/lib/harness/runtimes`; the latter is populated by signed runtime
//! packages (Stage 3). An unresolved runtime fails the service/tool before
//! launch. This module owns resolution, verification-gated install/update/
//! rollback and the `harnessctl runtime status` surface.

use harnessos_agent_core::manifest::RuntimeRequirement;
use harnessos_packages::{verify_package, PackageKind, TrustStore, VerifiedPackage, VersionReq};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct ResolvedRuntime {
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
}

pub struct RuntimeManager {
    root: PathBuf,
    system_root: PathBuf,
}

impl RuntimeManager {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            system_root: PathBuf::from("/usr/lib/harness/runtimes"),
        }
    }

    fn installed_from(root: &Path) -> BTreeMap<String, Vec<String>> {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let Ok(names) = fs::read_dir(root) else {
            return map;
        };
        for name in names.flatten() {
            if !name.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            let name_text = name.file_name().to_string_lossy().into_owned();
            if name_text.starts_with('.') {
                continue;
            }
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

    pub fn installed(&self) -> BTreeMap<String, Vec<String>> {
        let mut map = Self::installed_from(&self.system_root);
        for (name, versions) in Self::installed_from(&self.root) {
            let entry = map.entry(name).or_default();
            entry.extend(versions);
            entry.sort();
            entry.dedup();
        }
        map
    }

    /// Install a signed runtime archive (`runtime.json` + detached `.sig`).
    /// Verification happens before extraction; the staging tree is renamed
    /// into `<root>/<name>/<version>` only after every check passes.
    pub fn install_package(&mut self, path: &Path) -> Result<Value, String> {
        self.install_with_trust(path, &TrustStore::default_store())
    }

    pub fn install_with_trust(&mut self, path: &Path, trust: &TrustStore) -> Result<Value, String> {
        let verified = verify_package(PackageKind::Runtime, path, trust)
            .map_err(|err| format!("runtime package verify: {err}"))?;
        let entries = list_archive(path)?;
        for entry in &entries {
            if entry.starts_with('/') || entry.split('/').any(|part| part == "..") {
                return Err(format!("runtime package contains unsafe path: {entry}"));
            }
        }
        fs::create_dir_all(&self.root)
            .map_err(|err| format!("create runtime root {}: {err}", self.root.display()))?;
        let staging = self
            .root
            .join(format!(".staging-runtime-{}", unique_nanos()));
        if let Err(err) = fs::create_dir_all(&staging) {
            return Err(format!("create runtime staging: {err}"));
        }
        let extract_flag = if is_gzip(path) { "-xzf" } else { "-xf" };
        let extract = Command::new("tar")
            .arg(extract_flag)
            .arg(path)
            .arg("-C")
            .arg(&staging)
            .status();
        match extract {
            Ok(status) if status.success() => {}
            Ok(status) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(format!("runtime archive extraction failed with {status}"));
            }
            Err(err) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(format!("cannot run tar: {err}"));
            }
        }
        let result = self.finish_install(&staging, &verified);
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        result
    }

    fn finish_install(&self, staging: &Path, verified: &VerifiedPackage) -> Result<Value, String> {
        reject_escaping_symlinks(staging)?;
        let metadata_path = staging.join("runtime.json");
        let metadata: Value = serde_json::from_slice(
            &fs::read(&metadata_path)
                .map_err(|err| format!("runtime package has no runtime.json: {err}"))?,
        )
        .map_err(|err| format!("parse runtime.json: {err}"))?;
        let name = metadata
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "runtime.json missing name".to_string())?
            .to_string();
        let version = metadata
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| "runtime.json missing version".to_string())?
            .to_string();
        validate_runtime_part("name", &name)?;
        validate_runtime_part("version", &version)?;

        let mut package = verified.to_json();
        package["name"] = json!(&name);
        package["version"] = json!(&version);
        package["runtime"] = metadata;
        fs::write(
            staging.join(".package.json"),
            serde_json::to_vec_pretty(&package).map_err(|err| err.to_string())?,
        )
        .map_err(|err| format!("write runtime metadata: {err}"))?;

        let dest = self.root.join(&name).join(&version);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        let mut backup = None;
        if dest.exists() {
            let history = self.root.join(".history").join(&name);
            fs::create_dir_all(&history).map_err(|err| format!("create runtime history: {err}"))?;
            let backup_dir = history.join(format!("{version}-{}", unique_nanos()));
            fs::rename(&dest, &backup_dir)
                .map_err(|err| format!("backup existing runtime: {err}"))?;
            backup = Some(backup_dir);
        }
        if let Err(err) = fs::rename(staging, &dest) {
            if let Some(backup_dir) = backup {
                let _ = fs::rename(&backup_dir, &dest);
            }
            return Err(format!("install runtime into {}: {err}", dest.display()));
        }
        Ok(json!({
            "kind": "runtime",
            "name": name,
            "version": version,
            "digest": verified.digest,
            "key_id": verified.key_id,
            "path": dest.to_string_lossy(),
            "installed": true,
        }))
    }

    pub fn remove(&mut self, name: &str, version: Option<&str>) -> Result<Value, String> {
        validate_runtime_part("name", name)?;
        let versions = self
            .installed()
            .get(name)
            .cloned()
            .ok_or_else(|| format!("runtime '{name}' is not installed"))?;
        let version = match version {
            Some(value) => {
                validate_runtime_part("version", value)?;
                value.to_string()
            }
            None => versions
                .last()
                .cloned()
                .ok_or_else(|| format!("runtime '{name}' has no versions"))?,
        };
        let dir = self.root.join(name).join(&version);
        if !dir.is_dir() {
            return Err(format!(
                "runtime '{name}' version '{version}' is not removable (system runtime or missing)"
            ));
        }
        fs::remove_dir_all(&dir).map_err(|err| format!("remove {}: {err}", dir.display()))?;
        Ok(json!({"removed": true, "kind": "runtime", "name": name, "version": version}))
    }

    pub fn rollback(&mut self, name: &str) -> Result<Value, String> {
        validate_runtime_part("name", name)?;
        let history = self.root.join(".history").join(name);
        let mut entries: Vec<(String, String, PathBuf)> = fs::read_dir(&history)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| {
                        let stem = entry.file_name().to_string_lossy().into_owned();
                        let (version, stamp) = stem.rsplit_once('-')?;
                        Some((stamp.to_string(), version.to_string(), entry.path()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        entries.sort();
        let (_, version, backup) = entries
            .pop()
            .ok_or_else(|| format!("runtime '{name}' has no previous version"))?;
        let dest = self.root.join(name).join(&version);
        if dest.exists() {
            let current_history = self.root.join(".history").join(name);
            fs::create_dir_all(&current_history)
                .map_err(|err| format!("create runtime history: {err}"))?;
            let current_backup = current_history.join(format!("{version}-{}", unique_nanos()));
            fs::rename(&dest, &current_backup)
                .map_err(|err| format!("backup current runtime: {err}"))?;
        }
        fs::rename(&backup, &dest)
            .map_err(|err| format!("restore runtime {}: {err}", backup.display()))?;
        Ok(json!({
            "rolled_back": true,
            "kind": "runtime",
            "name": name,
            "version": version,
            "path": dest.to_string_lossy(),
        }))
    }

    #[allow(dead_code)]
    pub fn resolve(&self, requirement: &RuntimeRequirement) -> Result<ResolvedRuntime, String> {
        let installed = self.installed();
        let versions = installed
            .get(&requirement.name)
            .ok_or_else(|| format!("runtime '{}' is not installed", requirement.name))?;
        let version = match &requirement.version {
            Some(wanted) => {
                let parsed = VersionReq::parse(wanted)?;
                versions
                    .iter()
                    .rev()
                    .find(|version| parsed.matches(version))
                    .cloned()
                    .ok_or_else(|| {
                        format!(
                            "runtime '{}' version '{wanted}' is not installed (available: {})",
                            requirement.name,
                            versions.join(", ")
                        )
                    })?
            }
            None => versions
                .last()
                .cloned()
                .ok_or_else(|| format!("runtime '{}' has no versions", requirement.name))?,
        };
        let user_dir = self.root.join(&requirement.name).join(&version);
        let dir = if user_dir.is_dir() {
            user_dir
        } else {
            self.system_root.join(&requirement.name).join(&version)
        };
        Ok(ResolvedRuntime {
            name: requirement.name.clone(),
            version,
            dir,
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

fn validate_runtime_part(label: &str, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 64
        || value.starts_with('.')
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
        || value == ".."
    {
        return Err(format!("invalid runtime {label} '{value}'"));
    }
    Ok(())
}

fn unique_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn is_gzip(path: &Path) -> bool {
    if matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("gz") | Some("tgz")
    ) {
        return true;
    }
    let mut magic = [0u8; 2];
    std::fs::File::open(path)
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut magic))
        .is_ok()
        && magic == [0x1f, 0x8b]
}

fn list_archive(path: &Path) -> Result<Vec<String>, String> {
    let list_flag = if is_gzip(path) { "-tzf" } else { "-tf" };
    let output = Command::new("tar")
        .arg(list_flag)
        .arg(path)
        .output()
        .map_err(|err| format!("cannot list runtime package: {err}"))?;
    if !output.status.success() {
        return Err("runtime package is not a readable tar archive".to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect())
}

fn reject_escaping_symlinks(root: &Path) -> Result<(), String> {
    fn walk(root: &Path, dir: &Path) -> Result<(), String> {
        for entry in fs::read_dir(dir).map_err(|err| format!("read staging: {err}"))? {
            let entry = entry.map_err(|err| err.to_string())?;
            let path = entry.path();
            let file_type = entry.file_type().map_err(|err| err.to_string())?;
            if file_type.is_dir() {
                walk(root, &path)?;
            } else if file_type.is_symlink() {
                let target = fs::read_link(&path).map_err(|err| err.to_string())?;
                if target.is_absolute() {
                    return Err(format!(
                        "runtime contains absolute symlink: {}",
                        path.display()
                    ));
                }
                let depth = path
                    .strip_prefix(root)
                    .map(|relative| relative.components().count())
                    .unwrap_or(0);
                let up = target
                    .components()
                    .filter(|component| matches!(component, std::path::Component::ParentDir))
                    .count();
                if up > depth {
                    return Err(format!(
                        "runtime symlink escapes the package root: {}",
                        path.display()
                    ));
                }
            }
        }
        Ok(())
    }
    walk(root, root)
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

    fn runtime_archive(root: &Path, name: &str, marker: &str) -> PathBuf {
        let staging = root.join(format!("stage-{name}-{marker}"));
        fs::create_dir_all(staging.join("bin")).unwrap();
        fs::write(
            staging.join("runtime.json"),
            serde_json::json!({"name": name, "version": "1.0.0"}).to_string(),
        )
        .unwrap();
        fs::write(staging.join("bin").join("demo-tool"), marker).unwrap();
        let archive = root.join(format!("{name}-{marker}.tar.gz"));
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

    #[test]
    fn signed_runtime_install_use_and_rollback() {
        let root = std::env::temp_dir().join(format!(
            "rt-signed-{}-{}",
            std::process::id(),
            unique_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let seed = [5u8; 32];
        let trust = TrustStore::new(root.join("trust"));
        fs::create_dir_all(trust.root()).unwrap();
        fs::write(
            trust.key_path("runtime"),
            harnessos_packages::hex_lower(&harnessos_packages::public_key_from_seed(&seed)),
        )
        .unwrap();
        let mut manager = RuntimeManager::new(root.join("runtimes"));

        let unsigned = runtime_archive(&root, "demo", "v1");
        assert!(manager.install_with_trust(&unsigned, &trust).is_err());
        assert!(!root.join("runtimes/demo/1.0.0").exists());

        harnessos_packages::sign_package(
            harnessos_packages::PackageKind::Runtime,
            &unsigned,
            "runtime",
            &seed,
        )
        .unwrap();
        let installed = manager.install_with_trust(&unsigned, &trust).unwrap();
        assert_eq!(installed["name"], "demo");
        let resolved = manager
            .resolve(&RuntimeRequirement {
                name: "demo".to_string(),
                version: Some("^1.0.0".to_string()),
            })
            .unwrap();
        assert!(resolved.dir.join("bin/demo-tool").is_file());
        assert_eq!(
            fs::read_to_string(resolved.dir.join("bin/demo-tool")).unwrap(),
            "v1"
        );

        let updated = runtime_archive(&root, "demo", "v2");
        harnessos_packages::sign_package(
            harnessos_packages::PackageKind::Runtime,
            &updated,
            "runtime",
            &seed,
        )
        .unwrap();
        manager.install_with_trust(&updated, &trust).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("runtimes/demo/1.0.0/bin/demo-tool")).unwrap(),
            "v2"
        );
        manager.rollback("demo").unwrap();
        assert_eq!(
            fs::read_to_string(root.join("runtimes/demo/1.0.0/bin/demo-tool")).unwrap(),
            "v1"
        );
        manager.remove("demo", None).unwrap();
        assert!(!root.join("runtimes/demo/1.0.0").exists());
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
