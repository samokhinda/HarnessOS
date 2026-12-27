//! Local OCI agent packages.
//!
//! Layout:
//!   oci-layout
//!   index.json
//!   blobs/sha256/<digest>
//!   signature.json
//!
//! The signed document is `index.json`; its descriptors bind the image
//! manifest, the signed AgentManifest config, and the rootfs layer.

use ed25519_compact::{KeyPair, Seed};
use harnessos_agent_core::AgentManifest;
use harnessos_packages::{PackageKind, PackageSignature};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub const CONFIG_MEDIA_TYPE: &str = "application/vnd.harnessos.agent.config.v1+json";
pub const ROOTFS_MEDIA_TYPE: &str = "application/vnd.harnessos.agent.rootfs.v1.tar";
pub const SBOM_MEDIA_TYPE: &str = "application/vnd.harnessos.agent.sbom.v1+json";
pub const IMAGE_MEDIA_TYPE: &str = "application/vnd.oci.image.manifest.v1+json";
const MAX_BLOB: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct PackageInfo {
    pub directory: PathBuf,
    pub index_digest: String,
    pub manifest: AgentManifest,
}

pub fn build(
    manifest_path: &Path,
    rootfs: &Path,
    output: &Path,
    signing_seed: &[u8; 32],
) -> Result<PackageInfo, String> {
    let manifest_text = fs::read_to_string(manifest_path)
        .map_err(|err| format!("read {}: {err}", manifest_path.display()))?;
    let manifest_value: Value =
        serde_json::from_str(&manifest_text).map_err(|err| format!("parse manifest: {err}"))?;
    let manifest = AgentManifest::from_json(&manifest_value).map_err(|err| err.to_string())?;
    let manifest_bytes = serde_json::to_vec(&manifest.to_json())
        .map_err(|err| format!("serialize manifest: {err}"))?;

    fs::create_dir_all(output).map_err(|err| format!("create {}: {err}", output.display()))?;
    let blobs = output.join("blobs").join("sha256");
    fs::create_dir_all(&blobs).map_err(|err| format!("create blobs: {err}"))?;
    fs::write(
        output.join("oci-layout"),
        r#"{"imageLayoutVersion":"1.0.0"}"#,
    )
    .map_err(|err| format!("oci-layout: {err}"))?;

    let config_digest = write_blob(&blobs, &manifest_bytes)?;
    let rootfs_bytes = tar_directory(rootfs)?;
    let rootfs_digest = write_blob(&blobs, &rootfs_bytes)?;
    let sbom = json!({
        "spdxVersion": "SPDX-2.3",
        "name": manifest.metadata.name,
        "documentNamespace": format!("https://harnessos.local/spdx/{}", manifest.metadata.digest),
        "packages": [{
            "name": manifest.metadata.name,
            "versionInfo": manifest.metadata.version,
            "SPDXID": "SPDXRef-Agent",
            "downloadLocation": "NOASSERTION",
            "checksums": [{"algorithm": "SHA256", "checksumValue": manifest.metadata.digest.as_str().trim_start_matches("sha256:")}]
        }]
    });
    let sbom_bytes = serde_json::to_vec(&sbom).map_err(|err| err.to_string())?;
    let sbom_digest = write_blob(&blobs, &sbom_bytes)?;

    let image = json!({
        "schemaVersion": 2,
        "mediaType": IMAGE_MEDIA_TYPE,
        "config": {
            "mediaType": CONFIG_MEDIA_TYPE,
            "digest": config_digest,
            "size": manifest_bytes.len()
        },
        "layers": [
            {
                "mediaType": ROOTFS_MEDIA_TYPE,
                "digest": rootfs_digest,
                "size": rootfs_bytes.len()
            },
            {
                "mediaType": SBOM_MEDIA_TYPE,
                "digest": sbom_digest,
                "size": sbom_bytes.len()
            }
        ],
        "annotations": {
            "io.harnessos.agent.name": manifest.metadata.name,
            "io.harnessos.agent.version": manifest.metadata.version,
            "io.harnessos.agent.digest": manifest.metadata.digest.to_string()
        }
    });
    let image_bytes = serde_json::to_vec(&image).map_err(|err| err.to_string())?;
    let image_digest = write_blob(&blobs, &image_bytes)?;
    let index = json!({
        "schemaVersion": 2,
        "manifests": [{
            "mediaType": IMAGE_MEDIA_TYPE,
            "digest": image_digest,
            "size": image_bytes.len(),
            "annotations": {
                "io.harnessos.agent.name": manifest.metadata.name,
                "io.harnessos.agent.version": manifest.metadata.version
            }
        }]
    });
    let index_bytes = serde_json::to_vec(&index).map_err(|err| err.to_string())?;
    fs::write(output.join("index.json"), &index_bytes)
        .map_err(|err| format!("index.json: {err}"))?;
    let index_digest = digest(&index_bytes);
    let signature =
        PackageSignature::sign(signing_seed, PackageKind::Agent.key_id(), &index_digest)?;
    signature.write(&output.join("signature.json"))?;
    Ok(PackageInfo {
        directory: output.to_path_buf(),
        index_digest,
        manifest,
    })
}

pub fn verify(package: &Path, public_key: &[u8; 32]) -> Result<AgentManifest, String> {
    let index_bytes =
        fs::read(package.join("index.json")).map_err(|err| format!("read index.json: {err}"))?;
    let index_digest = digest(&index_bytes);
    let signature = PackageSignature::load(&package.join("signature.json"))?;
    if !harnessos_packages::key_allowed_for_kind(PackageKind::Agent, &signature.key_id) {
        return Err(format!(
            "package signature key_id '{}' is not an agent key",
            signature.key_id
        ));
    }
    signature.verify(public_key, Some(&index_digest))?;

    let index: Value =
        serde_json::from_slice(&index_bytes).map_err(|err| format!("parse index: {err}"))?;
    let image_digest = index["manifests"][0]["digest"]
        .as_str()
        .ok_or_else(|| "index has no manifest".to_string())?;
    let image_bytes = read_blob(package, image_digest)?;
    let image: Value = serde_json::from_slice(&image_bytes)
        .map_err(|err| format!("parse image manifest: {err}"))?;
    let config_digest = image["config"]["digest"]
        .as_str()
        .ok_or_else(|| "image has no config".to_string())?;
    let config = read_blob(package, config_digest)?;
    let value: Value =
        serde_json::from_slice(&config).map_err(|err| format!("parse config: {err}"))?;
    let manifest = AgentManifest::from_json(&value).map_err(|err| err.to_string())?;
    for layer in image["layers"].as_array().cloned().unwrap_or_default() {
        if let Some(digest) = layer["digest"].as_str() {
            let bytes = read_blob(package, digest)?;
            if bytes.len() as u64 > MAX_BLOB {
                return Err("layer too large".to_string());
            }
        }
    }
    Ok(manifest)
}

pub fn extract_rootfs(package: &Path, destination: &Path) -> Result<(), String> {
    let index: Value = serde_json::from_slice(
        &fs::read(package.join("index.json")).map_err(|err| err.to_string())?,
    )
    .map_err(|err| err.to_string())?;
    let image_digest = index["manifests"][0]["digest"]
        .as_str()
        .ok_or_else(|| "index has no manifest".to_string())?;
    let image: Value = serde_json::from_slice(&read_blob(package, image_digest)?)
        .map_err(|err| err.to_string())?;
    let layer_digest = image["layers"]
        .as_array()
        .and_then(|layers| {
            layers
                .iter()
                .find(|layer| layer["mediaType"].as_str() == Some(ROOTFS_MEDIA_TYPE))
        })
        .and_then(|layer| layer["digest"].as_str())
        .ok_or_else(|| "image has no rootfs layer".to_string())?;
    let bytes = read_blob(package, layer_digest)?;
    fs::create_dir_all(destination)
        .map_err(|err| format!("create {}: {err}", destination.display()))?;
    let mut archive = tar::Archive::new(std::io::Cursor::new(bytes));
    for entry in archive.entries().map_err(|err| err.to_string())? {
        let mut entry = entry.map_err(|err| err.to_string())?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err("symlinks/hardlinks are not allowed in agent rootfs".to_string());
        }
        let path = entry.path().map_err(|err| err.to_string())?;
        if path.is_absolute()
            || path
                .components()
                .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(format!("unsafe path in layer: {}", path.display()));
        }
        let display = path.display().to_string();
        entry
            .unpack_in(destination)
            .map_err(|err| format!("unpack {display}: {err}"))?;
    }
    Ok(())
}

fn tar_directory(rootfs: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut bytes);
        builder
            .append_dir_all(".", rootfs)
            .map_err(|err| format!("tar {}: {err}", rootfs.display()))?;
        builder.finish().map_err(|err| err.to_string())?;
    }
    Ok(bytes)
}

fn write_blob(blobs: &Path, bytes: &[u8]) -> Result<String, String> {
    let digest = digest(bytes);
    let hex = digest.strip_prefix("sha256:").unwrap_or(&digest);
    fs::write(blobs.join(hex), bytes).map_err(|err| format!("write blob {hex}: {err}"))?;
    Ok(digest)
}

fn read_blob(package: &Path, expected: &str) -> Result<Vec<u8>, String> {
    let hex = expected
        .strip_prefix("sha256:")
        .ok_or_else(|| format!("unsupported digest {expected}"))?;
    let path = package.join("blobs").join("sha256").join(hex);
    let bytes = fs::read(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
    if digest(&bytes) != expected {
        return Err(format!("blob digest mismatch: {expected}"));
    }
    Ok(bytes)
}

pub fn public_key_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    let key = KeyPair::from_seed(Seed::new(*seed));
    *key.pk
}

pub fn read_public_key(path: &Path) -> Result<[u8; 32], String> {
    let text = fs::read_to_string(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let bytes = unhex(text.trim())?;
    if bytes.len() != 32 {
        return Err("public key must be 32 bytes".to_string());
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(key)
}

pub fn seed_from_hex(value: &str) -> Result<[u8; 32], String> {
    let bytes = unhex(value.trim())?;
    if bytes.len() != 32 {
        return Err("signing seed must be 32 bytes".to_string());
    }
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&bytes);
    Ok(seed)
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex(&Sha256::digest(bytes)))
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
        return Err("odd hex".to_string());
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
        _ => Err("bad hex".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn package_roundtrip_and_tamper() {
        let root = std::env::temp_dir().join(format!("harness-oci-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("rootfs/bin")).unwrap();
        fs::write(root.join("rootfs/bin/app"), b"ok").unwrap();
        let worker = harnessos_agent_core::worker_coder_manifest().unwrap();
        fs::write(
            root.join("manifest.json"),
            serde_json::to_vec(&worker.to_json()).unwrap(),
        )
        .unwrap();
        let seed = [7u8; 32];
        let key = KeyPair::from_seed(Seed::new(seed));
        let package = root.join("package");
        let _info = build(
            &root.join("manifest.json"),
            &root.join("rootfs"),
            &package,
            &seed,
        )
        .unwrap();
        let pubkey: [u8; 32] = *key.pk;
        let manifest = verify(&package, &pubkey).unwrap();
        assert_eq!(manifest.metadata.name, worker.metadata.name);
        let target = root.join("extract");
        extract_rootfs(&package, &target).unwrap();
        assert_eq!(fs::read(target.join("bin/app")).unwrap(), b"ok");
        let image = package.join("index.json");
        let mut bytes = fs::read(&image).unwrap();
        bytes.push(b' ');
        let mut file = fs::File::create(image).unwrap();
        file.write_all(&bytes).unwrap();
        assert!(verify(&package, &pubkey).is_err());
        let _ = fs::remove_dir_all(root);
    }
}
