//! Native read-only search tools: `glob` and `grep`.
//!
//! Both tools are confined to `/work`, skip symlinks, `.git` and `target`, and
//! cap their output so a model cannot flood its context. Glob uses `*`/`?`
//! wildcards; grep uses the `regex` crate with an optional case-insensitive mode.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const WORKSPACE: &str = "/work";
const MAX_OUTPUT: usize = 32_000;
const MAX_GLOB: usize = 500;
const MAX_GREP: usize = 200;

pub fn descriptors() -> Vec<Value> {
    vec![
        json!({
            "name": "fs.read",
            "description": "Read a UTF-8 file under /work with a line window",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "offset": { "type": "integer" },
                    "limit": { "type": "integer" }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "fs.write",
            "description": "Create or replace a file under /work (approval)",
            "permissions": { "read": ["/work"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" },
                    "expected_version": { "type": "string" }
                },
                "required": ["path", "content"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "fs.edit",
            "description": "Replace an exact substring in a file under /work (approval)",
            "permissions": { "read": ["/work"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_string": { "type": "string" },
                    "new_string": { "type": "string" },
                    "expected_version": { "type": "string" },
                    "replace_all": { "type": "boolean" }
                },
                "required": ["path", "old_string", "new_string"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "skill.list",
            "description": "List available skills by name and description",
            "permissions": { "read": ["/usr/share/harness/skills", "/var/lib/harness/skills", "/work/.harness/skills"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "skill",
            "description": "Load the full instructions of a skill by name",
            "permissions": { "read": ["/usr/share/harness/skills", "/var/lib/harness/skills", "/work/.harness/skills"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "goal.set",
            "description": "Set the current session goal and optional round budget",
            "permissions": { "read": [], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objective": { "type": "string" },
                    "max_rounds": { "type": "integer" }
                },
                "required": ["objective"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "goal.status",
            "description": "Read the current session goal",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "goal.clear",
            "description": "Clear the current session goal",
            "permissions": { "read": [], "write": ["/work"], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "goal.set",
            "description": "Set the current session objective and optional round budget",
            "permissions": { "read": [], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "objective": { "type": "string" }, "max_rounds": { "type": "integer" } },
                "required": ["objective"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "goal.status",
            "description": "Read the current session goal",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "goal.clear",
            "description": "Clear the current session goal",
            "permissions": { "read": [], "write": ["/work"], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "team.read",
            "description": "Read the shared team task board",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "team.write",
            "description": "Replace the shared team task board under /work/.harness/team",
            "permissions": { "read": ["/work"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "tasks": { "type": "array" } },
                "required": ["tasks"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "schedule.create",
            "description": "Create a recurring prompt schedule for the assistant",
            "permissions": { "read": [], "write": ["/var/lib/harness"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prompt": { "type": "string" },
                    "every_s": { "type": "integer" },
                    "name": { "type": "string" }
                },
                "required": ["prompt", "every_s"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "schedule.list",
            "description": "List recurring prompt schedules",
            "permissions": { "read": ["/var/lib/harness"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "schedule.delete",
            "description": "Delete a recurring prompt schedule",
            "permissions": { "read": [], "write": ["/var/lib/harness"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "security.status",
            "description": "Report registered agents and their security state",
            "permissions": { "read": ["/var/lib/harness/agents"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "glob",
            "description": "Find files under /work by shell-style glob",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" },
                    "max": { "type": "integer" }
                },
                "required": ["pattern"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "fs.list",
            "description": "List a directory under /work",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "max": { "type": "integer" },
                    "hidden": { "type": "boolean" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "fs.mkdir",
            "description": "Create a directory under /work (approval)",
            "permissions": { "read": ["/work"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "parents": { "type": "boolean" }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "fs.delete",
            "description": "Delete a file or empty directory under /work (approval; recursive requires true)",
            "permissions": { "read": ["/work"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "recursive": { "type": "boolean" }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "fs.move",
            "description": "Move a file or directory under /work (approval)",
            "permissions": { "read": ["/work"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "overwrite": { "type": "boolean" }
                },
                "required": ["from", "to"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "apply_patch",
            "description": "Apply an atomic multi-file patch under /work (approval)",
            "permissions": { "read": ["/work"], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operations": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": { "type": "string" },
                                "path": { "type": "string" },
                                "content": { "type": "string" },
                                "old_string": { "type": "string" },
                                "new_string": { "type": "string" },
                                "replace_all": { "type": "boolean" },
                                "from": { "type": "string" },
                                "to": { "type": "string" },
                                "overwrite": { "type": "boolean" }
                            },
                            "required": ["op"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["operations"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "memory.write",
            "description": "Write a durable memory note under /work/.harness/memory",
            "permissions": { "read": [], "write": ["/work"], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["key", "content"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "memory.read",
            "description": "Read a durable memory note (key), a hierarchical memory cell (cell_id) or a stored artifact (artifact)",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": { "type": "string" },
                    "cell_id": { "type": "string" },
                    "artifact": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pkg.list",
            "description": "List installed signed agent packages",
            "permissions": { "read": ["/var/lib/harness/agents"], "write": [], "net": false },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "grep",
            "description": "Search text files under /work (substring, optional case-insensitive)",
            "permissions": { "read": ["/work"], "write": [], "net": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" },
                    "glob": { "type": "string" },
                    "case_insensitive": { "type": "boolean" },
                    "max": { "type": "integer" }
                },
                "required": ["pattern"],
                "additionalProperties": false
            }
        }),
    ]
}

fn canonical_work() -> Result<PathBuf, String> {
    fs::canonicalize(WORKSPACE).map_err(|err| format!("cannot resolve {WORKSPACE}: {err}"))
}

fn canonical_inside(path: &Path) -> Result<(PathBuf, PathBuf), String> {
    let root = canonical_work()?;
    let candidate = fs::canonicalize(path)
        .map_err(|err| format!("cannot resolve {}: {err}", path.display()))?;
    if !candidate.starts_with(&root) {
        return Err(format!("path is outside {WORKSPACE}: {}", path.display()));
    }
    Ok((root, candidate))
}

fn skip_name(name: &str) -> bool {
    matches!(name, ".git" | "target" | ".cache")
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            let name = entry.file_name();
            if !skip_name(&name.to_string_lossy()) {
                walk_files(&path, out);
            }
        } else if file_type.is_file() {
            out.push(path);
        }
    }
}

/// Glob matcher: `*` matches any sequence (including `/`), `?` one character.
fn glob_match(pattern: &[u8], text: &[u8]) -> bool {
    if pattern.is_empty() {
        return text.is_empty();
    }
    match pattern[0] {
        b'*' => {
            let rest = &pattern[1..];
            if glob_match(rest, text) {
                return true;
            }
            if text.is_empty() {
                return false;
            }
            glob_match(pattern, &text[1..])
        }
        b'?' => !text.is_empty() && glob_match(&pattern[1..], &text[1..]),
        byte => !text.is_empty() && text[0] == byte && glob_match(&pattern[1..], &text[1..]),
    }
}

fn match_pattern(pattern: &str, relative: &str) -> bool {
    let text = if pattern.contains('/') {
        relative
    } else {
        Path::new(relative)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(relative)
    };
    glob_match(pattern.as_bytes(), text.as_bytes())
}

fn clamp(value: Option<u64>, default: usize, max: usize) -> usize {
    value
        .map(|value| value as usize)
        .unwrap_or(default)
        .clamp(1, max)
}

fn emit(lines: Vec<String>, truncated: bool) -> String {
    let mut text = lines.join("\n");
    if truncated || text.len() > MAX_OUTPUT {
        let mut end = MAX_OUTPUT.min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n[truncated]");
    }
    if text.is_empty() {
        "(no matches)".to_string()
    } else {
        text
    }
}

fn glob(arguments: &Value) -> Result<String, String> {
    let pattern = arguments
        .get("pattern")
        .and_then(Value::as_str)
        .filter(|pattern| !pattern.is_empty())
        .ok_or_else(|| "glob requires a non-empty 'pattern'".to_string())?;
    let root_arg = arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(WORKSPACE);
    let (root, root_path) = canonical_inside(Path::new(root_arg))?;
    let max = clamp(arguments.get("max").and_then(Value::as_u64), 200, MAX_GLOB);
    let mut files = Vec::new();
    if root_path.is_dir() {
        walk_files(&root_path, &mut files);
    } else {
        files.push(root_path);
    }
    files.sort();
    let mut lines = Vec::new();
    let mut truncated = false;
    for file in files {
        let Ok(relative) = file.strip_prefix(&root) else {
            continue;
        };
        let relative = relative.to_string_lossy();
        if !match_pattern(pattern, &relative) {
            continue;
        }
        if lines.len() >= max {
            truncated = true;
            break;
        }
        lines.push(format!("/{relative}"));
    }
    Ok(emit(lines, truncated))
}

fn grep(arguments: &Value) -> Result<String, String> {
    let needle = arguments
        .get("pattern")
        .and_then(Value::as_str)
        .filter(|pattern| !pattern.is_empty())
        .ok_or_else(|| "grep requires a non-empty 'pattern'".to_string())?;
    let case_insensitive = arguments
        .get("case_insensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let needle = regex::RegexBuilder::new(needle)
        .case_insensitive(case_insensitive)
        .build()
        .map_err(|err| format!("invalid grep regex: {err}"))?;
    let filter = arguments.get("glob").and_then(Value::as_str);
    let root_arg = arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(WORKSPACE);
    let (root, root_path) = canonical_inside(Path::new(root_arg))?;
    let max = clamp(arguments.get("max").and_then(Value::as_u64), 100, MAX_GREP);

    let mut files = Vec::new();
    if root_path.is_dir() {
        walk_files(&root_path, &mut files);
    } else {
        files.push(root_path);
    }
    files.sort();
    let mut lines = Vec::new();
    let mut truncated = false;
    for file in files {
        let Ok(relative) = file.strip_prefix(&root) else {
            continue;
        };
        let relative = relative.to_string_lossy().to_string();
        if let Some(filter) = filter {
            if !match_pattern(filter, &relative) {
                continue;
            }
        }
        let Ok(bytes) = fs::read(&file) else {
            continue;
        };
        if bytes.len() > 2 * 1024 * 1024 || bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            if !needle.is_match(line) {
                continue;
            }
            if lines.len() >= max {
                truncated = true;
                break;
            }
            lines.push(format!("/{relative}:{}:{}", index + 1, line));
        }
        if truncated {
            break;
        }
    }
    Ok(emit(lines, truncated))
}

fn lexical_work_target(raw: &str) -> Result<PathBuf, String> {
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(format!("path must be absolute: {raw}"));
    }
    if !path.starts_with(WORKSPACE) || path == Path::new(WORKSPACE) {
        return Err(format!("path is outside {WORKSPACE}: {raw}"));
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("path traversal is not allowed".to_string());
    }
    Ok(path.to_path_buf())
}

fn mkdir(arguments: &Value) -> Result<String, String> {
    let raw = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.mkdir requires 'path'".to_string())?;
    let target = lexical_work_target(raw)?;
    let parents = arguments
        .get("parents")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let result = if parents {
        fs::create_dir_all(&target)
    } else {
        fs::create_dir(&target)
    };
    result.map_err(|err| format!("mkdir {raw}: {err}"))?;
    Ok(format!("created directory {}", target.display()))
}

fn delete(arguments: &Value) -> Result<String, String> {
    let raw = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.delete requires 'path'".to_string())?;
    let (_, target) = canonical_inside(Path::new(raw))?;
    let root = fs::canonicalize(WORKSPACE).map_err(|err| err.to_string())?;
    if target == root {
        return Err("refusing to delete /work".to_string());
    }
    let meta = fs::symlink_metadata(&target).map_err(|err| format!("stat {raw}: {err}"))?;
    if meta.is_symlink() {
        return Err("refusing to delete a symlink".to_string());
    }
    let recursive = arguments
        .get("recursive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if target.is_dir() {
        if recursive {
            fs::remove_dir_all(&target).map_err(|err| format!("delete {raw}: {err}"))?;
        } else {
            fs::remove_dir(&target).map_err(|err| format!("delete {raw} (not empty?): {err}"))?;
        }
    } else {
        fs::remove_file(&target).map_err(|err| format!("delete {raw}: {err}"))?;
    }
    Ok(format!("deleted {}", target.display()))
}

fn move_path(arguments: &Value) -> Result<String, String> {
    let raw_from = arguments
        .get("from")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.move requires 'from'".to_string())?;
    let raw_to = arguments
        .get("to")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.move requires 'to'".to_string())?;
    let (_, from) = canonical_inside(Path::new(raw_from))?;
    let to = lexical_work_target(raw_to)?;
    let overwrite = arguments
        .get("overwrite")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if to.exists() && !overwrite {
        return Err(format!("destination exists: {raw_to}"));
    }
    fs::rename(&from, &to).map_err(|err| format!("move {raw_from} -> {raw_to}: {err}"))?;
    Ok(format!("moved {} -> {}", from.display(), to.display()))
}

const FS_MAX_BYTES: usize = 8 * 1024 * 1024;

fn fs_read(arguments: &Value) -> Result<String, String> {
    let raw = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.read requires 'path'".to_string())?;
    let (_, target) = canonical_inside(Path::new(raw))?;
    if !target.is_file() {
        return Err(format!("not a regular file: {raw}"));
    }
    let text = fs::read_to_string(&target).map_err(|err| format!("read {raw}: {err}"))?;
    let offset = arguments
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let limit = arguments
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(2000)
        .clamp(1, 2000) as usize;
    let lines: Vec<&str> = text.lines().collect();
    let start = offset.saturating_sub(1).min(lines.len());
    let end = (start + limit).min(lines.len());
    let mut rendered = lines[start..end].join("\n");
    if start > 0 || end < lines.len() {
        rendered.push_str(&format!(
            "\n[showing lines {}-{} of {}]",
            offset,
            offset + (end - start).saturating_sub(1),
            lines.len()
        ));
    }
    if let Some(version) = crate::observation::version(raw) {
        rendered.push_str(&format!("\n[version: sha256:{version}]"));
    }
    Ok(rendered)
}

fn fs_write(arguments: &Value) -> Result<String, String> {
    let raw = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.write requires 'path'".to_string())?;
    let content = arguments
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.write requires 'content'".to_string())?;
    if content.len() > FS_MAX_BYTES {
        return Err("content too large".to_string());
    }
    let target = lexical_work_target(raw)?;
    if target.exists() && !target.is_file() {
        return Err(format!("target is not a file: {raw}"));
    }
    atomic_write(&target, content.as_bytes())?;
    Ok(format!(
        "wrote {} bytes to {}",
        content.len(),
        target.display()
    ))
}

fn fs_edit(arguments: &Value) -> Result<String, String> {
    let raw = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.edit requires 'path'".to_string())?;
    let (_, target) = canonical_inside(Path::new(raw))?;
    if !target.is_file() {
        return Err(format!("not a regular file: {raw}"));
    }
    let old = arguments
        .get("old_string")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.edit requires 'old_string'".to_string())?;
    let new = arguments
        .get("new_string")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.edit requires 'new_string'".to_string())?;
    if old.is_empty() {
        return Err("old_string must not be empty".to_string());
    }
    let replace_all = arguments
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = fs::read_to_string(&target).map_err(|err| format!("read {raw}: {err}"))?;
    let count = text.matches(old).count();
    if count == 0 {
        return Err(format!("old_string not found in {raw}"));
    }
    if !replace_all && count != 1 {
        return Err(format!(
            "old_string is not unique in {raw} ({count} matches)"
        ));
    }
    let updated = if replace_all {
        text.replace(old, new)
    } else {
        text.replacen(old, new, 1)
    };
    if updated.len() > FS_MAX_BYTES {
        return Err("result too large".to_string());
    }
    atomic_write(&target, updated.as_bytes())?;
    Ok(format!("edited {}", target.display()))
}

fn apply_patch(arguments: &Value) -> Result<String, String> {
    let operations = arguments
        .get("operations")
        .and_then(Value::as_array)
        .ok_or_else(|| "apply_patch requires an operations array".to_string())?;
    if operations.is_empty() {
        return Err("apply_patch requires at least one operation".to_string());
    }
    if operations.len() > 100 {
        return Err("apply_patch is limited to 100 operations".to_string());
    }
    let mut original: Vec<(PathBuf, Vec<u8>, bool)> = Vec::new();
    let mut writes: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut deletes: Vec<PathBuf> = Vec::new();
    let mut moves: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();

    for operation in operations {
        let op = operation
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| "operation.op is required".to_string())?;
        match op {
            "add" => {
                let raw = operation
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "add.path is required".to_string())?;
                let target = lexical_work_target(raw)?;
                reject_duplicate(&mut seen, &target)?;
                if target.exists() {
                    return Err(format!("add target exists: {raw}"));
                }
                let content = operation
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "add.content is required".to_string())?;
                writes.push((target, content.as_bytes().to_vec()));
            }
            "update" => {
                let raw = operation
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "update.path is required".to_string())?;
                let (_, target) = canonical_inside(Path::new(raw))?;
                reject_duplicate(&mut seen, &target)?;
                if !target.is_file() {
                    return Err(format!("update target is not a file: {raw}"));
                }
                let old = operation
                    .get("old_string")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "update.old_string is required".to_string())?;
                if old.is_empty() {
                    return Err("update.old_string must not be empty".to_string());
                }
                let new = operation
                    .get("new_string")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "update.new_string is required".to_string())?;
                let replace_all = operation
                    .get("replace_all")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let text = fs::read_to_string(&target)
                    .map_err(|err| format!("read {}: {err}", target.display()))?;
                let count = text.matches(old).count();
                if count == 0 {
                    return Err(format!("old_string not found in {}", target.display()));
                }
                if !replace_all && count != 1 {
                    return Err(format!(
                        "old_string is not unique in {} ({count} matches)",
                        target.display()
                    ));
                }
                let updated = if replace_all {
                    text.replace(old, new)
                } else {
                    text.replacen(old, new, 1)
                };
                original.push((
                    target.clone(),
                    fs::read(&target).map_err(|err| err.to_string())?,
                    true,
                ));
                writes.push((target, updated.into_bytes()));
            }
            "delete" => {
                let raw = operation
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "delete.path is required".to_string())?;
                let (_, target) = canonical_inside(Path::new(raw))?;
                reject_duplicate(&mut seen, &target)?;
                if target == canonical_work()? {
                    return Err("refusing to delete /work".to_string());
                }
                if !target.is_file() {
                    return Err(format!("delete supports files only: {raw}"));
                }
                original.push((
                    target.clone(),
                    fs::read(&target).map_err(|err| err.to_string())?,
                    true,
                ));
                deletes.push(target);
            }
            "move" => {
                let raw_from = operation
                    .get("from")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "move.from is required".to_string())?;
                let raw_to = operation
                    .get("to")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "move.to is required".to_string())?;
                let (_, from) = canonical_inside(Path::new(raw_from))?;
                let to = lexical_work_target(raw_to)?;
                reject_duplicate(&mut seen, &from)?;
                reject_duplicate(&mut seen, &to)?;
                if !from.is_file() {
                    return Err(format!("move supports files only: {raw_from}"));
                }
                let overwrite = operation
                    .get("overwrite")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if to.exists() && !overwrite {
                    return Err(format!("move destination exists: {raw_to}"));
                }
                if to.exists() {
                    original.push((
                        to.clone(),
                        fs::read(&to).map_err(|err| err.to_string())?,
                        true,
                    ));
                }
                original.push((
                    from.clone(),
                    fs::read(&from).map_err(|err| err.to_string())?,
                    true,
                ));
                moves.push((from, to, overwrite));
            }
            other => return Err(format!("unknown patch operation: {other}")),
        }
    }

    // Preflight passed. Apply writes, then deletes/moves; restore snapshots on
    // an unlikely filesystem failure.
    let mut applied: Vec<PathBuf> = Vec::new();
    let result = (|| -> Result<(), String> {
        for (target, content) in &writes {
            atomic_write(target, content)?;
            applied.push(target.clone());
        }
        for target in &deletes {
            fs::remove_file(target).map_err(|err| format!("delete {}: {err}", target.display()))?;
            applied.push(target.clone());
        }
        for (from, to, _overwrite) in &moves {
            fs::rename(from, to).map_err(|err| format!("move {}: {err}", from.display()))?;
            applied.push(from.clone());
        }
        Ok(())
    })();
    if let Err(error) = result {
        for target in applied.iter().rev() {
            if let Some((_, data, existed)) = original.iter().find(|(path, _, _)| path == target) {
                if *existed {
                    let _ = atomic_write(target, data);
                } else {
                    let _ = fs::remove_file(target);
                }
            }
        }
        return Err(error);
    }
    Ok(format!(
        "applied patch: {} write(s), {} delete(s), {} move(s)",
        writes.len(),
        deletes.len(),
        moves.len()
    ))
}

fn reject_duplicate(seen: &mut Vec<PathBuf>, path: &Path) -> Result<(), String> {
    if seen.iter().any(|existing| existing == path) {
        return Err(format!("duplicate patch path: {}", path.display()));
    }
    seen.push(path.to_path_buf());
    Ok(())
}

fn atomic_write(target: &Path, content: &[u8]) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("target has no parent: {}", target.display()))?;
    if !parent.is_dir() {
        return Err(format!(
            "parent directory does not exist: {}",
            parent.display()
        ));
    }
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "invalid target filename".to_string())?;
    let temp = parent.join(format!(".{name}.harnessos-tmp-{}", std::process::id()));
    fs::write(&temp, content).map_err(|err| format!("write temp: {err}"))?;
    fs::rename(&temp, target).map_err(|err| {
        let _ = fs::remove_file(&temp);
        format!("replace {}: {err}", target.display())
    })
}

const MEMORY_DIR: &str = "/work/.harness/memory";
const MEMORY_MAX_BYTES: usize = 1024 * 1024;

fn memory_path(arguments: &Value) -> Result<std::path::PathBuf, String> {
    let key = arguments
        .get("key")
        .and_then(Value::as_str)
        .ok_or_else(|| "memory key is required".to_string())?;
    if key.is_empty()
        || key.len() > 64
        || !key.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
    {
        return Err("memory key must be 1-64 chars of [A-Za-z0-9._-]".to_string());
    }
    if key == "." || key == ".." {
        return Err("invalid memory key".to_string());
    }
    Ok(Path::new(MEMORY_DIR).join(key))
}

fn memory_write(arguments: &Value) -> Result<String, String> {
    let target = memory_path(arguments)?;
    let content = arguments
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "memory content is required".to_string())?;
    if content.len() > MEMORY_MAX_BYTES {
        return Err(format!("memory content exceeds {MEMORY_MAX_BYTES} bytes"));
    }
    fs::create_dir_all(MEMORY_DIR).map_err(|err| format!("create memory dir: {err}"))?;
    atomic_write(&target, content.as_bytes())?;
    Ok(format!(
        "memory written: {} ({} bytes)",
        target.display(),
        content.len()
    ))
}

fn memory_read(arguments: &Value) -> Result<String, String> {
    let target = memory_path(arguments)?;
    let text = fs::read_to_string(&target)
        .map_err(|err| format!("cannot read memory {}: {err}", target.display()))?;
    Ok(text)
}

fn security_status() -> Result<String, String> {
    let path = "/var/lib/harness/agents/agents.jsonl";
    let mut agents = Vec::new();
    if let Ok(text) = std::fs::read_to_string(path) {
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            agents.push(json!({
                "id": value.pointer("/acb/id").and_then(Value::as_str).unwrap_or(""),
                "state": value.pointer("/acb/state").and_then(Value::as_str).unwrap_or("unknown"),
                "generation": value.pointer("/acb/generation").cloned().unwrap_or(Value::Null),
                "last_error": value.get("last_error").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    Ok(json!({"agents": agents}).to_string())
}

const SCHEDULE_FILE: &str = "/var/lib/harness/schedules.json";

fn schedule_read() -> Vec<Value> {
    std::fs::read_to_string(SCHEDULE_FILE)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.get("schedules").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

fn schedule_store(tasks: &[Value]) -> Result<(), String> {
    std::fs::create_dir_all("/var/lib/harness")
        .map_err(|err| format!("create state dir: {err}"))?;
    atomic_write(
        Path::new(SCHEDULE_FILE),
        json!({"schedules": tasks}).to_string().as_bytes(),
    )
}

fn schedule_create(arguments: &Value, agent: &str) -> Result<String, String> {
    let prompt = arguments
        .get("prompt")
        .and_then(Value::as_str)
        .ok_or_else(|| "schedule.create requires 'prompt'".to_string())?;
    let every_s = arguments
        .get("every_s")
        .and_then(Value::as_u64)
        .ok_or_else(|| "schedule.create requires 'every_s'".to_string())?
        .clamp(1, 86_400);
    let now = crate::observation::now_ms();
    let id = format!("sch-{now}-{}", std::process::id());
    let name = arguments
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("scheduled prompt");
    let task = json!({
        "id": id,
        "name": name,
        "agent": agent,
        "prompt": prompt,
        "every_s": every_s,
        "next_ms": now + every_s * 1000,
        "active": true,
    });
    let mut tasks = schedule_read();
    tasks.push(task.clone());
    schedule_store(&tasks)?;
    Ok(task.to_string())
}

fn schedule_list(agent: &str) -> Result<String, String> {
    let tasks: Vec<Value> = schedule_read()
        .into_iter()
        .filter(|task| agent.is_empty() || task.get("agent").and_then(Value::as_str) == Some(agent))
        .collect();
    Ok(json!({"schedules": tasks}).to_string())
}

fn schedule_delete(arguments: &Value, agent: &str) -> Result<String, String> {
    let id = arguments
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "schedule.delete requires 'id'".to_string())?;
    let before = schedule_read();
    let mut tasks = before.clone();
    tasks.retain(|task| {
        task["id"].as_str() != Some(id)
            || (!agent.is_empty() && task.get("agent").and_then(Value::as_str) != Some(agent))
    });
    if tasks.len() == before.len() {
        return Err(format!("unknown schedule: {id}"));
    }
    schedule_store(&tasks)?;
    Ok(json!({"deleted": id}).to_string())
}

const TEAM_BOARD: &str = "/work/.harness/team/board.json";

fn team_read() -> Result<String, String> {
    match fs::read_to_string(TEAM_BOARD) {
        Ok(text) => Ok(text),
        Err(_) => Ok("{\"tasks\":[]}".to_string()),
    }
}

fn team_write(arguments: &Value) -> Result<String, String> {
    let tasks = arguments
        .get("tasks")
        .and_then(Value::as_array)
        .ok_or_else(|| "team.write requires 'tasks'".to_string())?;
    if tasks.len() > 1000 {
        return Err("team board is limited to 1000 tasks".to_string());
    }
    fs::create_dir_all("/work/.harness/team").map_err(|err| format!("create team dir: {err}"))?;
    let value = json!({ "tasks": tasks, "updated_ms": crate::observation::now_ms() });
    atomic_write(Path::new(TEAM_BOARD), value.to_string().as_bytes())?;
    Ok(value.to_string())
}

const SKILL_ROOTS: [&str; 3] = [
    "/usr/share/harness/skills",
    "/var/lib/harness/skills",
    "/work/.harness/skills",
];

fn skill_name(raw: &str) -> Result<&str, String> {
    if raw.is_empty()
        || raw.len() > 64
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("skill name must be 1-64 chars of [A-Za-z0-9._-]".to_string());
    }
    Ok(raw)
}

fn parse_skill(
    text: &str,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    Vec<String>,
    String,
) {
    let mut tools = Vec::new();
    let mut groups = Vec::new();
    if let Some(rest) = text.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            let header = &rest[..end];
            let body = rest[end + 4..].trim_start().to_string();
            let mut name = None;
            let mut description = None;
            for line in header.lines() {
                if let Some(value) = line.strip_prefix("name:") {
                    name = Some(value.trim().to_string());
                } else if let Some(value) = line.strip_prefix("description:") {
                    description = Some(value.trim().to_string());
                } else if let Some(value) = line.strip_prefix("tools:") {
                    tools = parse_skill_list(value);
                } else if let Some(value) = line.strip_prefix("groups:") {
                    groups = parse_skill_list(value);
                }
            }
            return (name, description, tools, groups, body);
        }
    }
    (None, None, tools, groups, text.to_string())
}

fn parse_skill_list(raw: &str) -> Vec<String> {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(str::trim)
        .filter(|item| {
            !item.is_empty()
                && item.len() <= 64
                && item
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
        .map(ToString::to_string)
        .collect()
}

fn skill_allowed(allowed: Option<&[String]>, name: &str) -> bool {
    match allowed {
        None => true,
        Some(list) => list.iter().any(|entry| entry == "*" || entry == name),
    }
}

fn skill_list(allowed: Option<&[String]>) -> Result<String, String> {
    let mut skills = Vec::new();
    for root in SKILL_ROOTS {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path().join("SKILL.md");
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let (name, description, tools, groups, _) = parse_skill(&text);
            let name = name.unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned());
            if !skill_allowed(allowed, &name) {
                continue;
            }
            skills.push(json!({
                "name": name,
                "description": description.unwrap_or_default(),
                "tools": tools,
                "groups": groups,
            }));
        }
    }
    skills.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({ "skills": skills }).to_string())
}

fn skill_load(arguments: &Value, allowed: Option<&[String]>) -> Result<String, String> {
    let name = arguments
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "skill requires 'name'".to_string())?;
    let name = skill_name(name)?;
    if !skill_allowed(allowed, name) {
        return Err(format!("skill '{name}' is not enabled for this agent"));
    }
    for root in SKILL_ROOTS {
        let path = Path::new(root).join(name).join("SKILL.md");
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let (_, _, tools, groups, body) = parse_skill(&text);
        if body.len() > 64 * 1024 {
            return Err("skill content is too large".to_string());
        }
        if !tools.is_empty() || !groups.is_empty() {
            let mut header = String::from("<!-- harness-skill");
            if !groups.is_empty() {
                header.push_str(&format!(" groups=\"{}\"", groups.join(",")));
            }
            if !tools.is_empty() {
                header.push_str(&format!(" tools=\"{}\"", tools.join(",")));
            }
            header.push_str(" -->\n");
            return Ok(header + &body);
        }
        return Ok(body);
    }
    Err(format!("unknown skill: {name}"))
}

fn pkg_list(_arguments: &Value) -> Result<String, String> {
    let dir = Path::new("/var/lib/harness/manifests");
    let mut packages = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            packages.push(json!({
                "id": entry.path().file_stem().and_then(|stem| stem.to_str()).unwrap_or(""),
                "name": value.pointer("/metadata/name").and_then(Value::as_str).unwrap_or(""),
                "version": value.pointer("/metadata/version").and_then(Value::as_str).unwrap_or(""),
            }));
        }
    }
    Ok(serde_json::to_string(&json!({"packages": packages}))
        .unwrap_or_else(|_| "{\"packages\":[]}".to_string()))
}

fn list(arguments: &Value) -> Result<String, String> {
    let raw_path = arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(WORKSPACE);
    let max = arguments
        .get("max")
        .and_then(Value::as_u64)
        .unwrap_or(200)
        .clamp(1, 1000) as usize;
    let hidden = arguments
        .get("hidden")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (root, target) = canonical_inside(Path::new(raw_path))?;
    if !target.is_dir() {
        return Err(format!("not a directory: {raw_path}"));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(&target)
        .map_err(|err| format!("cannot list {raw_path}: {err}"))?
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !hidden && name.starts_with('.') {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        entries.push(json!({
            "name": name,
            "type": if file_type.is_dir() { "dir" } else if file_type.is_file() { "file" } else { "other" },
            "size": meta.len(),
            "mtime_ms": mtime_ms,
        }));
        if entries.len() >= max {
            break;
        }
    }
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let relative = target.strip_prefix(&root).unwrap_or(&target);
    let text = serde_json::to_string(&json!({
        "path": format!("/{}", relative.display()),
        "entries": entries,
        "truncated": entries.len() >= max,
    }))
    .map_err(|err| err.to_string())?;
    Ok(text)
}

#[allow(dead_code)]
pub fn handle(name: &str, arguments: &Value) -> Result<String, String> {
    handle_with_agent(name, arguments, "")
}

pub fn handle_with_agent(name: &str, arguments: &Value, agent: &str) -> Result<String, String> {
    handle_with_agent_skills(name, arguments, agent, None)
}

pub fn handle_with_agent_skills(
    name: &str,
    arguments: &Value,
    agent: &str,
    skills: Option<&[String]>,
) -> Result<String, String> {
    match name {
        "fs.read" => fs_read(arguments),
        "fs.write" => fs_write(arguments),
        "fs.edit" => fs_edit(arguments),
        "fs.list" => list(arguments),
        "fs.mkdir" => mkdir(arguments),
        "fs.delete" => delete(arguments),
        "fs.move" => move_path(arguments),
        "apply_patch" => apply_patch(arguments),
        "memory.write" => memory_write(arguments),
        "memory.read" => memory_read(arguments),
        "pkg.list" => pkg_list(arguments),
        "skill.list" => skill_list(skills),
        "skill" => skill_load(arguments, skills),
        "team.read" => team_read(),
        "team.write" => team_write(arguments),
        "security.status" => security_status(),
        "schedule.create" => schedule_create(arguments, agent),
        "schedule.list" => schedule_list(agent),
        "schedule.delete" => schedule_delete(arguments, agent),
        "glob" => glob(arguments),
        "grep" => grep(arguments),
        other => Err(format!("unknown file tool '{other}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching() {
        assert!(glob_match(b"*.rs", b"main.rs"));
        assert!(glob_match(b"src/*.rs", b"src/main.rs"));
        assert!(glob_match(b"**/*.rs", b"src/main.rs"));
        assert!(!glob_match(b"*.rs", b"main.c"));
        assert!(glob_match(b"a?c", b"abc"));
    }

    #[test]
    fn skill_allowlist_filters_exact_and_wildcard() {
        assert!(skill_allowed(None, "anything"));
        assert!(skill_allowed(Some(&["*".to_string()]), "anything"));
        let list = vec!["harnessos-basics".to_string()];
        assert!(skill_allowed(Some(&list), "harnessos-basics"));
        assert!(!skill_allowed(Some(&list), "harnessos-app-manager"));
        assert!(!skill_allowed(Some(&[]), "harnessos-basics"));
    }

    #[test]
    fn skill_frontmatter_tools_and_groups_are_parsed() {
        let (_, _, tools, groups, body) = parse_skill(
            "---\nname: demo\ndescription: d\ntools: web.search, http.fetch\ngroups: [web, git]\n---\nBody",
        );
        assert_eq!(tools, vec!["web.search", "http.fetch"]);
        assert_eq!(groups, vec!["web", "git"]);
        assert_eq!(body, "Body");
        assert!(parse_skill_list("bad/name,ok")
            .iter()
            .all(|item| item == "ok"));
    }

    #[test]
    fn path_escape_is_rejected() {
        let err = canonical_inside(Path::new("/etc/passwd")).unwrap_err();
        assert!(err.contains("outside"));
    }
}
