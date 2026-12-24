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
use std::collections::BTreeSet;
use std::fmt;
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

pub fn seed_from_hex(value: &str) -> Result<[u8; 32], String> {
    let bytes = unhex(value.trim())?;
    bytes
        .try_into()
        .map_err(|_| "seed must be exactly 32 bytes (64 hex characters)".to_string())
}

pub fn public_key_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    let key = KeyPair::from_seed(Seed::new(*seed));
    let mut public = [0u8; 32];
    public.copy_from_slice(key.pk.as_ref());
    public
}

pub fn hex_lower(bytes: &[u8]) -> String {
    hex(bytes)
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

/// Typed package verification errors. `code` is stable and safe for audit/UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageError {
    MissingSignature(String),
    UnknownKey(String),
    WrongKind { kind: PackageKind, key_id: String },
    RevokedKey(String),
    DigestMismatch { expected: String, signed: String },
    BadSignature(String),
    UnsupportedVersion(String),
    Invalid(String),
    Io(String),
}

impl PackageError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingSignature(_) => "missing_signature",
            Self::UnknownKey(_) => "unknown_key",
            Self::WrongKind { .. } => "wrong_kind",
            Self::RevokedKey(_) => "revoked_key",
            Self::DigestMismatch { .. } => "digest_mismatch",
            Self::BadSignature(_) => "bad_signature",
            Self::UnsupportedVersion(_) => "unsupported_version",
            Self::Invalid(_) => "invalid",
            Self::Io(_) => "io",
        }
    }
}

impl fmt::Display for PackageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSignature(message) => write!(formatter, "missing signature: {message}"),
            Self::UnknownKey(message) => write!(formatter, "unknown key: {message}"),
            Self::WrongKind { kind, key_id } => write!(
                formatter,
                "key '{key_id}' is not allowed for {} packages",
                kind.as_str()
            ),
            Self::RevokedKey(key_id) => write!(formatter, "key '{key_id}' is revoked"),
            Self::DigestMismatch { expected, signed } => write!(
                formatter,
                "package digest mismatch: payload {expected}, signed {signed}"
            ),
            Self::BadSignature(message) => {
                write!(formatter, "invalid package signature: {message}")
            }
            Self::UnsupportedVersion(message) => {
                write!(formatter, "unsupported package signature: {message}")
            }
            Self::Invalid(message) => write!(formatter, "invalid package: {message}"),
            Self::Io(message) => write!(formatter, "package I/O error: {message}"),
        }
    }
}

impl From<std::io::Error> for PackageError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// Key ids are namespaced by package kind. Suffixes like `tool-next` are
/// valid rotation keys; a tool key can never verify a runtime package.
pub fn key_allowed_for_kind(kind: PackageKind, key_id: &str) -> bool {
    match kind {
        PackageKind::Agent => {
            key_id == "agent"
                || key_id == "oci"
                || key_id.starts_with("agent-")
                || key_id.starts_with("oci-")
        }
        PackageKind::Tool => key_id == "tool" || key_id.starts_with("tool-"),
        PackageKind::Runtime => key_id == "runtime" || key_id.starts_with("runtime-"),
    }
}

/// Root-owned trust store: `<key_id>.pub` (hex Ed25519 key) and an optional
/// `revoked.json` list of revoked key ids. Operators may override the root
/// with `HARNESSOS_TRUST_DIR` for development/tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustStore {
    root: PathBuf,
}

impl TrustStore {
    pub const DEFAULT_ROOT: &'static str = "/etc/harness/trust";

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn default_store() -> Self {
        Self::new(
            std::env::var_os("HARNESSOS_TRUST_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(Self::DEFAULT_ROOT)),
        )
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn key_path(&self, key_id: &str) -> PathBuf {
        self.root.join(format!("{key_id}.pub"))
    }

    pub fn revoked_path(&self) -> PathBuf {
        self.root.join("revoked.json")
    }

    pub fn revoked_keys(&self) -> Vec<String> {
        let Ok(bytes) = fs::read(self.revoked_path()) else {
            return Vec::new();
        };
        let Ok(values) = serde_json::from_slice::<Vec<String>>(&bytes) else {
            return Vec::new();
        };
        values
    }

    pub fn is_revoked(&self, key_id: &str) -> bool {
        self.revoked_keys().iter().any(|value| value == key_id)
    }

    fn write_revoked(&self, keys: &BTreeSet<String>) -> Result<(), PackageError> {
        fs::create_dir_all(&self.root)?;
        let values: Vec<&String> = keys.iter().collect();
        let bytes = serde_json::to_vec_pretty(&values)
            .map_err(|err| PackageError::Invalid(err.to_string()))?;
        let staging = self.root.join(".revoked.json.tmp");
        fs::write(&staging, bytes)?;
        fs::rename(&staging, self.revoked_path())?;
        Ok(())
    }

    pub fn revoke(&self, key_id: &str) -> Result<(), PackageError> {
        if validate_key_id(key_id).is_err() {
            return Err(PackageError::Invalid(format!("invalid key id '{key_id}'")));
        }
        let mut keys: BTreeSet<String> = self.revoked_keys().into_iter().collect();
        keys.insert(key_id.to_string());
        self.write_revoked(&keys)
    }

    pub fn unrevoke(&self, key_id: &str) -> Result<(), PackageError> {
        let mut keys: BTreeSet<String> = self.revoked_keys().into_iter().collect();
        keys.remove(key_id);
        self.write_revoked(&keys)
    }

    /// Resolve a public key for `kind`/`key_id`, enforcing revocation and
    /// kind separation. `agent` keeps the legacy fallback to `oci.pub` so
    /// existing development packages signed with the agent key still verify.
    pub fn public_key(&self, kind: PackageKind, key_id: &str) -> Result<[u8; 32], PackageError> {
        validate_key_id(key_id).map_err(PackageError::Invalid)?;
        if !key_allowed_for_kind(kind, key_id) {
            return Err(PackageError::WrongKind {
                kind,
                key_id: key_id.to_string(),
            });
        }
        if self.is_revoked(key_id) {
            return Err(PackageError::RevokedKey(key_id.to_string()));
        }
        let candidates: Vec<PathBuf> = if kind == PackageKind::Agent && key_id == "agent" {
            vec![self.key_path("oci"), self.key_path("agent")]
        } else {
            vec![self.key_path(key_id)]
        };
        let path = candidates
            .iter()
            .find(|path| path.is_file())
            .ok_or_else(|| PackageError::UnknownKey(format!("{key_id}.pub")))?;
        let text = fs::read_to_string(path)?;
        let bytes = unhex(text.trim())
            .map_err(|err| PackageError::Invalid(format!("{}: {err}", path.display())))?;
        let key: [u8; 32] = bytes.try_into().map_err(|_| {
            PackageError::Invalid(format!("{}: public key must be 32 bytes", path.display()))
        })?;
        Ok(key)
    }

    pub fn list(&self) -> Vec<Value> {
        let revoked = self.revoked_keys();
        let mut rows = Vec::new();
        let Ok(entries) = fs::read_dir(&self.root) else {
            return rows;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(key_id) = name.strip_suffix(".pub") else {
                continue;
            };
            let kinds: Vec<&str> = [PackageKind::Agent, PackageKind::Tool, PackageKind::Runtime]
                .into_iter()
                .filter(|kind| key_allowed_for_kind(*kind, key_id))
                .map(PackageKind::as_str)
                .collect();
            rows.push(json!({
                "key_id": key_id,
                "file": entry.path().to_string_lossy(),
                "kinds": kinds,
                "revoked": revoked.iter().any(|value| value == key_id),
            }));
        }
        rows.sort_by(|left, right| {
            left["key_id"]
                .as_str()
                .unwrap_or("")
                .cmp(right["key_id"].as_str().unwrap_or(""))
        });
        rows
    }

    pub fn add_key(&self, key_id: &str, public_hex: &str) -> Result<(), PackageError> {
        validate_key_id(key_id).map_err(PackageError::Invalid)?;
        let bytes = unhex(public_hex.trim())
            .map_err(|err| PackageError::Invalid(format!("invalid public key: {err}")))?;
        if bytes.len() != 32 {
            return Err(PackageError::Invalid(
                "public key must be exactly 32 bytes".to_string(),
            ));
        }
        fs::create_dir_all(&self.root)?;
        let path = self.key_path(key_id);
        let staging = self.root.join(format!(".{key_id}.pub.tmp"));
        fs::write(&staging, hex(&bytes))?;
        fs::rename(&staging, path)?;
        Ok(())
    }

    pub fn rotate(
        &self,
        old_key_id: &str,
        new_key_id: &str,
        public_hex: &str,
        revoke_old: bool,
    ) -> Result<Value, PackageError> {
        self.add_key(new_key_id, public_hex)?;
        if revoke_old {
            self.revoke(old_key_id)?;
        }
        Ok(json!({
            "old": old_key_id,
            "new": new_key_id,
            "revoked_old": revoke_old,
        }))
    }

    pub fn status(&self) -> Value {
        json!({
            "root": self.root.to_string_lossy(),
            "keys": self.list(),
            "revoked": self.revoked_keys(),
        })
    }
}

/// Result of unified package verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPackage {
    pub kind: PackageKind,
    pub digest: String,
    pub key_id: String,
    pub source: PathBuf,
    pub signature: PackageSignature,
}

impl VerifiedPackage {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind.as_str(),
            "digest": self.digest,
            "key_id": self.key_id,
            "source": self.source.to_string_lossy(),
        })
    }
}

/// Digest of the immutable package payload: `index.json` for directory
/// packages, the archive bytes for file packages.
pub fn payload_digest(kind: PackageKind, package: &Path) -> Result<String, PackageError> {
    if package.is_dir() {
        let name = match kind {
            PackageKind::Agent => "index.json",
            PackageKind::Tool => "tool.toml",
            PackageKind::Runtime => "runtime.json",
        };
        let path = package.join(name);
        if !path.is_file() {
            return Err(PackageError::Invalid(format!(
                "directory package has no {name}"
            )));
        }
        digest_file(&path).map_err(PackageError::Io)
    } else if package.is_file() {
        digest_file(package).map_err(PackageError::Io)
    } else {
        Err(PackageError::Invalid(format!(
            "package not found: {}",
            package.display()
        )))
    }
}

/// Single verification entry point for agent/tool/runtime packages.
pub fn verify_package(
    kind: PackageKind,
    package: &Path,
    trust: &TrustStore,
) -> Result<VerifiedPackage, PackageError> {
    let signature_path = PackageStore::signature_path(package);
    if !signature_path.is_file() {
        return Err(PackageError::MissingSignature(
            signature_path.to_string_lossy().to_string(),
        ));
    }
    let signature = PackageSignature::load(&signature_path).map_err(|err| {
        if err.contains("version") || err.contains("algorithm") {
            PackageError::UnsupportedVersion(err)
        } else {
            PackageError::BadSignature(err)
        }
    })?;
    let public = trust.public_key(kind, &signature.key_id)?;
    let expected = payload_digest(kind, package)?;
    if signature.digest != expected {
        return Err(PackageError::DigestMismatch {
            expected,
            signed: signature.digest.clone(),
        });
    }
    signature
        .verify(&public, Some(&expected))
        .map_err(PackageError::BadSignature)?;
    Ok(VerifiedPackage {
        kind,
        digest: expected,
        key_id: signature.key_id.clone(),
        source: package.to_path_buf(),
        signature,
    })
}

/// Sign a file or directory package and write its detached signature.
pub fn sign_package(
    kind: PackageKind,
    package: &Path,
    key_id: &str,
    seed: &[u8; 32],
) -> Result<PackageSignature, PackageError> {
    if !key_allowed_for_kind(kind, key_id) {
        return Err(PackageError::WrongKind {
            kind,
            key_id: key_id.to_string(),
        });
    }
    let digest = payload_digest(kind, package)?;
    let signature = PackageSignature::sign(seed, key_id, &digest).map_err(PackageError::Invalid)?;
    signature
        .write(&PackageStore::signature_path(package))
        .map_err(PackageError::Io)?;
    Ok(signature)
}

/// Minimal semver requirement parser for `PackageDependency.version` and
/// `RuntimeRequirement.version`: `*`, exact, `^`, `~`, `>=`, `<=`, `>`, `<`,
/// `=`, comma-separated comparators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionReq {
    raw: String,
    comparators: Vec<Comparator>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Comparator {
    op: Op,
    version: (u64, u64, u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Exact,
    Caret,
    Tilde,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Any,
}

impl VersionReq {
    pub fn parse(value: &str) -> Result<Self, String> {
        let raw = value.trim();
        if raw.is_empty() {
            return Err("empty version requirement".to_string());
        }
        let mut comparators = Vec::new();
        for part in raw.split(',') {
            let part = part.trim();
            if part.is_empty() {
                return Err(format!("invalid version requirement '{value}'"));
            }
            if part == "*" {
                comparators.push(Comparator {
                    op: Op::Any,
                    version: (0, 0, 0),
                });
                continue;
            }
            let (op, rest) = if let Some(rest) = part.strip_prefix(">=") {
                (Op::GreaterEq, rest)
            } else if let Some(rest) = part.strip_prefix("<=") {
                (Op::LessEq, rest)
            } else if let Some(rest) = part.strip_prefix('>') {
                (Op::Greater, rest)
            } else if let Some(rest) = part.strip_prefix('<') {
                (Op::Less, rest)
            } else if let Some(rest) = part.strip_prefix('^') {
                (Op::Caret, rest)
            } else if let Some(rest) = part.strip_prefix('~') {
                (Op::Tilde, rest)
            } else if let Some(rest) = part.strip_prefix('=') {
                (Op::Exact, rest)
            } else {
                (Op::Exact, part)
            };
            let version = parse_version(rest)?;
            comparators.push(Comparator { op, version });
        }
        Ok(Self {
            raw: raw.to_string(),
            comparators,
        })
    }

    pub fn matches(&self, version: &str) -> bool {
        let Ok(actual) = parse_version(version) else {
            return false;
        };
        self.comparators.iter().all(|comparator| {
            let (maj, min, _patch) = comparator.version;
            match comparator.op {
                Op::Any => true,
                Op::Exact => actual == comparator.version,
                Op::Caret => {
                    actual >= comparator.version
                        && if maj > 0 {
                            actual.0 == maj
                        } else if min > 0 {
                            actual.0 == 0 && actual.1 == min
                        } else {
                            actual == comparator.version
                        }
                }
                Op::Tilde => actual >= comparator.version && actual.0 == maj && actual.1 == min,
                Op::Greater => actual > comparator.version,
                Op::GreaterEq => actual >= comparator.version,
                Op::Less => actual < comparator.version,
                Op::LessEq => actual <= comparator.version,
            }
        })
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

fn parse_version(value: &str) -> Result<(u64, u64, u64), String> {
    let core = value.split(['-', '+']).next().unwrap_or(value);
    let mut parts = core.split('.');
    let major = parts
        .next()
        .ok_or_else(|| format!("invalid version '{value}'"))?
        .parse::<u64>()
        .map_err(|_| format!("invalid version '{value}'"))?;
    let minor = parts
        .next()
        .ok_or_else(|| format!("invalid version '{value}' (expected major.minor.patch)"))?
        .parse::<u64>()
        .map_err(|_| format!("invalid version '{value}'"))?;
    let patch = parts
        .next()
        .unwrap_or("0")
        .parse::<u64>()
        .map_err(|_| format!("invalid version '{value}'"))?;
    if parts.next().is_some() {
        return Err(format!("invalid version '{value}'"));
    }
    Ok((major, minor, patch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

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

    fn temp_trust(prefix: &str) -> (PathBuf, TrustStore) {
        let root = std::env::temp_dir().join(format!(
            "harness-{prefix}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&root);
        let trust = TrustStore::new(&root);
        fs::create_dir_all(&root).unwrap();
        (root, trust)
    }

    fn write_pub(trust: &TrustStore, key_id: &str, seed: &[u8; 32]) {
        let key = KeyPair::from_seed(Seed::new(*seed));
        fs::write(trust.key_path(key_id), hex(key.pk.as_ref())).unwrap();
    }

    #[test]
    fn unified_verify_roundtrip_and_typed_errors() {
        let (root, trust) = temp_trust("verify");
        let seed = [7u8; 32];
        let other = [8u8; 32];
        write_pub(&trust, "agent", &seed);
        write_pub(&trust, "tool", &seed);
        write_pub(&trust, "runtime", &seed);

        // File package kind: tool.
        let tool = root.join("demo.tool");
        fs::write(&tool, b"tool payload").unwrap();
        let signature = sign_package(PackageKind::Tool, &tool, "tool", &seed).unwrap();
        let verified = verify_package(PackageKind::Tool, &tool, &trust).unwrap();
        assert_eq!(verified.kind, PackageKind::Tool);
        assert_eq!(verified.key_id, "tool");
        assert_eq!(verified.digest, signature.digest);
        assert_eq!(verified.to_json()["kind"], json!("tool"));

        // Wrong kind: a tool signature cannot verify a runtime package.
        fs::write(root.join("rt.tar.gz"), b"runtime payload").unwrap();
        fs::write(
            root.join("rt.tar.gz.sig"),
            fs::read(root.join("demo.tool.sig")).unwrap(),
        )
        .unwrap();
        let err =
            verify_package(PackageKind::Runtime, &root.join("rt.tar.gz"), &trust).unwrap_err();
        assert_eq!(err.code(), "wrong_kind");

        // Missing signature.
        fs::write(root.join("unsigned.tool"), b"unsigned").unwrap();
        let err =
            verify_package(PackageKind::Tool, &root.join("unsigned.tool"), &trust).unwrap_err();
        assert_eq!(err.code(), "missing_signature");

        // Tampered payload.
        fs::write(&tool, b"tampered payload").unwrap();
        let err = verify_package(PackageKind::Tool, &tool, &trust).unwrap_err();
        assert_eq!(err.code(), "digest_mismatch");

        // Revoked key.
        write_pub(&trust, "runtime", &seed);
        let rt = root.join("runtime.tool");
        fs::write(&rt, b"runtime payload").unwrap();
        sign_package(PackageKind::Runtime, &rt, "runtime", &seed).unwrap();
        trust.revoke("runtime").unwrap();
        let err = verify_package(PackageKind::Runtime, &rt, &trust).unwrap_err();
        assert_eq!(err.code(), "revoked_key");
        trust.unrevoke("runtime").unwrap();
        verify_package(PackageKind::Runtime, &rt, &trust).unwrap();

        // Unknown key id.
        let unknown = root.join("unknown.tool");
        fs::write(&unknown, b"unknown").unwrap();
        sign_package(PackageKind::Tool, &unknown, "tool-next", &seed).unwrap();
        let err = verify_package(PackageKind::Tool, &unknown, &trust).unwrap_err();
        assert_eq!(err.code(), "unknown_key");

        // Bad signature (public key belongs to another seed).
        write_pub(&trust, "tool-next", &other);
        let err = verify_package(PackageKind::Tool, &unknown, &trust).unwrap_err();
        assert_eq!(err.code(), "bad_signature");

        // Directory package kind: agent uses index.json.
        let agent = root.join("agent");
        fs::create_dir_all(&agent).unwrap();
        fs::write(agent.join("index.json"), b"{}").unwrap();
        sign_package(PackageKind::Agent, &agent, "agent", &seed).unwrap();
        verify_package(PackageKind::Agent, &agent, &trust).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn trust_store_rotates_and_revokes_keys() {
        let (root, trust) = temp_trust("rotate");
        let old = [9u8; 32];
        let new = [10u8; 32];
        write_pub(&trust, "tool", &old);
        trust
            .rotate("tool", "tool-next", &hex(&public_key_from_seed(&new)), true)
            .unwrap();
        assert!(trust.is_revoked("tool"));
        assert_eq!(
            trust
                .public_key(PackageKind::Tool, "tool")
                .unwrap_err()
                .code(),
            "revoked_key"
        );
        let next = trust.public_key(PackageKind::Tool, "tool-next").unwrap();
        assert_eq!(next, public_key_from_seed(&new));
        trust.unrevoke("tool").unwrap();
        assert_eq!(
            trust.public_key(PackageKind::Tool, "tool").unwrap(),
            public_key_from_seed(&old)
        );
        let status = trust.status();
        assert_eq!(status["revoked"], json!([]));
        assert!(status["keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["key_id"] == "tool-next"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn version_requirements_match_and_reject() {
        let req = VersionReq::parse("^1.2.0").unwrap();
        assert!(req.matches("1.2.0"));
        assert!(req.matches("1.9.3"));
        assert!(!req.matches("2.0.0"));
        let req = VersionReq::parse("~1.2.0").unwrap();
        assert!(req.matches("1.2.9"));
        assert!(!req.matches("1.3.0"));
        let req = VersionReq::parse(">=1.0.0,<2.0.0").unwrap();
        assert!(req.matches("1.5.0"));
        assert!(!req.matches("2.0.0"));
        assert!(VersionReq::parse("*").unwrap().matches("9.9.9"));
        assert!(VersionReq::parse("not-a-version").is_err());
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
