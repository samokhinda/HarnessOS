//! Passphrase-encrypted secret blobs (Argon2id + ChaCha20-Poly1305).
//!
//! Format: JSON {"v":1,"kdf":"argon2id","salt":hex,"nonce":hex,"ct":hex}
//! The passphrase is supplied by the operator (tmpfs/fw_cfg), never stored on
//! the persistent state layer alongside the ciphertext.
use argon2::Argon2;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::ChaCha20Poly1305;
use serde_json::{json, Value};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

pub fn looks_encrypted(text: &str) -> bool {
    text.trim_start().starts_with('{')
}

fn random_bytes(length: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; length];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|err| format!("cannot read /dev/urandom: {err}"))?;
    Ok(bytes)
}

fn derive(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|err| format!("argon2: {err}"))?;
    Ok(key)
}

pub fn encrypt(passphrase: &str, plaintext: &str) -> Result<String, String> {
    if passphrase.is_empty() {
        return Err("empty passphrase".to_string());
    }
    let salt = random_bytes(SALT_LEN)?;
    let nonce_bytes: [u8; NONCE_LEN] = random_bytes(NONCE_LEN)?
        .try_into()
        .map_err(|_| "nonce length".to_string())?;
    let key = derive(passphrase, &salt)?;
    let cipher = ChaCha20Poly1305::new(&key.into());
    let ciphertext = cipher
        .encrypt(&nonce_bytes.into(), plaintext.as_bytes())
        .map_err(|err| format!("encrypt: {err}"))?;
    Ok(json!({
        "v": 1,
        "kdf": "argon2id",
        "salt": hex::encode(salt),
        "nonce": hex::encode(nonce_bytes),
        "ct": hex::encode(ciphertext),
    })
    .to_string())
}

pub fn decrypt(passphrase: &str, blob: &str) -> Result<String, String> {
    let value: Value = serde_json::from_str(blob.trim())
        .map_err(|err| format!("invalid encrypted secret: {err}"))?;
    if value["v"].as_u64() != Some(1) || value["kdf"].as_str() != Some("argon2id") {
        return Err("unsupported encrypted secret format".to_string());
    }
    let salt = hex::decode(value["salt"].as_str().unwrap_or(""))
        .map_err(|err| format!("invalid salt: {err}"))?;
    let nonce = hex::decode(value["nonce"].as_str().unwrap_or(""))
        .map_err(|err| format!("invalid nonce: {err}"))?;
    let ciphertext = hex::decode(value["ct"].as_str().unwrap_or(""))
        .map_err(|err| format!("invalid ciphertext: {err}"))?;
    if salt.len() != SALT_LEN || nonce.len() != NONCE_LEN {
        return Err("invalid salt/nonce length".to_string());
    }
    let nonce: [u8; NONCE_LEN] = nonce
        .try_into()
        .map_err(|_| "invalid nonce length".to_string())?;
    let key = derive(passphrase, &salt)?;
    let cipher = ChaCha20Poly1305::new(&key.into());
    let plaintext = cipher
        .decrypt(&nonce.into(), ciphertext.as_slice())
        .map_err(|_| "cannot decrypt (wrong passphrase?)".to_string())?;
    String::from_utf8(plaintext).map_err(|err| format!("secret is not utf-8: {err}"))
}

/// Read the first line of a passphrase file (tmpfs/fw_cfg injected).
pub fn read_passphrase_file(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let passphrase = text.lines().next().unwrap_or("").trim().to_string();
    if passphrase.is_empty() {
        return Err(format!("empty passphrase in {}", path.display()));
    }
    Ok(passphrase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_wrong_passphrase() {
        let blob = encrypt("correct horse", "sk-test-123").unwrap();
        assert!(looks_encrypted(&blob));
        assert_eq!(decrypt("correct horse", &blob).unwrap(), "sk-test-123");
        assert!(decrypt("wrong", &blob).is_err());
    }
}
