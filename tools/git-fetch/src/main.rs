//! git.fetch — fetch a repository snapshot into /work.
//!
//! The first implementation deliberately fetches a source archive (GitHub/GitLab
//! or a direct tar/tar.gz URL) and extracts it safely. Full Git smart-HTTP
//! history is a separate design decision; this tool never runs git and never
//! opens network access for bash.

use flate2::read::GzDecoder;
use harnessos_net_client::{open, HttpOptions};
use harnessos_net_policy::parse_url;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_MAX_BYTES: u64 = 64 * 1024 * 1024;
const HARD_MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FILES: usize = 50_000;

fn main() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(err) => {
                let _ = writeln!(out, "{}", error(Value::Null, -32700, format!("parse error: {err}")));
                let _ = out.flush();
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let response = match method {
            "initialize" => Ok(json!({
                "protocolVersion": "harnessos/1",
                "serverInfo": { "name": "git.fetch", "version": env!("CARGO_PKG_VERSION") }
            })),
            "tools/list" => Ok(json!({ "tools": [descriptor()] })),
            "tools/call" => handle_call(request.get("params").cloned().unwrap_or(Value::Null)),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        let payload = match response {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error(id, code, message),
        };
        if writeln!(out, "{payload}").is_err() {
            break;
        }
        let _ = out.flush();
    }
}

fn error(id: Value, code: i32, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn descriptor() -> Value {
    json!({
        "name": "git.fetch",
        "description": "Fetch a repository snapshot (archive) into /work with safe extraction.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": { "type": "string", "description": "GitHub/GitLab repository URL or direct archive URL" },
                "ref": { "type": "string", "default": "HEAD" },
                "path": { "type": "string", "description": "Destination directory under /work" },
                "max_bytes": { "type": "integer", "minimum": 1, "maximum": 268435456 },
                "sha256": { "type": "string" },
                "overwrite": { "type": "boolean" }
            },
            "required": ["url", "path"],
            "additionalProperties": false
        }
    })
}

fn handle_call(params: Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "git.fetch" {
        return Err((-32602, format!("unknown tool '{name}'")));
    }
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let url = args
        .get("url")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'url'".to_string()))?;
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'path'".to_string()))?;
    let ref_name = args.get("ref").and_then(Value::as_str).unwrap_or("HEAD");
    let max_bytes = match args.get("max_bytes").and_then(Value::as_u64) {
        Some(value) if (1..=HARD_MAX_BYTES).contains(&value) => value,
        Some(_) => return Err((-32602, format!("max_bytes must be between 1 and {HARD_MAX_BYTES}"))),
        None => DEFAULT_MAX_BYTES,
    };
    let expected_sha = match args.get("sha256") {
        Some(Value::String(value)) => {
            let value = value.trim().to_ascii_lowercase();
            if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err((-32602, "sha256 must be 64 hex characters".to_string()));
            }
            Some(value)
        }
        Some(Value::Null) | None => None,
        Some(_) => return Err((-32602, "sha256 must be a string".to_string())),
    };
    let overwrite = match args.get("overwrite") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Null) | None => false,
        Some(_) => return Err((-32602, "overwrite must be boolean".to_string())),
    };
    let archive = archive_url(url, ref_name).map_err(|err| (-32000, err))?;
    let result = fetch(url, &archive, ref_name, path, max_bytes, expected_sha.as_deref(), overwrite)
        .map_err(|err| (-32000, err))?;
    Ok(json!({
        "content": [{ "type": "text", "text": serde_json::to_string(&result).unwrap_or_else(|_| "{}".to_string()) }],
        "isError": false
    }))
}

fn archive_url(url: &str, ref_name: &str) -> Result<String, String> {
    if ref_name.is_empty()
        || ref_name.len() > 256
        || ref_name
            .chars()
            .any(|character| !(character.is_ascii_alphanumeric() || "._-/".contains(character)))
        || ref_name.contains("..")
    {
        return Err("ref contains invalid characters".to_string());
    }
    let parsed = parse_url(url)?;
    let path = parsed.path.split('?').next().unwrap_or(&parsed.path);
    if path.ends_with(".tar.gz") || path.ends_with(".tgz") || path.ends_with(".tar") {
        return Ok(url.to_string());
    }
    let segments: Vec<&str> = path
        .trim_start_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if parsed.host == "github.com" || parsed.host == "www.github.com" {
        if !parsed.tls || segments.len() != 2 {
            return Err("GitHub repository URL must be https://github.com/<owner>/<repo>".to_string());
        }
        let repo = segments[1].trim_end_matches(".git");
        if repo.is_empty() {
            return Err("invalid GitHub repository URL".to_string());
        }
        return Ok(format!(
            "https://codeload.github.com/{}/{}/tar.gz/{}",
            segments[0], repo, ref_name
        ));
    }
    if parsed.host == "gitlab.com" {
        if !parsed.tls || segments.len() < 2 {
            return Err("GitLab repository URL must include project path".to_string());
        }
        let last = segments
            .last()
            .copied()
            .unwrap_or("")
            .trim_end_matches(".git");
        if last.is_empty() {
            return Err("invalid GitLab repository URL".to_string());
        }
        let project = segments.join("/");
        let project = project.trim_end_matches(".git");
        return Ok(format!(
            "https://gitlab.com/{}/-/archive/{}/{}-{}.tar.gz",
            project, ref_name, last, ref_name
        ));
    }
    Err("git.fetch supports GitHub/GitLab repository URLs and direct tar/tar.gz URLs".to_string())
}

fn fetch(
    source_url: &str,
    archive_url: &str,
    ref_name: &str,
    path: &str,
    max_bytes: u64,
    expected_sha: Option<&str>,
    overwrite: bool,
) -> Result<Value, String> {
    let destination = validate_destination(path)?;
    ensure_work_parent(&destination)?;
    if let Ok(meta) = fs::symlink_metadata(&destination) {
        if meta.file_type().is_symlink() {
            return Err("destination must not be a symlink".to_string());
        }
        if !overwrite {
            return Err("destination already exists; set overwrite=true to replace it".to_string());
        }
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let parent = destination.parent().ok_or("destination has no parent")?;
    let name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("destination has no file name")?;
    let archive_path = parent.join(format!(".{name}.archive-{}-{nonce}", std::process::id()));
    let extract_dir = parent.join(format!(".{name}.extract-{}-{nonce}", std::process::id()));
    let temp_archive = archive_path.clone();
    let result = (|| -> Result<(u64, u64, String), String> {
        let options = HttpOptions {
            user_agent: "harnessos-git-fetch/0.1".to_string(),
            ..HttpOptions::default()
        };
        let mut response = open(archive_url, &options)?;
        if !(200..300).contains(&response.status) {
            return Err(format!("archive HTTP {}", response.status));
        }
        if let Some(length) = response.header("content-length") {
            if let Ok(length) = length.trim().parse::<u64>() {
                if length > max_bytes {
                    return Err(format!("archive Content-Length {length} exceeds max_bytes {max_bytes}"));
                }
            }
        }
        let mut archive = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&archive_path)
            .map_err(|err| format!("cannot create {}: {err}", archive_path.display()))?;
        let mut hasher = Sha256::new();
        let mut archive_bytes = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let n = response
                .body
                .read(&mut buffer)
                .map_err(|err| format!("archive read failed: {err}"))?;
            if n == 0 {
                break;
            }
            if archive_bytes + n as u64 > max_bytes {
                return Err(format!("archive exceeds max_bytes {max_bytes}"));
            }
            archive
                .write_all(&buffer[..n])
                .map_err(|err| format!("write archive: {err}"))?;
            hasher.update(&buffer[..n]);
            archive_bytes += n as u64;
        }
        archive.flush().map_err(|err| format!("flush archive: {err}"))?;
        drop(archive);
        let digest = digest_hex(hasher.finalize().as_slice());
        if let Some(expected) = expected_sha {
            if digest != expected {
                return Err(format!("sha256 mismatch: expected {expected}, got {digest}"));
            }
        }
        fs::create_dir(&extract_dir)
            .map_err(|err| format!("cannot create {}: {err}", extract_dir.display()))?;
        let extracted_bytes = extract_archive(&archive_path, &extract_dir, max_bytes)?;
        Ok((archive_bytes, extracted_bytes, digest))
    })();
    let _ = fs::remove_file(&temp_archive);
    let result = match result {
        Ok(value) => value,
        Err(err) => {
            let _ = fs::remove_dir_all(&extract_dir);
            return Err(err);
        }
    };

    if let Ok(meta) = fs::symlink_metadata(&destination) {
        let replace = if meta.is_dir() {
            fs::remove_dir_all(&destination)
        } else {
            fs::remove_file(&destination)
        };
        if let Err(err) = replace {
            let _ = fs::remove_dir_all(&extract_dir);
            return Err(format!("cannot replace existing destination: {err}"));
        }
    }
    if let Err(err) = fs::rename(&extract_dir, &destination) {
        let _ = fs::remove_dir_all(&extract_dir);
        return Err(format!("cannot finalize {}: {err}", destination.display()));
    }
    let files = count_files(&destination).unwrap_or(0);
    Ok(json!({
        "path": destination.to_string_lossy(),
        "files": files,
        "archive_bytes": result.0,
        "extracted_bytes": result.1,
        "sha256": result.2,
        "ref": ref_name,
        "source_url": source_url,
        "archive_url": archive_url
    }))
}

fn extract_archive(path: &Path, destination: &Path, max_archive_bytes: u64) -> Result<u64, String> {
    let mut file = File::open(path).map_err(|err| format!("open archive: {err}"))?;
    let mut magic = [0u8; 2];
    let n = file.read(&mut magic).map_err(|err| format!("read archive: {err}"))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|err| format!("rewind archive: {err}"))?;
    if n == 2 && magic == [0x1f, 0x8b] {
        extract_reader(GzDecoder::new(file), destination, max_archive_bytes)
    } else {
        extract_reader(file, destination, max_archive_bytes)
    }
}

fn extract_reader<R: Read>(reader: R, destination: &Path, max_archive_bytes: u64) -> Result<u64, String> {
    let max_extracted = max_archive_bytes.saturating_mul(4).min(512 * 1024 * 1024);
    let mut archive = tar::Archive::new(reader);
    let entries = archive.entries().map_err(|err| format!("read tar: {err}"))?;
    let mut total = 0u64;
    let mut files = 0usize;
    for entry in entries {
        let mut entry = entry.map_err(|err| format!("read tar entry: {err}"))?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions()
            || kind.is_pax_local_extensions()
            || kind.is_gnu_longname()
            || kind.is_gnu_longlink()
        {
            continue;
        }
        if !kind.is_file() && !kind.is_dir() {
            return Err("archive contains a link or unsupported entry".to_string());
        }
        let raw_path = entry.path().map_err(|err| format!("archive path: {err}"))?.into_owned();
        let clean = validate_archive_path(&raw_path)?;
        let size = entry.size();
        if kind.is_file() {
            files += 1;
            if files > MAX_FILES {
                return Err(format!("archive contains more than {MAX_FILES} files"));
            }
            total = total.saturating_add(size);
            if total > max_extracted {
                return Err(format!("extracted archive exceeds {max_extracted} bytes"));
            }
        }
        let target = destination.join(&clean);
        if kind.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|err| format!("create {}: {err}", target.display()))?;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|err| format!("create {}: {err}", target.display()))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|err| format!("extract {}: {err}", target.display()))?;
        let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o644));
    }
    Ok(total)
}

fn validate_archive_path(path: &Path) -> Result<PathBuf, String> {
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("archive contains an unsafe path".to_string())
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("archive contains an empty path".to_string());
    }
    Ok(clean)
}

fn count_files(path: &Path) -> std::io::Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        if meta.is_dir() {
            count += count_files(&entry.path())?;
        } else {
            count += 1;
        }
    }
    Ok(count)
}

fn validate_destination(path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err("path must be absolute under /work".to_string());
    }
    if path.components().any(|component| matches!(component, Component::ParentDir)) {
        return Err("path must not contain '..'".to_string());
    }
    if !path.starts_with("/work") || path == Path::new("/work") {
        return Err("path must be a directory inside /work".to_string());
    }
    if path.components().any(|component| matches!(component, Component::CurDir)) {
        return Err("path must not contain '.' components".to_string());
    }
    Ok(path.to_path_buf())
}

fn ensure_work_parent(path: &Path) -> Result<(), String> {
    let parent = path.parent().ok_or("destination has no parent")?;
    let relative = parent
        .strip_prefix("/work")
        .map_err(|_| "destination must be under /work".to_string())?;
    let mut current = PathBuf::from("/work");
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err("invalid destination directory component".to_string());
        };
        current.push(name);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(format!("destination parent is not a real directory: {}", current.display()));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current)
                    .map_err(|err| format!("cannot create {}: {err}", current.display()))?;
            }
            Err(err) => return Err(format!("cannot inspect {}: {err}", current.display())),
        }
    }
    Ok(())
}

fn digest_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_repository_hosts_to_archives() {
        assert_eq!(
            archive_url("https://github.com/acme/repo", "main").unwrap(),
            "https://codeload.github.com/acme/repo/tar.gz/main"
        );
        assert_eq!(
            archive_url("https://github.com/acme/repo.git", "v1.2.3").unwrap(),
            "https://codeload.github.com/acme/repo/tar.gz/v1.2.3"
        );
        assert_eq!(
            archive_url("https://gitlab.com/acme/repo", "main").unwrap(),
            "https://gitlab.com/acme/repo/-/archive/main/repo-main.tar.gz"
        );
        assert_eq!(
            archive_url("https://example.com/repo.tar.gz", "main").unwrap(),
            "https://example.com/repo.tar.gz"
        );
        assert!(archive_url("https://github.com/acme", "main").is_err());
        assert!(archive_url("https://github.com/acme/repo", "../main").is_err());
        assert!(archive_url("https://example.com/acme/repo", "main").is_err());
    }

    #[test]
    fn rejects_unsafe_archive_paths() {
        assert!(validate_archive_path(Path::new("../escape")).is_err());
        assert!(validate_archive_path(Path::new("/absolute")).is_err());
        assert_eq!(
            validate_archive_path(Path::new("repo/a.txt")).unwrap(),
            PathBuf::from("repo/a.txt")
        );
    }
}
