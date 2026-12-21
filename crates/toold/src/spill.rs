//! A1.1 full-output spill for oversized tool results.
//!
//! `toold` keeps the full output in tmpfs and returns a bounded observation
//! plus a stable locator. The owning agent uid can read the file; other
//! sessions see only the locator and are expected to be denied by policy.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Hard cap for one spill file. Larger output is truncated at the boundary.
pub const MAX_SPILL_BYTES: usize = 8 * 1024 * 1024;
pub const SPILL_ROOT: &str = "/work/.harness/spill";

#[derive(Debug, Clone)]
pub struct SpillRef {
    pub path: PathBuf,
    pub bytes: u64,
}

fn safe_id(value: &str) -> Option<String> {
    let cleaned: String = value
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || *character == '-' || *character == '_'
        })
        .take(64)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Save the complete text. Returns `None` for an invalid session/call id or
/// a storage failure; spill is best-effort and must not fail the tool call.
pub fn save(session: &str, call_id: &str, text: &str, owner_uid: Option<u32>) -> Option<SpillRef> {
    let session = safe_id(session)?;
    let call_id = safe_id(call_id)?;
    let dir = Path::new(SPILL_ROOT).join(session);
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{call_id}.txt"));
    let bytes = text.len();
    let mut file = fs::File::create(&path).ok()?;
    let write_text = if bytes > MAX_SPILL_BYTES {
        &text[..floor_char_boundary(text, MAX_SPILL_BYTES)]
    } else {
        text
    };
    file.write_all(write_text.as_bytes()).ok()?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).ok()?;
    if let Some(uid) = owner_uid {
        if uid != 0 {
            if let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) {
                // SAFETY: valid NUL-terminated path; ownership is best-effort.
                unsafe {
                    libc::chown(c_path.as_ptr(), uid, 60_042);
                }
            }
        }
    }
    prune(&dir);
    Some(SpillRef {
        path,
        bytes: bytes as u64,
    })
}

/// Decorate oversized output with a stable spill locator.
pub fn decorate(session: &str, call_id: &str, mut text: String, owner_uid: Option<u32>) -> String {
    if let Some(reference) = save(session, call_id, &text, owner_uid) {
        text.push_str(&format!(
            "\n[full output: {} ({} bytes)]",
            reference.path.display(),
            reference.bytes
        ));
    }
    text
}

/// Keep the spill directory bounded: at most 100 files and 64 MiB.
fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((entry.path(), meta.len(), meta.modified().ok()?))
        })
        .collect();
    files.sort_by_key(|(_, _, modified)| *modified);
    let mut total: u64 = files.iter().map(|(_, size, _)| *size).sum();
    while files.len() > 100 || total > 64 * 1024 * 1024 {
        let Some((path, size, _)) = files.first().cloned() else {
            break;
        };
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
        files.remove(0);
    }
}

/// Check that a reader may access a spill path. Root/admin is exempt; an
/// agent may only read the session directory named in the path.
pub fn reader_allowed(path: &str, session: &str, peer_uid: Option<u32>) -> bool {
    if peer_uid == Some(0) {
        return true;
    }
    let prefix = format!("{SPILL_ROOT}/");
    let Some(rest) = path.strip_prefix(&prefix) else {
        return false;
    };
    rest.split('/').next() == Some(session)
}

fn floor_char_boundary(text: &str, limit: usize) -> usize {
    let mut end = limit.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_ids() {
        assert!(safe_id("../etc").is_some());
        assert!(safe_id("").is_none());
    }

    #[test]
    fn spill_reader_is_session_scoped() {
        assert!(reader_allowed(
            "/work/.harness/spill/s-a/call-1.txt",
            "s-a",
            Some(60042)
        ));
        assert!(!reader_allowed(
            "/work/.harness/spill/s-b/call-1.txt",
            "s-a",
            Some(60042)
        ));
        assert!(reader_allowed(
            "/work/.harness/spill/s-b/call-1.txt",
            "s-a",
            Some(0)
        ));
    }

    #[test]
    fn stores_and_caps_text() {
        let session = format!("test-{}", std::process::id());
        let text = "x".repeat(MAX_SPILL_BYTES + 8);
        let reference = save(&session, "call-1", &text, None).expect("spill");
        assert!(reference.path.exists());
        assert_eq!(
            fs::metadata(&reference.path).unwrap().len() as usize,
            MAX_SPILL_BYTES
        );
        let _ = fs::remove_dir_all(Path::new(SPILL_ROOT).join(session));
    }
}
