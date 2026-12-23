//! Minimal parser for `.tool` manifests (`tool.toml`).
//!
//! The manifest is a small TOML subset: top-level keys, `[permissions]`,
//! `[limits]`, strings, integers, booleans and single-line string arrays.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolManifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub exec: PathBuf,
    pub transport: String,
    pub schema: Option<PathBuf>,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub net: bool,
    pub mem_mb: u64,
    pub cpu_ms: u64,
    pub pids: u64,
    pub fsize_mb: u64,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    List(Vec<String>),
}

impl ToolManifest {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        parse(&text)
    }

    /// Executable path adjusted to the package directory.
    ///
    /// System tools keep their absolute `/usr/lib/harness/tools/<name>/<bin>`
    /// path; runtime-installed tools live in `/var/lib/harness/tools` and reuse
    /// the binary name from the manifest.
    pub fn exec_in(&self, dir: &Path) -> PathBuf {
        if self.exec.starts_with(dir) {
            return self.exec.clone();
        }
        let filename = self
            .exec
            .file_name()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("tool"));
        dir.join(filename)
    }
}

pub fn parse(text: &str) -> Result<ToolManifest, String> {
    let mut name = String::new();
    let mut version = String::new();
    let mut description = String::new();
    let mut exec: Option<PathBuf> = None;
    let mut transport = "stdio".to_string();
    let mut schema: Option<PathBuf> = None;
    let mut read = Vec::new();
    let mut write = Vec::new();
    let mut net = false;
    let mut mem_mb = 64u64;
    let mut cpu_ms = 2000u64;
    let mut pids = 4u64;
    let mut fsize_mb = 8u64;
    let mut timeout_ms = 15_000u64;
    let mut section = String::new();

    for (index, raw) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let header = rest
                .strip_suffix(']')
                .ok_or_else(|| format!("line {line_number}: malformed section"))?;
            section = header.trim().to_string();
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("line {line_number}: expected 'key = value'"))?;
        let key = key.trim();
        let value =
            parse_value(value.trim()).map_err(|err| format!("line {line_number}: {err}"))?;

        match (section.as_str(), key) {
            ("", "name") => name = string(value)?,
            ("", "version") => version = string(value)?,
            ("", "description") => description = string(value)?,
            ("", "exec") => exec = Some(PathBuf::from(string(value)?)),
            ("", "transport") => transport = string(value)?,
            ("", "schema") => schema = Some(PathBuf::from(string(value)?)),
            ("permissions", "read") => read = paths(value)?,
            ("permissions", "write") => write = paths(value)?,
            ("permissions", "net") => {
                net = match value {
                    Value::Bool(flag) => flag,
                    Value::List(items) => !items.is_empty(),
                    _ => return Err("permissions.net must be false or an array".to_string()),
                }
            }
            ("limits", "mem_mb") => mem_mb = positive(value)?,
            ("limits", "cpu_ms") => cpu_ms = positive(value)?,
            ("limits", "pids") => pids = positive(value)?,
            ("limits", "fsize_mb") => fsize_mb = positive(value)?,
            ("limits", "timeout_ms") => timeout_ms = positive(value)?,
            _ => {}
        }
    }

    let exec = exec.ok_or("missing required key 'exec'")?;
    if name.is_empty() {
        return Err("missing required key 'name'".to_string());
    }
    validate_name(&name)?;
    // MCP tools are namespaced as mcp.<server>.<tool>; a dot in the server
    // name would make grants and calls ambiguous, so it is rejected.
    if transport == "mcp" && name.contains('.') {
        return Err(format!(
            "invalid MCP server name '{name}': dots are not allowed"
        ));
    }
    if version.is_empty() {
        return Err("missing required key 'version'".to_string());
    }
    if description.is_empty() {
        return Err("missing required key 'description'".to_string());
    }
    if !exec.is_absolute() {
        return Err("exec must be an absolute path".to_string());
    }

    Ok(ToolManifest {
        name,
        version,
        description,
        exec,
        transport,
        schema,
        read,
        write,
        net,
        mem_mb,
        cpu_ms,
        pids,
        fsize_mb,
        timeout_ms,
    })
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .chars()
            .next()
            .map(|character| character.is_ascii_lowercase())
            .unwrap_or(false)
        || !name.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '_'
                || character == '-'
                || character == '.'
        })
    {
        return Err(format!("invalid tool name: {name}"));
    }
    Ok(())
}

fn string(value: Value) -> Result<String, String> {
    match value {
        Value::Str(text) => Ok(text),
        _ => Err("expected a quoted string".to_string()),
    }
}

fn positive(value: Value) -> Result<u64, String> {
    match value {
        Value::Int(number) if number > 0 => Ok(number as u64),
        _ => Err("expected a positive integer".to_string()),
    }
}

fn paths(value: Value) -> Result<Vec<PathBuf>, String> {
    match value {
        Value::List(items) => Ok(items.into_iter().map(PathBuf::from).collect()),
        _ => Err("expected an array of paths".to_string()),
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (index, character) in line.char_indices() {
        match character {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..index],
            _ => {}
        }
    }
    line
}

fn parse_value(raw: &str) -> Result<Value, String> {
    if raw.is_empty() {
        return Err("empty value".to_string());
    }
    if raw.starts_with('"') {
        if raw.len() < 2 || !raw.ends_with('"') {
            return Err("unterminated string".to_string());
        }
        return Ok(Value::Str(raw[1..raw.len() - 1].to_string()));
    }
    match raw {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if raw.starts_with('[') {
        if !raw.ends_with(']') {
            return Err("unterminated array".to_string());
        }
        let mut items = Vec::new();
        for part in split_list(&raw[1..raw.len() - 1])? {
            if part.is_empty() {
                continue;
            }
            match parse_value(part)? {
                Value::Str(text) => items.push(text),
                _ => return Err("array items must be quoted strings".to_string()),
            }
        }
        return Ok(Value::List(items));
    }
    raw.parse::<i64>()
        .map(Value::Int)
        .map_err(|_| format!("unsupported value: {raw}"))
}

fn split_list(inner: &str) -> Result<Vec<&str>, String> {
    let mut items = Vec::new();
    let mut in_quotes = false;
    let mut start = 0;
    for (index, character) in inner.char_indices() {
        match character {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                items.push(inner[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    if in_quotes {
        return Err("unterminated string in array".to_string());
    }
    items.push(inner[start..].trim());
    Ok(items.into_iter().filter(|item| !item.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_calc_manifest() {
        let manifest = parse(include_str!("../../../tools/calc/tool.toml")).expect("calc manifest");
        assert_eq!(manifest.name, "calc");
        assert_eq!(manifest.version, "0.1.0");
        assert_eq!(manifest.transport, "stdio");
        assert!(!manifest.net);
        assert_eq!(manifest.mem_mb, 32);
        assert_eq!(
            manifest.exec_in(Path::new("/var/lib/harness/tools/calc")),
            PathBuf::from("/var/lib/harness/tools/calc/calc")
        );
    }

    #[test]
    fn rejects_mcp_server_names_with_dots() {
        let manifest = include_str!("../../../tools/mcp-demo/tool.toml")
            .replace("name = \"mcp-demo\"", "name = \"mcp.demo\"");
        let error = parse(&manifest).unwrap_err();
        assert!(error.contains("dots are not allowed"), "{error}");
        parse(include_str!("../../../tools/mcp-demo/tool.toml")).expect("mcp-demo manifest");
    }

    #[test]
    fn parses_fs_read_permissions() {
        let manifest =
            parse(include_str!("../../../tools/example-fs-read/tool.toml")).expect("fs.read");
        assert_eq!(manifest.name, "fs.read");
        assert_eq!(manifest.read, vec![PathBuf::from("/work")]);
        assert!(manifest.write.is_empty());
        assert!(!manifest.net);
    }

    #[test]
    fn random_inputs_do_not_panic() {
        let mut seed: u64 = 0x0bad_f00d_1234_5678;
        let iterations: usize = std::env::var("HARNESSOS_FUZZ_ITERATIONS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(300);
        for _ in 0..iterations {
            let mut input = String::new();
            for _ in 0..64 {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let byte = ((seed >> 33) % 95) as u8 + 32;
                input.push(byte as char);
            }
            let _ = parse(&input);
        }
    }

    #[test]
    fn rejects_invalid_manifests() {
        assert!(parse(
            "name = \"Bad Name\"\nversion = \"1\"\ndescription = \"x\"\nexec = \"/x\"\n"
        )
        .is_err());
        assert!(parse("name = \"ok\"\nversion = \"1\"\ndescription = \"x\"\n").is_err());
        assert!(
            parse("name = \"ok\"\nversion = \"1\"\ndescription = \"x\"\nexec = \"rel\"\n").is_err()
        );
    }
}
