//! `harness.toml` model and parser, shared by harnessd, agentd and tools.
//!
//! Supports exactly what the HarnessOS configuration needs: `[section]` headers,
//! `key = value` pairs with quoted strings, integers, booleans and single-line
//! arrays of strings, and `#` comments outside quotes. Unknown keys are ignored
//! so that newer configs do not break older harnessd builds.
//!
//! We deliberately avoid a full TOML dependency here (ADR-0002): the config
//! surface is small, and the parser is covered by unit tests.

#[derive(Debug, Clone, PartialEq)]
pub struct ModelConfig {
    pub name: String,
    pub path: String,
    pub ctx: u64,
    pub threads: u64,
    pub socket: String,
    /// Upstream URL for the local llama-server profile. It can point at a
    /// native macOS/host llama-server (for example http://10.0.2.2:8081).
    pub local_url: String,
    /// When true, harnessd does not launch the in-guest llama-server; llmgw
    /// proxies the local profile to local_url instead.
    pub external: bool,
    pub mem_budget_mb: u64,
    pub batch_size: u64,
    pub ubatch_size: u64,
    pub parallel: u64,
    pub threads_batch: u64,
    pub flash_attn: String,
    pub load_mode: String,
    pub seed: i64,
    pub temperature: f64,
    pub top_p: f64,
    pub top_k: u64,
    pub repeat_penalty: f64,
    pub repeat_last_n: u64,
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            name: "qwen3-0.6b-local".to_string(),
            path: "/models/model.gguf".to_string(),
            ctx: 4096,
            threads: 2,
            socket: "/run/harness/llm.sock".to_string(),
            local_url: "http://127.0.0.1:8081".to_string(),
            external: false,
            mem_budget_mb: 1536,
            batch_size: 2048,
            ubatch_size: 512,
            parallel: 4,
            threads_batch: 0,
            flash_attn: "auto".to_string(),
            load_mode: "auto".to_string(),
            seed: -1,
            temperature: 0.0,
            top_p: 0.95,
            top_k: 40,
            repeat_penalty: 1.1,
            repeat_last_n: 128,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentConfig {
    pub max_steps: u64,
    pub max_tool_calls: u64,
    pub session_ttl_s: u64,
    pub context_policy: String,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            max_steps: 40,
            max_tool_calls: 20,
            session_ttl_s: 86_400,
            context_policy: "truncate+summarize".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryConfig {
    pub enabled: bool,
    pub mode: String,
    pub l1_tokens: u64,
    pub l2_tokens: u64,
    pub artifact_inline_bytes: u64,
    pub recall_top_k: u64,
    pub eviction: String,
    pub embedding: String,
    pub embedding_path: String,
    pub embedding_url: String,
    pub embedding_ctx: u64,
    pub embedding_threads: u64,
    pub embedding_mem_mb: u64,
    pub team_enabled: bool,
    /// Token-pressure compaction of the live model window.
    pub compaction_enabled: bool,
    /// Trigger when provider-anchored pressure reaches this % of usable window.
    pub compaction_pressure_percent: u64,
    /// Keep this % of the usable window verbatim as the newest tail.
    pub compaction_retain_percent: u64,
    /// Output tokens reserved from the window; 0 = automatic per step.
    pub compaction_reserve_tokens: u64,
    /// Context window override in tokens; 0 = local model.ctx / cloud default.
    pub context_window_tokens: u64,
    /// Deterministic tool-result pruning budgets (characters).
    pub tool_result_threshold_chars: u64,
    pub tool_result_head_chars: u64,
    pub tool_result_tail_chars: u64,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: "full-replay".to_string(),
            l1_tokens: 8_000,
            l2_tokens: 24_000,
            artifact_inline_bytes: 4_000,
            recall_top_k: 8,
            eviction: "lru+score".to_string(),
            embedding: "local".to_string(),
            embedding_path: "/models/embedding.gguf".to_string(),
            embedding_url: "http://127.0.0.1:8082".to_string(),
            embedding_ctx: 512,
            embedding_threads: 2,
            embedding_mem_mb: 512,
            team_enabled: false,
            compaction_enabled: true,
            compaction_pressure_percent: 80,
            compaction_retain_percent: 16,
            compaction_reserve_tokens: 0,
            context_window_tokens: 0,
            tool_result_threshold_chars: 8192,
            tool_result_head_chars: 4096,
            tool_result_tail_chars: 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub wall_ms: u64,
    pub cpu_ms: u64,
    pub tool_calls: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            tokens_in: 200_000,
            tokens_out: 20_000,
            wall_ms: 600_000,
            cpu_ms: 120_000,
            tool_calls: 50,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageConfig {
    /// Byte quota for the /work partition contents (checkpoints are separate).
    pub work_quota_mb: u64,
    pub checkpoint_max_files: usize,
    pub checkpoint_max_bytes: u64,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            work_quota_mb: 512,
            checkpoint_max_files: 50_000,
            checkpoint_max_bytes: 1 << 30,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub hostname: String,
    pub autonomy: String,
    pub console: String,
    pub default_agent: String,
    pub watchdog_s: u64,
    pub model: ModelConfig,
    pub agent: AgentConfig,
    pub memory: MemoryConfig,
    pub budget: Budget,
    pub storage: StorageConfig,
    pub tools_enabled: Vec<String>,
    pub require_approval: Vec<String>,
    /// Operator-pinned tools always visible in the model tool list.
    pub tools_pinned: Vec<String>,
    /// Maximum number of on-demand tools loaded per session above core+pinned.
    pub tools_max_on_demand: usize,
    /// Soft byte budget for the serialized model-facing `tools` array.
    pub tools_scope_budget_bytes: usize,
    pub deny_paths: Vec<String>,
    pub allow_net: Vec<String>,
    pub allow_bash: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hostname: "harnessos".to_string(),
            autonomy: "L1".to_string(),
            console: "ttyS0".to_string(),
            default_agent: "a-assistant".to_string(),
            watchdog_s: 300,
            model: ModelConfig::default(),
            agent: AgentConfig::default(),
            memory: MemoryConfig::default(),
            budget: Budget::default(),
            storage: StorageConfig::default(),
            tools_enabled: vec!["fs.read".to_string(), "calc".to_string()],
            require_approval: vec!["fs.write".to_string()],
            tools_pinned: vec!["todo_write".to_string()],
            tools_max_on_demand: 8,
            tools_scope_budget_bytes: 6000,
            deny_paths: vec!["/etc".to_string(), "/boot".to_string()],
            allow_net: Vec::new(),
            allow_bash: vec!["*".to_string()],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    List(Vec<String>),
}

/// Parse `harness.toml` content.
pub fn parse(text: &str) -> Result<Config, String> {
    let mut config = Config::default();
    let mut section = String::new();

    for (index, raw) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix('[') {
            let name = rest
                .strip_suffix(']')
                .ok_or_else(|| format!("line {line_number}: malformed section header"))?
                .trim();
            if name.is_empty() {
                return Err(format!("line {line_number}: empty section name"));
            }
            section = name.to_string();
            continue;
        }

        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("line {line_number}: expected 'key = value'"))?;
        let key = key.trim();
        if key.is_empty() {
            return Err(format!("line {line_number}: empty key"));
        }
        let value =
            parse_value(value.trim()).map_err(|err| format!("line {line_number}: {err}"))?;
        apply(&mut config, &section, key, &value)
            .map_err(|err| format!("line {line_number}: {err}"))?;
    }

    Ok(config)
}

fn apply(config: &mut Config, section: &str, key: &str, value: &Value) -> Result<(), String> {
    match (section, key) {
        ("system", "hostname") => config.hostname = as_string(value)?,
        ("system", "autonomy") => config.autonomy = as_string(value)?,
        ("system", "console") => config.console = as_string(value)?,
        ("system", "watchdog_s") => config.watchdog_s = as_u64(value)?,
        ("ui", "default_agent") => config.default_agent = as_string(value)?,

        ("model", "name") => config.model.name = as_string(value)?,
        ("model", "path") => config.model.path = as_string(value)?,
        ("model", "ctx") => config.model.ctx = as_u64(value)?,
        ("model", "threads") => config.model.threads = as_u64(value)?,
        ("model", "socket") => config.model.socket = as_string(value)?,
        ("model", "local_url") => {
            let url = as_string(value)?;
            validate_local_url(&url)?;
            config.model.local_url = url;
        }
        ("model", "external") => config.model.external = as_bool(value)?,
        ("model", "mem_budget_mb") => config.model.mem_budget_mb = as_u64(value)?,
        ("model", "batch_size") => config.model.batch_size = as_u64(value)?,
        ("model", "ubatch_size") => config.model.ubatch_size = as_u64(value)?,
        ("model", "parallel") => config.model.parallel = as_u64(value)?,
        ("model", "threads_batch") => config.model.threads_batch = as_u64(value)?,
        ("model", "flash_attn") => {
            config.model.flash_attn = as_choice(value, &["auto", "on", "off"])?
        }
        ("model", "load_mode") => {
            config.model.load_mode = as_choice(
                value,
                &["auto", "none", "mmap", "mlock", "mmap+mlock", "dio"],
            )?
        }
        ("model", "seed") => config.model.seed = as_i64(value)?,
        ("model", "temperature") => config.model.temperature = as_f64(value)?,
        ("model", "top_p") => config.model.top_p = as_f64(value)?,
        ("model", "top_k") => config.model.top_k = as_u64(value)?,
        ("model", "repeat_penalty") => config.model.repeat_penalty = as_f64(value)?,
        ("model", "repeat_last_n") => config.model.repeat_last_n = as_u64(value)?,

        ("agent", "max_steps") => config.agent.max_steps = as_u64(value)?,
        ("agent", "max_tool_calls") => config.agent.max_tool_calls = as_u64(value)?,
        ("agent", "session_ttl_s") => config.agent.session_ttl_s = as_u64(value)?,
        ("agent", "context_policy") => config.agent.context_policy = as_string(value)?,

        ("memory", "enabled") => config.memory.enabled = as_bool(value)?,
        ("memory", "mode") => config.memory.mode = as_choice(value, &["full-replay", "window"])?,
        ("memory", "l1_tokens") => config.memory.l1_tokens = as_u64(value)?,
        ("memory", "l2_tokens") => config.memory.l2_tokens = as_u64(value)?,
        ("memory", "artifact_inline_bytes") => config.memory.artifact_inline_bytes = as_u64(value)?,
        ("memory", "recall_top_k") => config.memory.recall_top_k = as_u64(value)?,
        ("memory", "eviction") => {
            config.memory.eviction = as_choice(value, &["lru", "lru+score", "none"])?
        }
        ("memory", "embedding") => {
            config.memory.embedding = as_choice(value, &["local", "chat-model", "none"])?
        }
        ("memory", "embedding_path") => config.memory.embedding_path = as_string(value)?,
        ("memory", "embedding_url") => {
            let url = as_string(value)?;
            validate_local_url(&url)?;
            config.memory.embedding_url = url;
        }
        ("memory", "embedding_ctx") => config.memory.embedding_ctx = as_u64(value)?,
        ("memory", "embedding_threads") => config.memory.embedding_threads = as_u64(value)?,
        ("memory", "embedding_mem_mb") => config.memory.embedding_mem_mb = as_u64(value)?,
        ("memory", "team_enabled") => config.memory.team_enabled = as_bool(value)?,
        ("memory", "compaction_enabled") => config.memory.compaction_enabled = as_bool(value)?,
        ("memory", "compaction_pressure_percent") => {
            config.memory.compaction_pressure_percent = as_u64(value)?
        }
        ("memory", "compaction_retain_percent") => {
            config.memory.compaction_retain_percent = as_u64(value)?
        }
        ("memory", "compaction_reserve_tokens") => {
            config.memory.compaction_reserve_tokens = as_u64(value)?
        }
        ("memory", "context_window_tokens") => config.memory.context_window_tokens = as_u64(value)?,
        ("memory", "tool_result_threshold_chars") => {
            config.memory.tool_result_threshold_chars = as_u64(value)?
        }
        ("memory", "tool_result_head_chars") => {
            config.memory.tool_result_head_chars = as_u64(value)?
        }
        ("memory", "tool_result_tail_chars") => {
            config.memory.tool_result_tail_chars = as_u64(value)?
        }

        ("budget.default", "tokens_in") => config.budget.tokens_in = as_u64(value)?,
        ("budget.default", "tokens_out") => config.budget.tokens_out = as_u64(value)?,
        ("budget.default", "wall_ms") => config.budget.wall_ms = as_u64(value)?,
        ("budget.default", "cpu_ms") => config.budget.cpu_ms = as_u64(value)?,
        ("budget.default", "tool_calls") => config.budget.tool_calls = as_u64(value)?,

        ("tools", "enabled") => config.tools_enabled = as_list(value)?,
        ("tools", "require_approval") => config.require_approval = as_list(value)?,
        ("tools", "pinned") => config.tools_pinned = as_list(value)?,
        ("storage", "work_quota_mb") => config.storage.work_quota_mb = as_u64(value)?,
        ("storage", "checkpoint_max_files") => {
            config.storage.checkpoint_max_files = as_u64(value)? as usize
        }
        ("storage", "checkpoint_max_bytes") => config.storage.checkpoint_max_bytes = as_u64(value)?,

        ("tools", "max_on_demand") => config.tools_max_on_demand = as_u64(value)? as usize,
        ("tools", "scope_budget_bytes") => {
            config.tools_scope_budget_bytes = as_u64(value)? as usize
        }

        ("policies", "deny_paths") => config.deny_paths = as_list(value)?,
        ("policies", "allow_net") => config.allow_net = as_list(value)?,
        ("policies", "allow_bash") => config.allow_bash = as_list(value)?,

        // Forward compatibility: unknown sections/keys are ignored.
        _ => {}
    }
    Ok(())
}

/// Validate the URL used by the local model profile. The local protocol is
/// plain HTTP in llmgw; keep the path empty so the adapter/health probe can
/// address the same host:port consistently.
pub fn validate_local_url(url: &str) -> Result<(), String> {
    let text = url.trim();
    if text.is_empty() || text.len() > 512 {
        return Err("local_url must be 1..512 characters".to_string());
    }
    let rest = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"))
        .ok_or_else(|| "local_url must start with http:// or https://".to_string())?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if !path.is_empty() && path != "/" {
        return Err("local_url must not contain a path".to_string());
    }
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('?')
        || authority.contains('#')
        || authority.chars().any(char::is_whitespace)
    {
        return Err("local_url has an invalid authority".to_string());
    }
    let (host, port) = if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            return Err("local_url has an invalid IPv6 host".to_string());
        };
        let host = &authority[..=end];
        let suffix = &authority[end + 1..];
        let port = if suffix.is_empty() {
            None
        } else {
            Some(
                suffix
                    .strip_prefix(':')
                    .ok_or_else(|| "local_url has an invalid port".to_string())?,
            )
        };
        (host, port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host, Some(port))
    } else {
        (authority, None)
    };
    if host.is_empty() {
        return Err("local_url has no host".to_string());
    }
    if let Some(port) = port {
        let port: u16 = port
            .parse()
            .map_err(|_| "local_url has an invalid port".to_string())?;
        if port == 0 {
            return Err("local_url port must be > 0".to_string());
        }
    }
    Ok(())
}

/// Normalize a UI/CLI local target (`host:port` or full URL) into the
/// canonical http://host:port form.
pub fn normalize_local_url(input: &str) -> Result<String, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err("local_url must not be empty".to_string());
    }
    let candidate = if text.contains("://") {
        text.to_string()
    } else {
        format!("http://{text}")
    };
    validate_local_url(&candidate)?;
    Ok(candidate)
}

/// Convert local_url into the TCP host:port used by the readiness probe.
pub fn local_url_addr(url: &str) -> Result<String, String> {
    validate_local_url(url)?;
    let text = url.trim();
    let (scheme, rest) = if let Some(rest) = text.strip_prefix("http://") {
        ("http", rest)
    } else {
        ("https", text.strip_prefix("https://").unwrap_or(text))
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.starts_with('[') {
        if let Some(end) = authority.find(']') {
            if authority.len() > end + 1 {
                return Ok(authority.to_string());
            }
            return Ok(format!(
                "{authority}:{}",
                if scheme == "https" { 443 } else { 80 }
            ));
        }
    }
    if authority.contains(':') {
        Ok(authority.to_string())
    } else {
        Ok(format!(
            "{authority}:{}",
            if scheme == "https" { 443 } else { 80 }
        ))
    }
}

fn as_bool(value: &Value) -> Result<bool, String> {
    match value {
        Value::Bool(value) => Ok(*value),
        _ => Err("expected a boolean".to_string()),
    }
}

fn as_string(value: &Value) -> Result<String, String> {
    match value {
        Value::Str(text) => Ok(text.clone()),
        _ => Err("expected a quoted string".to_string()),
    }
}

fn as_u64(value: &Value) -> Result<u64, String> {
    match value {
        Value::Int(number) if *number >= 0 => Ok(*number as u64),
        Value::Int(_) => Err("expected a non-negative integer".to_string()),
        _ => Err("expected an integer".to_string()),
    }
}

fn as_i64(value: &Value) -> Result<i64, String> {
    match value {
        Value::Int(number) => Ok(*number),
        _ => Err("expected an integer".to_string()),
    }
}

fn as_f64(value: &Value) -> Result<f64, String> {
    match value {
        Value::Float(number) => Ok(*number),
        Value::Int(number) => Ok(*number as f64),
        _ => Err("expected a number".to_string()),
    }
}

fn as_choice(value: &Value, allowed: &[&str]) -> Result<String, String> {
    let text = as_string(value)?;
    if !allowed.contains(&text.as_str()) {
        return Err(format!(
            "unsupported value '{text}' (expected {})",
            allowed.join(", ")
        ));
    }
    Ok(text)
}

fn as_list(value: &Value) -> Result<Vec<String>, String> {
    match value {
        Value::List(items) => Ok(items.clone()),
        _ => Err("expected an array of strings".to_string()),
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
                Value::Str(item) => items.push(item),
                _ => return Err("array items must be quoted strings".to_string()),
            }
        }
        return Ok(Value::List(items));
    }
    if let Ok(number) = raw.parse::<i64>() {
        return Ok(Value::Int(number));
    }
    if let Ok(number) = raw.parse::<f64>() {
        if number.is_finite() {
            return Ok(Value::Float(number));
        }
    }
    Err(format!("unsupported value: {raw}"))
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

    fn repo_config() -> &'static str {
        include_str!("../../../harness.toml")
    }

    #[test]
    fn parses_the_repository_config() {
        let config = parse(repo_config()).expect("repo harness.toml must parse");
        assert_eq!(config.hostname, "harnessos");
        assert_eq!(config.autonomy, "L1");
        assert_eq!(config.watchdog_s, 300);
        assert_eq!(config.model.name, "qwen3-0.6b-local");
        assert_eq!(config.model.path, "/models/model.gguf");
        assert_eq!(config.model.ctx, 8192);
        assert_eq!(config.model.mem_budget_mb, 4096);
        assert_eq!(config.model.batch_size, 2048);
        assert_eq!(config.model.ubatch_size, 512);
        assert_eq!(config.model.parallel, 4);
        assert_eq!(config.model.flash_attn, "auto");
        assert_eq!(config.model.load_mode, "auto");
        assert_eq!(config.model.local_url, "http://127.0.0.1:8081");
        assert!(!config.model.external);
        assert_eq!(config.model.seed, -1);
        assert_eq!(config.model.temperature, 0.0);
        assert_eq!(config.model.top_p, 0.95);
        assert_eq!(config.model.repeat_penalty, 1.1);
        assert_eq!(config.model.repeat_last_n, 128);
        assert_eq!(config.budget.tool_calls, 1_000_000_000);
        assert!(config
            .tools_enabled
            .iter()
            .any(|tool| tool == "*" || tool == "fs.read"));
        assert!(config.require_approval.is_empty());
        assert_eq!(config.tools_pinned, vec!["todo_write".to_string()]);
        assert_eq!(config.tools_max_on_demand, 8);
        assert_eq!(config.tools_scope_budget_bytes, 6000);
        assert_eq!(config.deny_paths.len(), 4);
        // Default tool egress is a wildcard (`*`); model endpoints are pinned
        // per profile in the LLM gateway (`allow_host`), not in the tool policy.
        assert!(config.allow_net.iter().any(|entry| entry == "*"));
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let text = "\n# top comment\n[system]\nhostname = \"test\" # trailing\n\n";
        let config = parse(text).unwrap();
        assert_eq!(config.hostname, "test");
    }

    #[test]
    fn comments_inside_strings_are_kept() {
        let text = "[system]\nhostname = \"harness#os\"\n";
        let config = parse(text).unwrap();
        assert_eq!(config.hostname, "harness#os");
    }

    #[test]
    fn defaults_are_used_for_missing_keys() {
        let config = parse("[system]\nhostname = \"mini\"\n").unwrap();
        assert_eq!(config.hostname, "mini");
        assert_eq!(config.model.ctx, 4096);
        assert_eq!(config.model.mem_budget_mb, 1536);
        assert_eq!(config.model.batch_size, 2048);
        assert_eq!(config.model.parallel, 4);
        assert_eq!(config.budget.tokens_in, 200_000);
    }

    #[test]
    fn parses_extended_local_model_settings() {
        let config = parse(
            "[model]\nctx = 8192\ntemperature = 0.2\ntop_p = 0.9\nseed = -7\n             flash_attn = \"on\"\nload_mode = \"mmap+mlock\"\nrepeat_penalty = 1.25\n",
        )
        .unwrap();
        assert_eq!(config.model.temperature, 0.2);
        assert_eq!(config.model.top_p, 0.9);
        assert_eq!(config.model.seed, -7);
        assert_eq!(config.model.flash_attn, "on");
        assert_eq!(config.model.load_mode, "mmap+mlock");
        assert_eq!(config.model.repeat_penalty, 1.25);
        assert!(parse("[model]\nflash_attn = \"maybe\"\n").is_err());
        assert!(parse("[model]\ntemperature = nan\n").is_err());
    }

    #[test]
    fn parses_local_model_host_and_external_mode() {
        let config =
            parse("[model]\nlocal_url = \"http://10.0.2.2:8081\"\nexternal = true\n").unwrap();
        assert_eq!(config.model.local_url, "http://10.0.2.2:8081");
        assert!(config.model.external);
        assert_eq!(
            local_url_addr(&config.model.local_url).unwrap(),
            "10.0.2.2:8081"
        );
        assert_eq!(
            normalize_local_url("10.0.2.2:8081").unwrap(),
            "http://10.0.2.2:8081"
        );
        assert!(parse("[model]\nlocal_url = \"ftp://host\"\n").is_err());
        assert!(parse("[model]\nlocal_url = \"http://host/path\"\n").is_err());
        assert!(parse("[model]\nexternal = \"yes\"\n").is_err());
    }

    #[test]
    fn rejects_malformed_input() {
        assert!(parse("[system\nhostname = \"x\"\n").is_err());
        assert!(parse("hostname\n").is_err());
        assert!(parse("[system]\nhostname = \"unterminated\n").is_err());
        assert!(parse("[system]\nwatchdog_s = \"not a number\"\n").is_err());
    }

    #[test]
    fn ignores_unknown_keys_and_sections() {
        let config = parse("[future]\nkey = \"value\"\n[system]\nhostname = \"x\"\n").unwrap();
        assert_eq!(config.hostname, "x");
    }

    #[test]
    fn random_inputs_do_not_panic() {
        let mut seed: u64 = 0x1234_5678_9abc_def0;
        let iterations: usize = std::env::var("HARNESSOS_FUZZ_ITERATIONS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(300);
        for _ in 0..iterations {
            let mut input = String::new();
            for _ in 0..48 {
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
    fn parses_single_line_arrays() {
        let config = parse("[policies]\ndeny_paths = [\"/etc\", \"/boot\"]\n").unwrap();
        assert_eq!(
            config.deny_paths,
            vec!["/etc".to_string(), "/boot".to_string()]
        );
    }
    #[test]
    fn parses_memory_compaction_settings() {
        let config = parse(
            "[memory]\ncompaction_enabled = false\ncompaction_pressure_percent = 70\ncompaction_retain_percent = 10\ncompaction_reserve_tokens = 1024\ncontext_window_tokens = 64000\ntool_result_threshold_chars = 4096\ntool_result_head_chars = 2048\ntool_result_tail_chars = 512\n",
        )
        .expect("parse");
        assert!(!config.memory.compaction_enabled);
        assert_eq!(config.memory.compaction_pressure_percent, 70);
        assert_eq!(config.memory.compaction_retain_percent, 10);
        assert_eq!(config.memory.compaction_reserve_tokens, 1024);
        assert_eq!(config.memory.context_window_tokens, 64000);
        assert_eq!(config.memory.tool_result_threshold_chars, 4096);
        assert_eq!(config.memory.tool_result_head_chars, 2048);
        assert_eq!(config.memory.tool_result_tail_chars, 512);
    }
}
