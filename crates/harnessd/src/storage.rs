//! Workspace/checkpoint storage manager for HarnessOS.
//!
//! Stage 1 M1: `/work` is a dedicated state-backed partition. This module owns
//! the durable storage surface used by the `storage.*` tools and the operator
//! control API: directory snapshots of `/work` (checkpoints), size accounting
//! and a global work quota. Restore/cleanup stay approval-gated at the agentd
//! pipeline; the manager itself only enforces limits and validates paths.

use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_CHECKPOINT_MAX_FILES: usize = 50_000;
const DEFAULT_CHECKPOINT_MAX_BYTES: u64 = 1 << 30;

#[derive(Debug, Clone)]
pub struct StorageLimits {
    pub work_quota_bytes: u64,
    pub checkpoint_max_files: usize,
    pub checkpoint_max_bytes: u64,
}

impl Default for StorageLimits {
    fn default() -> Self {
        Self {
            work_quota_bytes: 512 << 20,
            checkpoint_max_files: DEFAULT_CHECKPOINT_MAX_FILES,
            checkpoint_max_bytes: DEFAULT_CHECKPOINT_MAX_BYTES,
        }
    }
}

pub struct StorageManager {
    pub state_dir: PathBuf,
    pub work_dir: PathBuf,
    limits: StorageLimits,
}

impl StorageManager {
    pub fn new(state_dir: PathBuf, work_dir: PathBuf, limits: StorageLimits) -> Self {
        Self {
            state_dir,
            work_dir,
            limits,
        }
    }

    pub fn checkpoint_dir(&self) -> PathBuf {
        self.state_dir.join("checkpoints")
    }

    pub fn status(&self) -> Result<Value, String> {
        let checkpoints = self.list()?;
        Ok(json!({
            "checkpoint_dir": self.checkpoint_dir(),
            "checkpoints": checkpoints.len(),
            "work_bytes": dir_size(&self.work_dir),
            "work_quota_bytes": self.limits.work_quota_bytes,
            "degraded": dir_size(&self.work_dir) > self.limits.work_quota_bytes,
        }))
    }

    pub fn list(&self) -> Result<Vec<String>, String> {
        let root = self.checkpoint_dir();
        if !root.is_dir() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&root).map_err(|err| format!("read {}: {err}", root.display()))? {
            let entry = entry.map_err(|err| err.to_string())?;
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn checkpoint(&self, name: Option<&str>) -> Result<Value, String> {
        let name = name
            .map(|value| value.to_string())
            .unwrap_or_else(|| format!("checkpoint-{}", now_ms()));
        validate_name(&name)?;
        let root = self.checkpoint_dir();
        fs::create_dir_all(&root).map_err(|err| format!("create {}: {err}", root.display()))?;
        let dest = root.join(&name);
        if dest.exists() {
            return Err(format!("checkpoint {name} already exists"));
        }
        let tmp = root.join(format!(".{name}.tmp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).map_err(|err| err.to_string())?;
        let mut files = 0usize;
        let mut bytes = 0u64;
        copy_tree(
            &self.work_dir,
            &tmp.join("work"),
            &mut files,
            &mut bytes,
            false,
            &self.limits,
        )?;
        let meta = json!({
            "name": name,
            "created_at_ms": now_ms(),
            "source": self.work_dir,
            "files": files,
            "bytes": bytes,
        });
        fs::write(tmp.join("meta.json"), format!("{meta}\n"))
            .map_err(|err| format!("write meta: {err}"))?;
        fs::rename(&tmp, &dest).map_err(|err| format!("publish {}: {err}", dest.display()))?;
        Ok(json!({
            "name": name,
            "path": dest,
            "files": files,
            "bytes": bytes,
        }))
    }

    pub fn restore(&self, name: &str) -> Result<Value, String> {
        validate_name(name)?;
        let source = self.checkpoint_dir().join(name).join("work");
        if !source.is_dir() {
            return Err(format!("checkpoint {name} has no work tree"));
        }
        fs::create_dir_all(&self.work_dir).map_err(|err| err.to_string())?;
        let mut files = 0usize;
        let mut bytes = 0u64;
        copy_tree(
            &source,
            &self.work_dir,
            &mut files,
            &mut bytes,
            true,
            &self.limits,
        )?;
        Ok(json!({"restored": name, "files": files, "bytes": bytes}))
    }

    pub fn cleanup(&self, keep: u64) -> Result<Value, String> {
        let keep = keep.clamp(0, 100) as usize;
        let root = self.checkpoint_dir();
        let mut entries: Vec<(SystemTime, PathBuf)> = Vec::new();
        if let Ok(iter) = fs::read_dir(&root) {
            for entry in iter.flatten() {
                if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    if let Ok(modified) = meta.modified() {
                        entries.push((modified, entry.path()));
                    }
                }
            }
        }
        entries.sort_by_key(|(modified, _)| *modified);
        let remove_count = entries.len().saturating_sub(keep);
        let mut removed = Vec::new();
        for (_, path) in entries.into_iter().take(remove_count) {
            if fs::remove_dir_all(&path).is_ok() {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    removed.push(name.to_string());
                }
            }
        }
        Ok(json!({"removed": removed, "kept": keep}))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(format!("invalid checkpoint name '{name}'"));
    }
    Ok(())
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            total = total.saturating_add(dir_size(&entry.path()));
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn copy_tree(
    source: &Path,
    dest: &Path,
    files: &mut usize,
    bytes: &mut u64,
    make_writable: bool,
    limits: &StorageLimits,
) -> Result<(), String> {
    if !source.is_dir() {
        return Err(format!("source {} does not exist", source.display()));
    }
    fs::create_dir_all(dest).map_err(|err| format!("create {}: {err}", dest.display()))?;
    for entry in fs::read_dir(source).map_err(|err| format!("read {}: {err}", source.display()))? {
        let entry = entry.map_err(|err| err.to_string())?;
        let file_type = entry.file_type().map_err(|err| err.to_string())?;
        let target = dest.join(entry.file_name());
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            fs::create_dir_all(&target).map_err(|err| err.to_string())?;
            copy_tree(&entry.path(), &target, files, bytes, make_writable, limits)?;
        } else if file_type.is_file() {
            *files += 1;
            let size = entry.metadata().map_err(|err| err.to_string())?.len();
            *bytes = bytes.saturating_add(size);
            if *files > limits.checkpoint_max_files || *bytes > limits.checkpoint_max_bytes {
                return Err("checkpoint exceeds file/size limits".to_string());
            }
            if target.exists() {
                fs::remove_file(&target)
                    .map_err(|err| format!("remove {}: {err}", target.display()))?;
            }
            let data = fs::read(entry.path())
                .map_err(|err| format!("read {}: {err}", entry.path().display()))?;
            fs::write(&target, data).map_err(|err| format!("write {}: {err}", target.display()))?;
            if make_writable {
                fs::set_permissions(&target, fs::Permissions::from_mode(0o666))
                    .map_err(|err| format!("chmod {}: {err}", target.display()))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> (PathBuf, PathBuf) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "harness-storage-{}-{}-{}",
            std::process::id(),
            now_ms(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        (root.clone(), root.join("work"))
    }

    #[test]
    fn checkpoint_restore_roundtrip() {
        let (state, work) = tmp();
        fs::create_dir_all(work.join("sub")).unwrap();
        fs::write(work.join("ok.txt"), "hello").unwrap();
        fs::write(work.join("sub/data"), "x".repeat(64)).unwrap();
        let manager = StorageManager::new(state.clone(), work.clone(), StorageLimits::default());

        let created = manager.checkpoint(Some("cp1")).unwrap();
        assert_eq!(created["name"], "cp1");
        fs::remove_dir_all(&work).unwrap();
        fs::create_dir_all(&work).unwrap();
        assert!(!work.join("ok.txt").exists());
        manager.restore("cp1").unwrap();
        assert_eq!(fs::read_to_string(work.join("ok.txt")).unwrap(), "hello");
        assert_eq!(
            fs::read_to_string(work.join("sub/data")).unwrap(),
            "x".repeat(64)
        );
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn cleanup_keeps_newest() {
        let (state, work) = tmp();
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("a"), "1").unwrap();
        let manager = StorageManager::new(state.clone(), work.clone(), StorageLimits::default());
        manager.checkpoint(Some("a")).unwrap();
        manager.checkpoint(Some("b")).unwrap();
        manager.checkpoint(Some("c")).unwrap();
        let result = manager.cleanup(1).unwrap();
        assert_eq!(result["removed"].as_array().unwrap().len(), 2);
        assert_eq!(manager.list().unwrap(), vec!["c".to_string()]);
        let _ = fs::remove_dir_all(&state);
    }
}
