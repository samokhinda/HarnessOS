//! Unified package ABI for AIOS Core.
//!
//! Three package kinds share one detached signature document and one store
//! layout:
//!
//! - `agent`  — signed OCI agent application (`/var/lib/harness/packages`);
//! - `tool`   — signed `.tool` executable/MCP package (`/var/lib/harness/tools`);
//! - `runtime`— signed default runtime/toolchain package (`/var/lib/harness/runtimes`).
//!
//! A directory package carries `signature.json`; a file package carries the
//! detached sidecar `<file>.sig`. The signature is Ed25519 over the ASCII
//! digest string `sha256:<64 hex>`; the digest identifies the immutable
//! package payload (for agents — `index.json`, for tool/runtime archives —
//! the archive bytes).

use ed25519_compact::{KeyPair, PublicKey, Seed, Signature};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub const SIGNATURE_VERSION: u32 = 1;
pub const SIGNATURE_ALGORITHM: &str = "ed25519";
pub const MAX_SIGNATURE_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PackageKind {
    Agent,
    Tool,
    Runtime,
}

impl PackageKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Tool => "tool",
            Self::Runtime => "runtime",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "agent" => Ok(Self::Agent),
            "tool" => Ok(Self::Tool),
            "runtime" => Ok(Self::Runtime),
            other => Err(format!("unknown package kind '{other}'")),
        }
    }

    /// Directory below the shared state root.
    pub const fn store_dir(self) -> &'static str {
        match self {
            Self::Agent => "packages",
            Self::Tool => "tools",
            Self::Runtime => "runtimes",
        }
    }

    /// Trust-root key id used by the default signature document.
    pub const fn key_id(self) -> &'static str {
        self.as_str()
    }
}

/// Detached signature document for agent, tool and runtime packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageSignature {
    pub version: u32,
    pub algorithm: String,
    pub key_id: String,
    pub digest: String,
    pub signature: String,
}

impl PackageSignature {
    pub fn sign(seed: &[u8; 32], key_id: &str, digest: &str) -> Result<Self, String> {
        validate_key_id(key_id)?;
        validate_digest(digest)?;
        let key = KeyPair::from_seed(Seed::new(*seed));
        let signature = key.sk.sign(digest.as_bytes(), None);
        Ok(Self {
            version: SIGNATURE_VERSION,
            algorithm: SIGNATURE_ALGORITHM.to_string(),
            key_id: key_id.to_string(),
            digest: digest.to_string(),
            signature: hex(signature.as_ref()),
        })
    }

    /// Verify the envelope and the Ed25519 signature over its digest.
    ///
    /// When `expected_digest` is given, it must match the signed digest (the
    /// caller computes it from the immutable package payload).
    pub fn verify(
        &self,
        public_key: &[u8; 32],
        expected_digest: Option<&str>,
    ) -> Result<(), String> {
        self.validate()?;
        if let Some(expected) = expected_digest {
            if expected != self.digest {
                return Err(format!(
                    "package signature digest mismatch: signed {}, expected {expected}",
                    self.digest
                ));
            }
        }
        let bytes = unhex(&self.signature)?;
        let signature = Signature::from_slice(&bytes)
            .map_err(|err| format!("invalid package signature: {err:?}"))?;
        let key = PublicKey::from_slice(public_key)
            .map_err(|err| format!("invalid trust key: {err:?}"))?;
        key.verify(self.digest.as_bytes(), &signature)
            .map_err(|_| "package signature rejected".to_string())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != SIGNATURE_VERSION {
            return Err(format!(
                "unsupported package signature version {}",
                self.version
            ));
        }
        if self.algorithm != SIGNATURE_ALGORITHM {
            return Err(format!(
                "unsupported package signature algorithm '{}'",
                self.algorithm
            ));
        }
        validate_key_id(&self.key_id)?;
        validate_digest(&self.digest)?;
        let bytes = unhex(&self.signature)?;
        if bytes.len() != 64 {
            return Err("package signature must be 64 bytes (128 hex characters)".to_string());
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "version": self.version,
            "algorithm": self.algorithm,
            "key_id": self.key_id,
            "digest": self.digest,
            "signature": self.signature,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "package signature must be an object".to_string())?;
        for key in object.keys() {
            if !matches!(
                key.as_str(),
                "version" | "algorithm" | "key_id" | "digest" | "signature"
            ) {
                return Err(format!("unknown package signature field '{key}'"));
            }
        }
        let version = object
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| "package signature missing integer version".to_string())?;
        let signature = Self {
            version: u32::try_from(version)
                .map_err(|_| "package signature version out of range".to_string())?,
            algorithm: object
                .get("algorithm")
                .and_then(Value::as_str)
                .ok_or_else(|| "package signature missing algorithm".to_string())?
                .to_string(),
            key_id: object
                .get("key_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "package signature missing key_id".to_string())?
                .to_string(),
            digest: object
                .get("digest")
                .and_then(Value::as_str)
                .ok_or_else(|| "package signature missing digest".to_string())?
                .to_string(),
            signature: object
                .get("signature")
                .and_then(Value::as_str)
                .ok_or_else(|| "package signature missing signature".to_string())?
                .to_string(),
        };
        signature.validate()?;
        Ok(signature)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path)
            .map_err(|err| format!("read package signature {}: {err}", path.display()))?;
        if bytes.len() > MAX_SIGNATURE_BYTES {
            return Err(format!(
                "package signature {} exceeds {MAX_SIGNATURE_BYTES} bytes",
                path.display()
            ));
        }
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|err| format!("parse package signature {}: {err}", path.display()))?;
        Self::from_json(&value)
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(&self.to_json())
            .map_err(|err| format!("serialize package signature: {err}"))?;
        if bytes.len() > MAX_SIGNATURE_BYTES {
            return Err("package signature document is too large".to_string());
        }
        fs::write(path, bytes)
            .map_err(|err| format!("write package signature {}: {err}", path.display()))
    }
}

pub fn digest_bytes(bytes: &[u8]) -> String {
    format!("sha256:{}", hex(&Sha256::digest(bytes)))
}

pub fn digest_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    Ok(digest_bytes(&bytes))
}

/// Shared filesystem layout for agent/tool/runtime packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageStore {
    root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageEntry {
    pub kind: PackageKind,
    pub name: String,
    pub path: PathBuf,
}

impl PackageStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn kind_dir(&self, kind: PackageKind) -> PathBuf {
        self.root.join(kind.store_dir())
    }

    pub fn entry_path(&self, kind: PackageKind, name: &str) -> Result<PathBuf, String> {
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.contains('\\')
            || name.starts_with('.')
        {
            return Err(format!("invalid package name '{name}'"));
        }
        Ok(self.kind_dir(kind).join(name))
    }

    /// Existing package directories for one kind, sorted by name.
    pub fn list(&self, kind: PackageKind) -> Result<Vec<PackageEntry>, String> {
        let dir = self.kind_dir(kind);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(&dir)
            .map_err(|err| format!("read package store {}: {err}", dir.display()))?
        {
            let entry = entry.map_err(|err| format!("read package store entry: {err}"))?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            entries.push(PackageEntry {
                kind,
                name: name.to_string(),
                path,
            });
        }
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    /// Directory packages keep `signature.json`; file packages use a
    /// detached `<file>.sig` sidecar.
    pub fn signature_path(package: &Path) -> PathBuf {
        if package.is_dir() {
            package.join("signature.json")
        } else {
            let mut name = package.as_os_str().to_os_string();
            name.push(".sig");
            PathBuf::from(name)
        }
    }

    pub fn read_signature(package: &Path) -> Result<PackageSignature, String> {
        PackageSignature::load(&Self::signature_path(package))
    }
}

fn validate_key_id(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 32
        || !value
            .chars()
            .next()
            .map(|character| character.is_ascii_lowercase())
            .unwrap_or(false)
        || !value.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '.' | '_' | '-')
        })
    {
        return Err(format!("invalid package key_id '{value}'"));
    }
    Ok(())
}

fn validate_digest(value: &str) -> Result<(), String> {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return Err("package digest must start with sha256:".to_string());
    };
    if hex.len() != 64
        || !hex
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase())
    {
        return Err("package digest must be sha256:<64 lowercase hex>".to_string());
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn unhex(value: &str) -> Result<Vec<u8>, String> {
    if value.len() % 2 != 0 {
        return Err("odd hex signature".to_string());
    }
    let mut out = Vec::with_capacity(value.len() / 2);
    for pair in value.as_bytes().chunks(2) {
        let high = nibble(pair[0])?;
        let low = nibble(pair[1])?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn nibble(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err("invalid hex in package signature".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_roundtrip_and_tamper() {
        let seed = [9u8; 32];
        let key = KeyPair::from_seed(Seed::new(seed));
        let digest = digest_bytes(b"payload");
        let mut signature = PackageSignature::sign(&seed, "agent", &digest).unwrap();
        signature.verify(&key.pk, Some(&digest)).unwrap();
        signature.digest = digest_bytes(b"other payload");
        assert!(signature.verify(&key.pk, None).is_err());
        let mut wrong_key = *key.pk;
        wrong_key[0] ^= 0xff;
        let original = PackageSignature::sign(&seed, "agent", &digest).unwrap();
        assert!(original.verify(&wrong_key, None).is_err());
    }

    #[test]
    fn signature_json_is_strict() {
        let seed = [1u8; 32];
        let digest = digest_bytes(b"x");
        let signature = PackageSignature::sign(&seed, "tool", &digest).unwrap();
        let value = signature.to_json();
        assert_eq!(PackageSignature::from_json(&value).unwrap(), signature);
        let mut extra = value.clone();
        extra["extra"] = json!(1);
        assert!(PackageSignature::from_json(&extra).is_err());
        let mut bad_digest = value.clone();
        bad_digest["digest"] = json!("md5:00");
        assert!(PackageSignature::from_json(&bad_digest).is_err());
        let mut bad_alg = value;
        bad_alg["algorithm"] = json!("rsa");
        assert!(PackageSignature::from_json(&bad_alg).is_err());
    }

    #[test]
    fn store_layout_is_unified_and_sorted() {
        let root = std::env::temp_dir().join(format!("harness-packages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let store = PackageStore::new(&root);
        for kind in [PackageKind::Agent, PackageKind::Tool, PackageKind::Runtime] {
            fs::create_dir_all(store.kind_dir(kind).join("b")).unwrap();
            fs::create_dir_all(store.kind_dir(kind).join("a")).unwrap();
            fs::create_dir_all(store.kind_dir(kind).join(".hidden")).unwrap();
            let entries = store.list(kind).unwrap();
            assert_eq!(
                entries
                    .iter()
                    .map(|entry| entry.name.as_str())
                    .collect::<Vec<_>>(),
                vec!["a", "b"]
            );
            assert_eq!(entries[0].kind, kind);
        }
        assert_eq!(store.kind_dir(PackageKind::Agent), root.join("packages"));
        assert_eq!(store.kind_dir(PackageKind::Tool), root.join("tools"));
        assert_eq!(store.kind_dir(PackageKind::Runtime), root.join("runtimes"));
        assert!(store.entry_path(PackageKind::Tool, "../escape").is_err());
        let dir_package = root.join("tools/foo");
        fs::create_dir_all(&dir_package).unwrap();
        assert_eq!(
            PackageStore::signature_path(&dir_package),
            dir_package.join("signature.json")
        );
        assert_eq!(
            PackageStore::signature_path(&root.join("foo.tool")),
            root.join("foo.tool.sig")
        );
        let _ = fs::remove_dir_all(&root);
    }
}
