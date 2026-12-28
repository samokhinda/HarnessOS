//! Operator policy, build sandbox and root signing service for Stage 5.
//!
//! Agents never receive release keys. A scoped key (`tool-<agent>`,
//! `runtime-<agent>`, `agent-<agent>`) lives under the root-owned signing
//! directory; the matching public key is registered in the trust store so
//! normal package verification applies unchanged.

use harnessos_packages::{hex_lower, public_key_from_seed, sign_package, PackageKind, TrustStore};
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const POLICY_DIR: &str = "agent-policy";
pub const DEFAULT_SIGNING_DIR: &str = "/var/lib/harness/signing";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeveloperPolicy {
    pub developer: bool,
    pub build: bool,
    pub package_install: Vec<String>,
    pub package_sign: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub app_network: Vec<String>,
    pub app_tools: Vec<String>,
    pub app_runtimes: Vec<String>,
    pub app_services: bool,
}

impl DeveloperPolicy {
    pub fn to_json(&self) -> Value {
        json!({
            "developer": self.developer,
            "build": self.build,
            "package_install": self.package_install,
            "package_sign": self.package_sign,
            "mcp_servers": self.mcp_servers,
            "app_network": self.app_network,
            "app_tools": self.app_tools,
            "app_runtimes": self.app_runtimes,
            "app_services": self.app_services,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, String> {
        let string_list = |key: &str| -> Result<Vec<String>, String> {
            let Some(items) = value.get(key) else {
                return Ok(Vec::new());
            };
            let Some(items) = items.as_array() else {
                return Err(format!("{key} must be an array"));
            };
            let mut out = Vec::new();
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(format!("{key} entries must be strings"));
                };
                if text.trim().is_empty() || text.len() > 128 {
                    return Err(format!("invalid {key} entry"));
                }
                if !out.iter().any(|existing| existing == text) {
                    out.push(text.to_string());
                }
            }
            Ok(out)
        };
        let kinds = |key: &str| -> Result<Vec<String>, String> {
            let list = string_list(key)?;
            for kind in &list {
                if !matches!(kind.as_str(), "agent" | "tool" | "runtime") {
                    return Err(format!("invalid kind '{kind}' in {key}"));
                }
            }
            Ok(list)
        };
        Ok(Self {
            developer: value
                .get("developer")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            build: value.get("build").and_then(Value::as_bool).unwrap_or(false),
            package_install: kinds("package_install")?,
            package_sign: kinds("package_sign")?,
            mcp_servers: string_list("mcp_servers")?,
            app_network: string_list("app_network")?,
            app_tools: string_list("app_tools")?,
            app_runtimes: string_list("app_runtimes")?,
            app_services: value
                .get("app_services")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    pub fn can_build(&self) -> bool {
        self.developer && self.build
    }

    pub fn can_install(&self, kind: &str) -> bool {
        self.developer && self.package_install.iter().any(|item| item == kind)
    }

    pub fn can_sign(&self, kind: &str) -> bool {
        self.developer && self.package_sign.iter().any(|item| item == kind)
    }
}

pub fn policy_path(state_root: &Path, id: &str) -> PathBuf {
    state_root.join(POLICY_DIR).join(format!("{id}.json"))
}

pub fn read_policy(state_root: &Path, id: &str) -> Result<DeveloperPolicy, String> {
    let path = policy_path(state_root, id);
    if !path.exists() {
        return Ok(DeveloperPolicy::default());
    }
    let bytes = fs::read(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
    if bytes.is_empty() {
        return Ok(DeveloperPolicy::default());
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|err| format!("parse {}: {err}", path.display()))?;
    DeveloperPolicy::from_json(&value)
}

pub fn write_policy(state_root: &Path, id: &str, policy: &DeveloperPolicy) -> Result<(), String> {
    let dir = state_root.join(POLICY_DIR);
    fs::create_dir_all(&dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let path = dir.join(format!("{id}.json"));
    let tmp = dir.join(format!(".{id}.json.tmp"));
    {
        let mut file =
            fs::File::create(&tmp).map_err(|err| format!("write {}: {err}", tmp.display()))?;
        std::io::Write::write_all(&mut file, policy.to_json().to_string().as_bytes())
            .map_err(|err| format!("write {}: {err}", tmp.display()))?;
        file.sync_all()
            .map_err(|err| format!("sync {}: {err}", tmp.display()))?;
    }
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|err| format!("rename {}: {err}", path.display()))?;
    if let Ok(dir) = fs::File::open(&dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

pub fn policy_json(state_root: &Path, id: &str) -> Result<Value, String> {
    Ok(read_policy(state_root, id)?.to_json())
}

pub fn set_policy_json(state_root: &Path, id: &str, value: &Value) -> Result<Value, String> {
    let policy = DeveloperPolicy::from_json(value)?;
    write_policy(state_root, id, &policy)?;
    Ok(policy.to_json())
}

fn signing_dir() -> PathBuf {
    std::env::var_os("HARNESSOS_SIGNING_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SIGNING_DIR))
}

fn scoped_key_id(caller: &str, kind: PackageKind) -> String {
    let prefix = match kind {
        PackageKind::Agent => "agent",
        PackageKind::Tool => "tool",
        PackageKind::Runtime => "runtime",
    };
    format!("{prefix}-{caller}")
}

fn load_or_create_seed(dir: &Path, key_id: &str) -> Result<[u8; 32], String> {
    fs::create_dir_all(dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let path = dir.join(format!("{key_id}.seed"));
    if path.exists() {
        let text =
            fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
        if !text.trim().is_empty() {
            return harnessos_packages::seed_from_hex(text.trim())
                .map_err(|err| format!("{}: {err}", path.display()));
        }
        // An empty sidecar can remain after an interrupted atomic write; a
        // fresh scoped key is recreated and its public half re-registered.
    }
    let mut seed = [0u8; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut seed))
        .map_err(|err| format!("random seed: {err}"))?;
    let tmp = dir.join(format!(".{key_id}.seed.tmp"));
    {
        let mut file =
            fs::File::create(&tmp).map_err(|err| format!("write {}: {err}", tmp.display()))?;
        std::io::Write::write_all(&mut file, hex_lower(&seed).as_bytes())
            .map_err(|err| format!("write {}: {err}", tmp.display()))?;
        file.sync_all()
            .map_err(|err| format!("sync {}: {err}", tmp.display()))?;
    }
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|err| format!("rename {}: {err}", path.display()))?;
    if let Ok(dir) = fs::File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(seed)
}

fn trusted_path_at(root: &Path, path: &str) -> Result<PathBuf, String> {
    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let canonical = fs::canonicalize(path).map_err(|err| format!("path {path}: {err}"))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(format!("artifact must be under {}", root.display()));
    }
    Ok(canonical)
}

/// Sign a package built by `caller`. A scoped key is created on demand and its
/// public half is registered in the trust store; the seed never leaves root.
pub fn sign_artifact(caller: &str, kind_text: &str, path: &str) -> Result<Value, String> {
    let trust = TrustStore::default_store();
    sign_artifact_at(
        &trust,
        &signing_dir(),
        Path::new("/work"),
        caller,
        kind_text,
        path,
    )
}

pub fn sign_artifact_at(
    trust: &TrustStore,
    signing: &Path,
    allowed_root: &Path,
    caller: &str,
    kind_text: &str,
    path: &str,
) -> Result<Value, String> {
    let kind = PackageKind::parse(kind_text).map_err(|err| err.to_string())?;
    let package = trusted_path_at(allowed_root, path)?;
    let key_id = scoped_key_id(caller, kind);
    let seed = load_or_create_seed(signing, &key_id)?;
    let public = hex_lower(&public_key_from_seed(&seed));
    let registered = trust.key_path(&key_id).is_file()
        && fs::read_to_string(trust.key_path(&key_id))
            .map(|text| text.trim().eq_ignore_ascii_case(&public))
            .unwrap_or(false);
    if !registered {
        trust
            .add_key(&key_id, &public)
            .map_err(|err| err.to_string())?;
        if let Ok(dir) = fs::File::open(trust.root()) {
            let _ = dir.sync_all();
        }
    }
    let signature = sign_package(kind, &package, &key_id, &seed).map_err(|err| err.to_string())?;
    Ok(json!({
        "kind": kind_text,
        "path": package.to_string_lossy(),
        "key_id": key_id,
        "signature": signature.to_json(),
    }))
}

/// Run a build script in a toold sandbox with full network but no root.
/// The script controls compilation; this function only provides the
/// environment, limits and the output directory under `/work/build`.
pub fn run_build(caller: &str, params: &Value) -> Result<Value, String> {
    let source = params
        .get("source_dir")
        .and_then(Value::as_str)
        .ok_or_else(|| "dev.build requires params.source_dir".to_string())?;
    let source = trusted_path_at(Path::new("/work"), source)?;
    if !source.is_dir() {
        return Err(format!(
            "source_dir is not a directory: {}",
            source.display()
        ));
    }
    let kind = params.get("kind").and_then(Value::as_str).unwrap_or("tool");
    if !matches!(kind, "agent" | "tool" | "runtime") {
        return Err(format!("invalid build kind '{kind}'"));
    }
    let name = params.get("name").and_then(Value::as_str).unwrap_or("app");
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("invalid build name".to_string());
    }
    let version = params
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.1.0");
    let command = params
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("bash build.sh");
    if command.len() > 16_000 || command.trim().is_empty() {
        return Err("build command must be 1..16000 bytes".to_string());
    }
    let out = PathBuf::from("/work/build")
        .join(caller)
        .join(format!("{name}-{version}"));
    fs::create_dir_all(&out).map_err(|err| format!("create {}: {err}", out.display()))?;
    let _ = fs::set_permissions(&out, fs::Permissions::from_mode(0o777));
    let build_home = PathBuf::from("/work/build/home");
    fs::create_dir_all(&build_home)
        .map_err(|err| format!("create {}: {err}", build_home.display()))?;
    let _ = fs::set_permissions(&build_home, fs::Permissions::from_mode(0o777));

    let toold = std::env::var("HARNESSOS_TOOLD_BIN")
        .unwrap_or_else(|_| "/usr/lib/harness/toold".to_string());
    let mut runtime_bins: Vec<String> = Vec::new();
    let mut runtime_dirs: Vec<String> = Vec::new();
    for root in ["/usr/lib/harness/runtimes", "/var/lib/harness/runtimes"] {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(versions) = fs::read_dir(entry.path()) else {
                continue;
            };
            for version_dir in versions.flatten() {
                let path = version_dir.path();
                if path.join("bin").is_dir() {
                    runtime_bins.push(path.join("bin").to_string_lossy().into_owned());
                    runtime_dirs.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut path_parts = runtime_bins.clone();
    path_parts.extend([
        "/usr/bin".to_string(),
        "/bin".to_string(),
        "/usr/sbin".to_string(),
        "/sbin".to_string(),
    ]);
    let mut exec_paths = vec![
        "/bin".to_string(),
        "/usr/bin".to_string(),
        "/usr/lib".to_string(),
        "/lib".to_string(),
        "/lib64".to_string(),
        "/work/build".to_string(),
    ];
    exec_paths.extend(runtime_bins.clone());
    let mut read_paths = vec![
        "/bin".to_string(),
        "/usr/bin".to_string(),
        "/usr/share".to_string(),
        "/usr/lib".to_string(),
        "/lib".to_string(),
        "/lib64".to_string(),
        "/work".to_string(),
        "/tmp".to_string(),
        "/dev".to_string(),
    ];
    read_paths.extend(runtime_dirs);
    let mut command_builder = Command::new(&toold);
    command_builder
        .arg("__sandbox_exec")
        .env("TOOLD_CHILD_SHELL", "1")
        .env("TOOLD_CHILD_COMMAND", command)
        .env("TOOLD_CHILD_DIR", &source)
        .env("TOOLD_CHILD_EXEC", exec_paths.join(":"))
        .env("TOOLD_CHILD_READ", read_paths.join(":"))
        .env("TOOLD_CHILD_WRITE", "/work:/tmp")
        .env("TOOLD_CHILD_NET", "1")
        .env("TOOLD_CHILD_NET_FULL", "1")
        .env("TOOLD_CHILD_UID", "60042")
        .env("TOOLD_CHILD_FSIZE_MB", "512")
        .env("TOOLD_CHILD_MEM_MB", "1524")
        .env("TOOLD_CHILD_CPU_MS", "300000")
        .env("PATH", path_parts.join(":"))
        .env("HARNESS_BUILD_KIND", kind)
        .env("HARNESS_BUILD_NAME", name)
        .env("HARNESS_BUILD_VERSION", version)
        .env("HARNESS_BUILD_OUT", out.to_string_lossy().to_string())
        .env("HOME", "/work/build/home")
        .env("CARGO_HOME", "/work/build/home/.cargo")
        .env("RUSTUP_HOME", "/work/build/home/.rustup")
        .current_dir(&source)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let started = Instant::now();
    let mut child = command_builder
        .spawn()
        .map_err(|err| format!("spawn build sandbox: {err}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "build has no stdout".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "build has no stderr".to_string())?;
    let read_thread = |mut reader: Box<dyn std::io::Read + Send>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = reader.read_to_string(&mut text);
            text
        })
    };
    let stdout_thread = read_thread(Box::new(stdout));
    let stderr_thread = read_thread(Box::new(stderr));
    let deadline = started + Duration::from_secs(300);
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|err| format!("wait build: {err}"))?
        {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("build timed out after 300s".to_string());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    let code = status.code().unwrap_or(-1);
    let tail = |text: &str| -> String {
        let chars: Vec<char> = text.chars().collect();
        chars[chars.len().saturating_sub(8000)..].iter().collect()
    };
    Ok(json!({
        "kind": kind,
        "name": name,
        "version": version,
        "out": out.to_string_lossy(),
        "exit_code": code,
        "ok": code == 0,
        "stdout": tail(&stdout),
        "stderr": tail(&stderr),
        "duration_ms": started.elapsed().as_millis() as u64,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_roundtrip_and_validation() {
        let root =
            std::env::temp_dir().join(format!("harness-developer-policy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let none = read_policy(&root, "a-app-manager").unwrap();
        assert!(!none.can_build());
        let policy = DeveloperPolicy {
            developer: true,
            build: true,
            package_install: vec!["tool".to_string(), "runtime".to_string()],
            package_sign: vec![
                "tool".to_string(),
                "runtime".to_string(),
                "agent".to_string(),
            ],
            mcp_servers: vec!["mcp-demo".to_string()],
            ..DeveloperPolicy::default()
        };
        write_policy(&root, "a-app-manager", &policy).unwrap();
        let loaded = read_policy(&root, "a-app-manager").unwrap();
        assert_eq!(loaded, policy);
        assert!(loaded.can_build());
        assert!(loaded.can_install("tool"));
        assert!(!loaded.can_install("agent"));
        assert!(loaded.can_sign("runtime"));
        assert!(DeveloperPolicy::from_json(&json!({"package_sign": ["bad"]})).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scoped_signing_service_creates_key_and_verifies_package() {
        let root =
            std::env::temp_dir().join(format!("harness-signing-service-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("work")).unwrap();
        let artifact = root.join("work").join("demo.tool");
        fs::write(&artifact, b"demo-tool-payload").unwrap();
        let trust = TrustStore::new(root.join("trust"));
        let signed = sign_artifact_at(
            &trust,
            &root.join("signing"),
            &root.join("work"),
            "a-app-manager",
            "tool",
            artifact.to_str().unwrap(),
        )
        .unwrap();
        assert_eq!(signed["key_id"], json!("tool-a-app-manager"));
        assert!(artifact.with_file_name("demo.tool.sig").is_file());
        let verified = harnessos_packages::verify_package(PackageKind::Tool, &artifact, &trust)
            .expect("scoped signature verifies against trust store");
        assert_eq!(verified.key_id, "tool-a-app-manager");
        assert!(sign_artifact_at(
            &trust,
            &root.join("signing"),
            &root.join("work"),
            "a-app-manager",
            "tool",
            "/etc/passwd",
        )
        .is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
