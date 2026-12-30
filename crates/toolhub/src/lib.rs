//! Typed native tool definitions for the HarnessOS agent pipeline.
//!
//! A0 contract: every built-in tool has one machine-readable definition
//! (name, description, JSON Schema, permissions, approval, type, timeout and
//! concurrency). The model-facing prompt and the pre-execution validator are
//! both derived from this table instead of keeping separate one-line strings.
//!
//! External `.tool`/MCP commands keep their own manifest/schema. An unknown
//! name is therefore allowed here; the external manifest owns validation.

use serde_json::{json, Map, Value};

/// What kind of capability backs the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolType {
    /// In-process function or a sandboxed `.tool` binary.
    Function,
    /// External API/tool bridge (for example `http.fetch`).
    Extension,
    /// Structured data store.
    Datastore,
}

impl ToolType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Extension => "extension",
            Self::Datastore => "datastore",
        }
    }
}

/// Declared filesystem/network permissions. Enforcement still belongs to
/// `policy`/`toold`; this is the single source for prompt/policy metadata.
#[derive(Debug, Clone, Copy)]
pub struct ToolPermissions {
    pub read: &'static [&'static str],
    pub write: &'static [&'static str],
    pub net: &'static [&'static str],
}

/// One built-in tool definition (A0 contract).
#[derive(Debug, Clone, Copy)]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    /// Russian/English search keywords for tool.search (not duplicated in descriptions).
    pub keywords: &'static [&'static str],
    /// JSON Schema for model arguments, as a compact JSON document.
    pub input_schema: &'static str,
    /// Optional canonical output schema. Legacy tools leave this `None`;
    /// every new tool must declare one (A2+).
    pub output_schema: Option<&'static str>,
    pub permissions: ToolPermissions,
    pub requires_approval: bool,
    pub tool_type: ToolType,
    pub timeout_ms: u64,
    pub concurrency_safe: bool,
}

impl ToolDefinition {
    /// Catalog group used by the deterministic router and UI.
    pub fn group(&self) -> &'static str {
        group(self.name)
    }

    /// One-line catalog summary.
    pub fn summary(&self) -> String {
        summary_of(self.description)
    }

    /// Russian/English routing terms for this tool's group.
    pub fn router_terms(&self) -> &'static [&'static str] {
        group_terms(self.group())
    }
}

const NONE_PATHS: &[&str] = &[];
const WORK: &[&str] = &["/work"];

const P_WORK: ToolPermissions = ToolPermissions {
    read: WORK,
    write: WORK,
    net: NONE_PATHS,
};
const P_READ_WORK: ToolPermissions = ToolPermissions {
    read: WORK,
    write: NONE_PATHS,
    net: NONE_PATHS,
};
const P_NET: ToolPermissions = ToolPermissions {
    read: NONE_PATHS,
    write: NONE_PATHS,
    net: &[],
};

/// One table for native definitions. Keep this sorted by name group: the
/// model-facing order and `harness.toml` order are independent.
pub const DEFINITIONS: &[ToolDefinition] = &[
    ToolDefinition {
        name: "fs.read",
        description: "Read a UTF-8 file under /work with an optional line window.",
        keywords: &["файл", "прочитай", "читать", "file", "read", "open"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"offset":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1}},"required":["path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_READ_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "fs.write",
        description: "Create or replace a file under /work. Requires approval.",
        keywords: &["файл", "запиши", "записать", "создать", "file", "write", "create", "save"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"},"expected_version":{"type":"string"}},"required":["path","content"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "fs.edit",
        description: "Replace one exact substring in a /work file. Requires approval.",
        keywords: &["файл", "редактируй", "измени", "замени", "edit", "replace", "modify"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"old_string":{"type":"string"},"new_string":{"type":"string"},"expected_version":{"type":"string"}},"required":["path","old_string","new_string"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "fs.list",
        description: "List a directory under /work with names, types, sizes and mtimes.",
        keywords: &["файл", "список", "директория", "list", "dir", "files"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"max":{"type":"integer","minimum":1,"maximum":1000},"hidden":{"type":"boolean"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_READ_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "fs.mkdir",
        description: "Create a directory under /work. Requires approval.",
        keywords: &["папка", "директория", "создай", "mkdir", "directory", "folder"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"parents":{"type":"boolean"}},"required":["path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "fs.delete",
        description: "Delete a file or directory under /work. Requires approval.",
        keywords: &["файл", "удали", "удалить", "delete", "remove"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"recursive":{"type":"boolean"}},"required":["path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "fs.move",
        description: "Move a file or directory under /work. Requires approval.",
        keywords: &["файл", "перемести", "переименуй", "move", "rename"],
        input_schema: r#"{"type":"object","properties":{"from":{"type":"string"},"to":{"type":"string"},"overwrite":{"type":"boolean"}},"required":["from","to"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "apply_patch",
        description: "Apply an atomic add/update/delete/move patch under /work. Requires approval.",
        keywords: &["патч", "изменения", "patch", "apply", "diff", "edit"],
        input_schema: r#"{"type":"object","properties":{"operations":{"type":"array","items":{"type":"object","properties":{"op":{"type":"string"},"path":{"type":"string"},"content":{"type":"string"},"old_string":{"type":"string"},"new_string":{"type":"string"},"replace_all":{"type":"boolean"},"from":{"type":"string"},"to":{"type":"string"},"overwrite":{"type":"boolean"}},"required":["op"],"additionalProperties":false}}},"required":["operations"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "memory.write",
        description: "Write a durable key/value note (key+content) or a hierarchical memory cell (scope/type/content).",
        keywords: &["память", "запомни", "записать", "memory", "remember", "note"],
        input_schema: r#"{"type":"object","properties":{"key":{"type":"string"},"content":{},"scope":{"enum":["session","agent","team","os"]},"type":{"type":"string"},"score":{"type":"number"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "memory.read",
        description: "Read a durable key/value memory note (key), a hierarchical memory cell (cell_id), or a stored artifact (artifact digest).",
        keywords: &["память", "вспомни", "прочитай", "memory", "recall", "read"],
        input_schema: r#"{"type":"object","properties":{"key":{"type":"string"},"cell_id":{"type":"string"},"artifact":{"type":"string"},"scope":{"enum":["session","agent","team","os"]}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "memory.search",
        description: "Search the agent's hierarchical session memory (facts, decisions, tasks) by text.",
        keywords: &["память", "поиск", "memory", "search"],
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string"},"scope":{"enum":["session","agent","team","os"]},"limit":{"type":"integer","minimum":1,"maximum":64}},"required":["query"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "memory.recall",
        description: "Recall active goals and relevant hierarchical memory cells for this session.",
        keywords: &["память", "вспомни", "memory", "recall"],
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string"},"scope":{"enum":["session","agent","team","os"]},"k":{"type":"integer","minimum":1,"maximum":64}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "skill.list",
        description: "List available skills (name and description).",
        keywords: &["навык", "скилл", "список", "skill", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "skill",
        description: "Load the full instructions of a skill by name.",
        keywords: &["навык", "скилл", "инструкция", "skill", "instructions"],
        input_schema: r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "goal.set",
        description: "Set the current session objective and optional round budget.",
        keywords: &["цель", "задача", "goal", "objective", "set"],
        input_schema: r#"{"type":"object","properties":{"objective":{"type":"string"},"max_rounds":{"type":"integer"}},"required":["objective"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "goal.status",
        description: "Read the current session goal.",
        keywords: &["цель", "статус", "goal", "status"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "goal.clear",
        description: "Clear the current session goal.",
        keywords: &["цель", "очистить", "goal", "clear"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "team.read",
        description: "Read the shared team task board.",
        keywords: &["команда", "задачи", "team", "read", "board"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "team.write",
        description: "Replace the shared team task board.",
        keywords: &["команда", "задачи", "team", "write", "board"],
        input_schema: r#"{"type":"object","properties":{"tasks":{"type":"array"}},"required":["tasks"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "schedule.create",
        description: "Create a recurring prompt schedule for the assistant.",
        keywords: &["расписание", "таймер", "schedule", "timer", "cron"],
        input_schema: r#"{"type":"object","properties":{"prompt":{"type":"string"},"every_s":{"type":"integer"},"name":{"type":"string"}},"required":["prompt","every_s"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "schedule.list",
        description: "List recurring prompt schedules.",
        keywords: &["расписание", "список", "schedule", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "schedule.delete",
        description: "Delete a recurring prompt schedule.",
        keywords: &["расписание", "удали", "schedule", "delete"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "storage.status",
        description: "Report checkpoint and /work storage status.",
        keywords: &["хранилище", "статус", "storage", "status", "checkpoint"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "storage.list",
        description: "List checkpoints.",
        keywords: &["хранилище", "список", "чекпоинт", "storage", "list", "checkpoints"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "storage.checkpoint",
        description: "Create a checkpoint of /work.",
        keywords: &["хранилище", "чекпоинт", "сохрани", "storage", "checkpoint", "backup"],
        input_schema: r#"{"type":"object","properties":{"name":{"type":"string"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "storage.cleanup",
        description: "Remove old checkpoints, keeping the newest N.",
        keywords: &["хранилище", "очистка", "storage", "cleanup", "prune"],
        input_schema: r#"{"type":"object","properties":{"keep":{"type":"integer"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "storage.restore",
        description: "Restore a checkpoint into /work. Requires approval.",
        keywords: &["хранилище", "восстанови", "storage", "restore", "rollback"],
        input_schema: r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "audit.verify",
        description: "Verify the audit hash chain.",
        keywords: &["аудит", "проверка", "audit", "verify"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "audit.tail",
        description: "Read the last audit events.",
        keywords: &["аудит", "журнал", "audit", "tail", "log"],
        input_schema: r#"{"type":"object","properties":{"limit":{"type":"integer"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "audit.rotate",
        description: "Rotate the audit log and start a new chain.",
        keywords: &["аудит", "ротация", "audit", "rotate"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "audit.export",
        description: "Export the audit log as JSON.",
        keywords: &["аудит", "экспорт", "audit", "export"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "security.freeze",
        description: "Freeze a child agent. Requires approval.",
        keywords: &["безопасность", "заморозить", "агент", "security", "freeze"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "security.resume",
        description: "Resume a frozen child agent. Requires approval.",
        keywords: &["безопасность", "разморозить", "агент", "security", "resume"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "security.revoke",
        description: "Revoke and terminate a child agent. Requires approval.",
        keywords: &["безопасность", "отозвать", "агент", "security", "revoke"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "security.status",
        description: "Report registered agents and their security state.",
        keywords: &["безопасность", "статус", "агенты", "security", "status"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "update.status",
        description: "Report active root, kernel and staged update artifacts.",
        keywords: &["обновление", "статус", "версия", "update", "status"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "update.list",
        description: "List staged update artifacts.",
        keywords: &["обновление", "список", "версия", "update", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "update.verify",
        description: "Compute the SHA-256 of an update artifact under /work.",
        keywords: &["обновление", "проверка", "хэш", "update", "verify", "hash"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 300_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "glob",
        description: "Find files under /work by shell-style glob.",
        keywords: &["файлы", "шаблон", "найди", "glob", "files", "find"],
        input_schema: r#"{"type":"object","properties":{"pattern":{"type":"string"},"path":{"type":"string"},"max":{"type":"integer","minimum":1}},"required":["pattern"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_READ_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "grep",
        description: "Search text files under /work by substring/regex.",
        keywords: &["файлы", "поиск", "текст", "grep", "search", "regex"],
        input_schema: r#"{"type":"object","properties":{"pattern":{"type":"string"},"path":{"type":"string"},"glob":{"type":"string"},"case_insensitive":{"type":"boolean"},"max":{"type":"integer","minimum":1}},"required":["pattern"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_READ_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "bash",
        description: "Run one bash command under /work; persistent uses a PTY. Requires approval.",
        keywords: &["команда", "терминал", "shell", "bash", "command", "run"],
        input_schema: r#"{"type":"object","properties":{"command":{"type":"string"},"run_in_background":{"type":"boolean"},"persistent":{"type":"boolean"}},"required":["command"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "shell_close",
        description: "Close the session's persistent shell.",
        keywords: &["терминал", "закрыть", "shell", "close"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "shell_list",
        description: "List live persistent shells in this toold.",
        keywords: &["терминал", "список", "shell", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "shell_signal",
        description: "Send INT/TERM/KILL to the persistent shell.",
        keywords: &["терминал", "сигнал", "shell", "signal"],
        input_schema: r#"{"type":"object","properties":{"signal":{"type":"string"}},"required":["signal"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "shell_resize",
        description: "Resize the persistent PTY shell.",
        keywords: &["терминал", "размер", "shell", "resize"],
        input_schema: r#"{"type":"object","properties":{"cols":{"type":"integer","minimum":1},"rows":{"type":"integer","minimum":1}},"required":["cols","rows"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "job_output",
        description: "Read a background job output.",
        keywords: &["задача", "фон", "вывод", "job", "background", "output"],
        input_schema: r#"{"type":"object","properties":{"job_id":{"type":"string"},"wait":{"type":"boolean"},"timeout_ms":{"type":"integer","minimum":0}},"required":["job_id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "job_list",
        description: "List background jobs.",
        keywords: &["задача", "фон", "список", "job", "background", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "job_kill",
        description: "Stop a background job.",
        keywords: &["задача", "фон", "останови", "job", "background", "kill"],
        input_schema: r#"{"type":"object","properties":{"job_id":{"type":"string"}},"required":["job_id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "calc",
        description: "Evaluate an arithmetic expression.",
        keywords: &["калькулятор", "посчитай", "вычисли", "calc", "calculator", "math"],
        input_schema: r#"{"type":"object","properties":{"expression":{"type":"string"}},"required":["expression"],"additionalProperties":false}"#,
        output_schema: Some(r#"{"type":"string"}"#),
        permissions: ToolPermissions {
            read: NONE_PATHS,
            write: NONE_PATHS,
            net: NONE_PATHS,
        },
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "http.fetch",
        description: "Fetch an allowlisted URL with GET/POST, headers, body/form/json and response headers/cookies. Carries cookies across same-origin redirects. Requires approval.",
        keywords: &["интернет", "сайт", "запрос", "http", "fetch", "url", "web"],
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string"},"method":{"type":"string","enum":["GET","POST","PUT","PATCH","DELETE","HEAD"]},"headers":{"type":"object","additionalProperties":{"type":"string"}},"body":{"type":"string"},"form":{"type":"object","additionalProperties":{"type":"string"}},"json":{"type":"object"}},"required":["url"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NET,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 60_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "http.download",
        description: "Download an allowlisted URL into /work with a byte quota and SHA-256. Requires approval.",
        keywords: &["скачай", "файл", "интернет", "download", "http", "url"],
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string"},"path":{"type":"string"},"max_bytes":{"type":"integer","minimum":1,"maximum":268435456},"sha256":{"type":"string"},"overwrite":{"type":"boolean"}},"required":["url","path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NET,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "git.fetch",
        description: "Fetch a repository snapshot archive into /work with safe extraction. Requires approval.",
        keywords: &["git", "репозиторий", "github", "clone", "fetch"],
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string"},"ref":{"type":"string"},"path":{"type":"string"},"max_bytes":{"type":"integer","minimum":1,"maximum":268435456},"sha256":{"type":"string"},"overwrite":{"type":"boolean"}},"required":["url","path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NET,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "web.search",
        description: "Search the web through the root web search provider. Requires approval.",
        keywords: &["интернет", "поиск", "поищи", "найди", "web", "search", "internet"],
        input_schema: r#"{"type":"object","properties":{"queries":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":10},"max_results":{"type":"integer","minimum":1,"maximum":10}},"required":["queries"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NET,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 60_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "net.ping",
        description: "TCP-ping an allowlisted http(s) URL and report latency.",
        keywords: &["сеть", "пинг", "network", "ping", "latency"],
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string"},"count":{"type":"integer","minimum":1,"maximum":5},"timeout_ms":{"type":"integer","minimum":100,"maximum":5000}},"required":["url"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NET,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "session.search",
        description: "Search the current session transcript for a case-insensitive substring.",
        keywords: &["история", "сессия", "поиск", "session", "history", "search"],
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":50}},"required":["query"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "todo_write",
        description: "Replace the current task checklist for this session.",
        keywords: &["задачи", "план", "список", "todo", "tasks", "plan"],
        input_schema: r#"{"type":"object","properties":{"todos":{"type":"array","items":{"type":"object","properties":{"content":{"type":"string"},"status":{"type":"string"}},"required":["content","status"],"additionalProperties":false}}},"required":["todos"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "ui.update",
        description: "Update the agent's A2UI application surface. Messages must be valid A2UI 1.0 envelopes.",
        keywords: &["интерфейс", "окно", "виджет", "ui", "update", "widget"],
        input_schema: r#"{"type":"object","properties":{"messages":{"type":"array","minItems":1,"maxItems":16,"items":{"type":"object"}}},"required":["messages"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "ask_user",
        description: "Ask the user a question and end the current run; the answer arrives as the next message.",
        keywords: &["спроси", "пользователь", "вопрос", "ask", "user", "question"],
        input_schema: r#"{"type":"object","properties":{"question":{"type":"string"},"options":{"type":"array","items":{"type":"string"}}},"required":["question"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "tool.search",
        description: "Search the allowed tool catalog by task or capability and return compact names, summaries and parameters. Hits are loaded for the next model step unless load=false.",
        keywords: &["инструмент", "поиск", "найди", "tool", "search", "catalog"],
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string","minLength":1},"limit":{"type":"integer","minimum":1,"maximum":10},"load":{"type":"boolean"}},"required":["query"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "tool.load",
        description: "Make selected tools from the allowed catalog available on the next model step.",
        keywords: &["инструмент", "загрузи", "подключи", "tool", "load", "enable"],
        input_schema: r#"{"type":"object","properties":{"names":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":8}},"required":["names"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "agent.wait",
        description: "Wait for a child agent to reach a terminal state.",
        keywords: &["агент", "ждать", "wait", "agent"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"},"timeout_ms":{"type":"integer","minimum":1,"maximum":300000}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 320_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "agent.interrupt",
        description: "Interrupt/stop a child agent.",
        keywords: &["агент", "прервать", "interrupt", "agent"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        // Lifecycle control over the caller's own child (like agent.stop/wait):
        // stopping a runaway child must not require a human approver.
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "pkg.list",
        description: "List installed signed agent packages.",
        keywords: &["пакет", "список", "package", "pkg", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "pkg.install",
        description: "Verify and install a signed OCI agent package under /work. Requires approval.",
        keywords: &["пакет", "установить", "package", "pkg", "install"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "dev.build",
        description: "Build a tool, runtime or independent app from source in an isolated build sandbox with full network; requires developer policy and Full Access approval.",
        keywords: &["сборка", "компиляция", "build", "compile", "developer", "разработка"],
        input_schema: r#"{"type":"object","properties":{"source_dir":{"type":"string"},"kind":{"enum":["agent","tool","runtime"]},"name":{"type":"string"},"version":{"type":"string"},"command":{"type":"string"}},"required":["source_dir"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 330_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "dev.install",
        description: "Install (or rollback by name) a signed tool, runtime or independent application bundle under /work in user-scope /var/lib/harness. Requires developer policy and approval.",
        keywords: &["установить", "приложение", "install", "package", "developer", "runtime", "tool", "rollback", "откат"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"action":{"enum":["install","rollback"]},"kind":{"enum":["agent","tool","runtime"]},"name":{"type":"string"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "pkg.sign",
        description: "Sign a built package under /work with the agent's scoped signing key through the root signing service. Requires developer policy and approval.",
        keywords: &["подпись", "подписать", "sign", "package", "пакет"],
        input_schema: r#"{"type":"object","properties":{"kind":{"enum":["agent","tool","runtime"]},"path":{"type":"string"}},"required":["kind","path"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "agent.list",
        description: "List child agents visible to this assistant.",
        keywords: &["агент", "список", "agent", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Function,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "agent.define",
        description: "Define and install a new agent from a draft. The OS compiles the draft against your own capabilities (tools, paths, network, runtimes, services, schedule, dependencies, model, resources), signs it with the OS-local T3 key and asks the operator for approval; nothing is created until approved. Returns {id, digest, spawnable}. Use agent.spawn to start it. You cannot request exposure=user: an operator promotes agents explicitly.",
        keywords: &["агент", "приложение", "прилож", "создать", "определить", "blueprint", "ui", "app", "application", "agent", "define", "create", "spawn"],
        // Compact on purpose: the full draft schema ships in
        // schemas/agent-draft.schema.json for the GUI/docs, but the model
        // context is small (2048 tokens on the local profile).
        input_schema: r#"{"type":"object","properties":{"name":{"type":"string"},"goal":{"type":"string"},"tools":{"type":"array","items":{"type":"string"}},"paths":{"type":"array","items":{"type":"string"}},"network":{"type":"array","items":{"oneOf":[{"type":"string"},{"type":"object","properties":{"host":{"type":"string"},"port":{"type":"integer"},"proto":{"enum":["tcp","udp"]}},"required":["host","port"],"additionalProperties":false}]}},"runtimes":{"type":"array","items":{"oneOf":[{"type":"string"},{"type":"object","properties":{"name":{"type":"string"},"version":{"type":"string"}},"required":["name"],"additionalProperties":false}]}},"services":{"type":"array","items":{"type":"object"}},"schedule":{"type":"array","items":{"type":"object","properties":{"every_s":{"type":"integer","minimum":30,"maximum":86400},"prompt":{"type":"string","minLength":8,"maxLength":2048},"enabled":{"type":"boolean"}},"required":["every_s","prompt"],"additionalProperties":false}},"dependencies":{"type":"array","items":{"type":"object","properties":{"kind":{"enum":["agent","tool","runtime"]},"name":{"type":"string"},"version":{"type":"string"}},"required":["kind","name"],"additionalProperties":false}},"model":{"type":"object"},"limits":{"type":"object"},"exposure":{"type":"string","enum":["none","user","ipc"]},"lifecycle":{"enum":["ephemeral","persistent"]},"thinking":{"type":["boolean","null"]},"spawn":{"type":"boolean"},"window":{"type":"object","properties":{"chat":{"type":"boolean"},"sidebar":{"type":"boolean"}},"additionalProperties":false},"access":{"type":"string","enum":["read-only","workspace","full"]},"icon":{"type":"object"},"ui":{"type":"object","description":"Optional app UI. A2UI 1.0: {protocol:'a2ui/1.0',catalog:'harnessos/basic/v1',messages,sidebar_messages,widget_messages,sources,actions}; sources require http.fetch. MCP App: {protocol:'mcp-app/1',entry,assets}."}},"required":["name","goal"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "app.list",
        description: "List installed apps and available packages from the trusted package directory; includes update availability and permissions summary.",
        keywords: &["приложение", "список", "app", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "app.search",
        description: "Search available packages by name, version, vendor or description.",
        keywords: &["приложение", "поиск", "app", "search"],
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "app.show",
        description: "Show package/installed app details: version, description, digest, permissions (tools/paths), UI protocol and update state.",
        keywords: &["приложение", "показать", "app", "show", "info"],
        input_schema: r#"{"type":"object","properties":{"name":{"type":"string"},"id":{"type":"string"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "app.check-updates",
        description: "List available package updates for installed apps.",
        keywords: &["приложение", "обновление", "app", "updates", "check"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "app.verify",
        description: "Read-only preflight for an app draft, installed app id, or package/local-bundle path. Returns capabilities, tools, paths, UI protocol and validation errors; nothing is installed or signed.",
        keywords: &["приложение", "проверка", "app", "verify", "validate"],
        input_schema: r#"{"type":"object","properties":{"draft":{"type":"object"},"id":{"type":"string"},"name":{"type":"string"},"path":{"type":"string"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "app.pack",
        description: "Pack an installed app. format=local creates a local T3 bundle signed by the OS local key (same-OS restore); format=portable creates an unsigned staging directory (manifest+rootfs) for offline release signing. Requires approval.",
        keywords: &["приложение", "упаковать", "app", "pack", "bundle"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"},"format":{"enum":["local","portable"]},"out":{"type":"string"},"rootfs":{"type":"string"}},"required":["id","format"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "app.install",
        description: "Verify and install an app from a local T3 bundle or a release-signed OCI package under /work. Requires approval.",
        keywords: &["приложение", "установить", "app", "install"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"name":{"type":"string"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "app.update",
        description: "Update an installed app from a local T3 bundle or release-signed OCI package; keeps history for rollback. Requires approval.",
        keywords: &["приложение", "обновить", "app", "update"],
        input_schema: r#"{"type":"object","properties":{"path":{"type":"string"},"name":{"type":"string"}},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_WORK,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "app.rollback",
        description: "Roll an installed app back to its previous version. Requires approval.",
        keywords: &["приложение", "откат", "app", "rollback"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 300_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "app.remove",
        description: "Remove an installed app (manifest, rootfs, history). Refuses assistant, app-manager, the default agent and system agents. Requires approval.",
        keywords: &["приложение", "удалить", "app", "remove"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "app.promote",
        description: "Promote a locally created (T3) app to exposure=user so the operator can make it the default chat agent. T2 package exposure is fixed by its author. Requires approval.",
        keywords: &["приложение", "продвинуть", "app", "promote"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: true,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "agent.catalog",
        description: "List installed agent manifests (name, id, digest, origin, exposure, lifecycle, running). Read-only; requires a spawn capability.",
        keywords: &["агент", "каталог", "agent", "catalog", "list"],
        input_schema: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: true,
    },
    ToolDefinition {
        name: "agent.spawn",
        description: "Start an installed child agent by name/id/digest. Requires a spawn capability for that exact manifest digest, or a 24h spawn grant issued when the agent was created with agent.define {spawn: true}.",
        keywords: &["агент", "запустить", "agent", "spawn", "start"],
        input_schema: r#"{"type":"object","properties":{"manifest":{"type":"string"}},"required":["manifest"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 600_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "agent.call",
        description: "Send a task to a spawned child agent; optional goal_ref attaches a memory goal as context.",
        keywords: &["агент", "вызвать", "сообщение", "agent", "call", "message"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"},"message":{"type":"string"},"goal_ref":{"type":"string"}},"required":["id","message"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 600_000,
        concurrency_safe: false,
    },
    ToolDefinition {
        name: "agent.stop",
        description: "Stop a spawned child agent.",
        keywords: &["агент", "остановить", "agent", "stop"],
        input_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        output_schema: None,
        permissions: P_NONE,
        requires_approval: false,
        tool_type: ToolType::Extension,
        timeout_ms: 120_000,
        concurrency_safe: false,
    },
];

const P_NONE: ToolPermissions = ToolPermissions {
    read: NONE_PATHS,
    write: NONE_PATHS,
    net: NONE_PATHS,
};

impl ToolDefinition {
    /// Contract projection used by catalogs, tests and future OTel mapping.
    pub fn to_json(&self) -> Value {
        let input_schema: Value = serde_json::from_str(self.input_schema)
            .unwrap_or_else(|_| serde_json::json!({"type": "object"}));
        let output_schema = self
            .output_schema
            .and_then(|schema| serde_json::from_str(schema).ok())
            .unwrap_or(Value::Null);
        serde_json::json!({
            "name": self.name,
            "description": self.description,
            "keywords": self.keywords,
            "input_schema": input_schema,
            "output_schema": output_schema,
            "permissions": {
                "read": self.permissions.read,
                "write": self.permissions.write,
                "net": self.permissions.net,
            },
            "requires_approval": self.requires_approval,
            "tool_type": self.tool_type.as_str(),
            "timeout_ms": self.timeout_ms,
            "concurrency_safe": self.concurrency_safe,
        })
    }
}

/// Structured tool error codes shared by the pipeline, UI and OTel mapping.
pub mod codes {
    pub const ARGS_INVALID: &str = "ARGS_INVALID";
    pub const PATH_DENIED: &str = "PATH_DENIED";
    pub const SANDBOX_DENIED: &str = "SANDBOX_DENIED";
    pub const NET_HOST_DENIED: &str = "NET_HOST_DENIED";
    pub const FS_NOT_OBSERVED: &str = "FS_NOT_OBSERVED";
    pub const FS_STALE_VERSION: &str = "FS_STALE_VERSION";
    pub const TOOL_TIMEOUT: &str = "TOOL_TIMEOUT";
    pub const TOOL_UNAVAILABLE: &str = "TOOL_UNAVAILABLE";
    pub const POLICY_DENIED: &str = "POLICY_DENIED";
    pub const APPROVAL_DENIED: &str = "APPROVAL_DENIED";
    pub const TOOL_DISABLED: &str = "TOOL_DISABLED";
    pub const UNKNOWN_TOOL: &str = "UNKNOWN_TOOL";
    pub const MCP_UNAVAILABLE: &str = "MCP_UNAVAILABLE";
    pub const ABORTED: &str = "ABORTED";
}

/// Domain error returned by a tool-contract validator or executor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

impl ToolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: false,
        }
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "isError": true,
            "error": {
                "code": self.code,
                "message": self.message,
                "retryable": self.retryable,
            }
        })
    }
}

/// External tool descriptor (MCP or future remote tool). It carries the same
/// schema and capability metadata as a built-in definition so `ToolStep`
/// validation, prompt rendering and policy stay uniform.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub net: bool,
    pub requires_approval: bool,
}

impl ExternalTool {
    pub fn from_json(value: &Value) -> Option<Self> {
        let name = value.get("name").and_then(Value::as_str)?.to_string();
        let description = value
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("external tool")
            .to_string();
        let input_schema = value
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({"type":"object"}));
        let permissions = value.get("permissions").cloned().unwrap_or(Value::Null);
        let paths = |key: &str| -> Vec<String> {
            permissions
                .get(key)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        Some(Self {
            name,
            description,
            input_schema,
            read: paths("read"),
            write: paths("write"),
            net: permissions
                .get("net")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            requires_approval: value
                .get("requires_approval")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

fn schema_for(name: &str) -> Option<&'static Value> {
    static CACHE: std::sync::OnceLock<std::collections::HashMap<&'static str, Value>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        DEFINITIONS
            .iter()
            .map(|definition| {
                let schema = serde_json::from_str::<Value>(definition.input_schema)
                    .unwrap_or_else(|_| json!({"type": "object"}));
                (definition.name, schema)
            })
            .collect()
    });
    cache.get(name)
}

/// Cached compact schema size used for the per-step prompt budget.
fn wire_size_for(definition: &ToolDefinition, schema: &Value) -> usize {
    let entry = json!({
        "name": definition.name,
        "description": wire_description(definition.description),
        "parameters": schema,
    });
    serde_json::to_string(&entry)
        .map(|text| text.len())
        .unwrap_or(0)
}

/// Precomputed wire sizes of built-in definitions.
fn wire_sizes() -> &'static std::collections::HashMap<&'static str, usize> {
    static CACHE: std::sync::OnceLock<std::collections::HashMap<&'static str, usize>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        DEFINITIONS
            .iter()
            .map(|definition| {
                let size = schema_for(definition.name)
                    .map(|schema| wire_size_for(definition, schema))
                    .unwrap_or(0);
                (definition.name, size)
            })
            .collect()
    })
}

/// Immutable tool set admitted for one model step (A1).
///
/// Capturing a snapshot before the step means a registration/config change
/// while the model is responding cannot silently retarget a call: the next
/// step picks up the new set, while this step fails a name outside it as
/// `UNKNOWN_TOOL`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolStep {
    names: Vec<String>,
    external: std::collections::HashMap<String, ExternalTool>,
}

impl ToolStep {
    pub fn from_names(names: impl IntoIterator<Item = String>) -> Self {
        let mut unique = Vec::new();
        for name in names {
            if !unique.iter().any(|existing| existing == &name) {
                unique.push(name);
            }
        }
        Self {
            names: unique,
            external: std::collections::HashMap::new(),
        }
    }

    /// Return a snapshot restricted to the listed names, preserving external
    /// descriptors for selected names. Names not present in this snapshot are
    /// ignored: a scope can only narrow, never add.
    pub fn select(&self, names: impl IntoIterator<Item = String>) -> Self {
        let mut selected = ToolStep::from_names(names.into_iter().filter(|name| self.allows(name)));
        for (name, tool) in &self.external {
            if selected.allows(name) {
                selected.external.insert(name.clone(), tool.clone());
            }
        }
        selected
    }

    /// Model-facing tool schemas for this step, in declaration order.
    /// Wire descriptions are trimmed to a ≤120-char summary without the
    /// approval marker; parsed JSON schemas come from a cached table.
    pub fn schema_entries(&self) -> Vec<(String, String, Value)> {
        let mut entries = Vec::new();
        for name in &self.names {
            if let Some(tool) = self.external.get(name) {
                entries.push((
                    tool.name.clone(),
                    wire_description(&tool.description),
                    tool.input_schema.clone(),
                ));
            } else if let Some(definition) = definition(name) {
                if let Some(parameters) = schema_for(name) {
                    entries.push((
                        definition.name.to_string(),
                        wire_description(definition.description),
                        parameters.clone(),
                    ));
                }
            }
        }
        entries
    }

    /// Compact catalog entries for this step: name, group, one-line summary
    /// and compact parameters.
    pub fn catalog_entries(&self) -> Vec<ToolCatalogEntry> {
        self.schema_entries()
            .into_iter()
            .map(|(name, description, schema)| ToolCatalogEntry {
                group: group(&name),
                summary: summary_of(&description),
                parameters: parameters_of(&schema),
                name,
            })
            .collect()
    }

    /// Compact parameter schema like `path:string, offset?:integer` for
    /// auto-promote validation errors.
    pub fn compact_parameters(&self, name: &str) -> Option<String> {
        let schema = if let Some(tool) = self.external.get(name) {
            tool.input_schema.clone()
        } else {
            schema_for(name)?.clone()
        };
        let parameters = parameters_of(&schema);
        if parameters.is_empty() {
            return Some("{}".to_string());
        }
        Some(
            parameters
                .iter()
                .map(|parameter| {
                    format!(
                        "{}{}:{}",
                        parameter.name,
                        if parameter.required { "" } else { "?" },
                        parameter.schema_type
                    )
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    /// Serialized wire size of a selected visible set (budget/metrics).
    pub fn visible_wire_bytes(&self, names: &[String]) -> usize {
        let mut bytes = 0usize;
        for name in names {
            if let Some(tool) = self.external.get(name) {
                let entry = json!({
                    "name": tool.name,
                    "description": wire_description(&tool.description),
                    "parameters": tool.input_schema,
                });
                bytes += serde_json::to_string(&entry)
                    .map(|text| text.len())
                    .unwrap_or(0);
            } else if let Some(size) = wire_sizes().get(name.as_str()) {
                bytes += size;
            }
        }
        bytes
    }

    /// Add dynamic external descriptors (MCP). The names become part of this
    /// immutable step; the next step may see a different registry.
    pub fn with_external(mut self, descriptors: impl IntoIterator<Item = Value>) -> Self {
        for descriptor in descriptors {
            self.add_external(&descriptor);
        }
        self
    }

    pub fn add_external(&mut self, descriptor: &Value) {
        let Some(tool) = ExternalTool::from_json(descriptor) else {
            return;
        };
        if !self.names.iter().any(|name| name == &tool.name) {
            self.names.push(tool.name.clone());
        }
        self.external.insert(tool.name.clone(), tool);
    }

    pub fn external(&self, name: &str) -> Option<&ExternalTool> {
        self.external.get(name)
    }

    pub fn concurrency_safe(&self, name: &str) -> bool {
        self.external
            .get(name)
            .map(|_| false)
            .or_else(|| definition(name).map(|tool| tool.concurrency_safe))
            .unwrap_or(false)
    }

    pub fn requires_approval(&self, name: &str) -> bool {
        self.external
            .get(name)
            .map(|tool| tool.requires_approval)
            .or_else(|| definition(name).map(|tool| tool.requires_approval))
            .unwrap_or(false)
    }

    /// Names to enumerate into a step grammar: built-ins plus the concrete
    /// MCP/`.tool` names discovered for this session (wildcards excluded).
    pub fn grammar_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .names
            .iter()
            .filter(|name| !name.is_empty() && !name.contains('*'))
            .cloned()
            .collect();
        for name in self.external.keys() {
            if !names.iter().any(|existing| existing == name) {
                names.push(name.clone());
            }
        }
        names
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn allows(&self, name: &str) -> bool {
        self.names.iter().any(|candidate| candidate == name)
    }

    pub fn definitions(&self) -> Vec<&'static ToolDefinition> {
        self.names
            .iter()
            .filter_map(|name| definition(name))
            .collect()
    }

    pub fn describe(&self) -> String {
        let mut lines = Vec::new();
        for name in &self.names {
            if let Some(tool) = self.external.get(name) {
                lines.push(format!(
                    "- {}: {} Arguments JSON Schema: {}",
                    tool.name, tool.description, tool.input_schema
                ));
            } else if let Some(description) = describe(name) {
                lines.push(format!("- {description}"));
            } else {
                lines.push(format!("- {name}: external tool"));
            }
        }
        lines.join("\n")
    }

    pub fn validate(&self, name: &str, arguments: &Value) -> Result<(), ToolError> {
        if !self.allows(name) {
            return Err(ToolError::new(
                codes::UNKNOWN_TOOL,
                format!("tool '{name}' is not available in this step"),
            ));
        }
        if let Some(tool) = self.external.get(name) {
            return validate_value(&tool.input_schema, arguments)
                .map_err(|message| ToolError::new(codes::ARGS_INVALID, message));
        }
        validate_call(name, arguments)
    }
}

/// Scoped tool registry (A1): a global enabled set plus optional
/// agent/session restriction. `snapshot()` is the only path to a model step.
#[derive(Debug, Clone, Default)]
pub struct ToolRegistry {
    global: Vec<String>,
    agent_allow: Option<Vec<String>>,
    agent_deny: Vec<String>,
}

impl ToolRegistry {
    pub fn new(enabled: impl IntoIterator<Item = String>) -> Self {
        Self {
            global: enabled.into_iter().collect(),
            agent_allow: None,
            agent_deny: Vec::new(),
        }
    }

    /// Apply an agent/session restriction. An allow-list must be a subset of
    /// the inherited set; deny wins, matching the policy boundary.
    pub fn restrict(
        mut self,
        allow: Option<impl IntoIterator<Item = String>>,
        deny: impl IntoIterator<Item = String>,
    ) -> Self {
        self.agent_allow = allow.map(|names| names.into_iter().collect());
        self.agent_deny = deny.into_iter().collect();
        self
    }

    pub fn snapshot(&self) -> ToolStep {
        let wildcard = self.global.iter().any(|name| name == "*");
        let mut names: Vec<String> = if wildcard {
            names().into_iter().map(ToString::to_string).collect()
        } else {
            self.global.clone().into_iter().collect()
        };
        names.retain(|name| {
            self.agent_allow
                .as_ref()
                .map(|allow| allow.contains(name) || allow.iter().any(|entry| entry == "*"))
                .unwrap_or(true)
                && !self.agent_deny.contains(name)
        });
        ToolStep::from_names(names)
    }
}

/// Canonical tool result envelope (A0). Existing JSON-RPC results are
/// adapted to this shape incrementally; new tools should emit it directly.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub is_error: bool,
    pub content: Vec<Value>,
    pub error: Option<ToolError>,
    pub call_id: Option<String>,
    pub truncated: bool,
    pub full_output_bytes: Option<u64>,
    /// Optional presentation metadata for UI/replay (A4). It never becomes
    /// model-facing content.
    pub meta: Option<Value>,
}

impl ToolResult {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            is_error: false,
            content: vec![serde_json::json!({"type": "text", "text": text.into()})],
            error: None,
            call_id: None,
            truncated: false,
            full_output_bytes: None,
            meta: None,
        }
    }

    pub fn with_meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    pub fn failure(error: ToolError) -> Self {
        Self {
            is_error: true,
            content: vec![serde_json::json!({"type": "text", "text": error.message.clone()})],
            error: Some(error),
            call_id: None,
            truncated: false,
            full_output_bytes: None,
            meta: None,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("isError".into(), Value::Bool(self.is_error));
        object.insert("content".into(), Value::Array(self.content.clone()));
        if let Some(call_id) = &self.call_id {
            object.insert("call_id".into(), Value::String(call_id.clone()));
        }
        if self.truncated {
            object.insert("truncated".into(), Value::Bool(true));
        }
        if let Some(bytes) = self.full_output_bytes {
            object.insert("full_output_bytes".into(), Value::from(bytes));
        }
        if let Some(error) = &self.error {
            object.insert("error".into(), error.to_json()["error"].clone());
        }
        if let Some(meta) = &self.meta {
            object.insert("meta".into(), meta.clone());
        }
        Value::Object(object)
    }
}

/// Built-in role tools that are always visible to the model regardless of the
/// operator's pinned list. The app-manager's forge tools are part of its role.
pub fn role_pinned(agent_id: &str) -> &'static [&'static str] {
    match agent_id {
        "a-app-manager" => &["agent.define", "app.verify"],
        _ => &[],
    }
}

/// One compact argument description returned by tool.search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolParameter {
    pub name: String,
    pub schema_type: String,
    pub required: bool,
}

/// Compact, model-facing tool catalog entry used by the router and tool.search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCatalogEntry {
    pub name: String,
    pub group: &'static str,
    pub summary: String,
    pub parameters: Vec<ToolParameter>,
}

/// One group per built-in tool. External tools use `external`.
pub fn group(name: &str) -> &'static str {
    match name {
        "tool.search" | "tool.load" | "ask_user" => "core",
        "todo_write" => "todos",
        "session.search" => "session",
        "fs.read" | "fs.write" | "fs.edit" | "fs.list" | "fs.mkdir" | "fs.delete" | "fs.move"
        | "apply_patch" | "glob" | "grep" => "files",
        "bash" | "shell_close" | "shell_list" | "shell_signal" | "shell_resize" => "shell",
        "job_output" | "job_list" | "job_kill" => "jobs",
        "http.fetch" | "http.download" | "web.search" => "web",
        "git.fetch" => "git",
        "net.ping" => "network",
        "agent.list" | "agent.wait" | "agent.interrupt" | "agent.spawn" | "agent.call"
        | "agent.stop" | "agent.define" | "agent.catalog" => "agents",
        "app.list" | "app.search" | "app.show" | "app.check-updates" | "app.verify"
        | "app.pack" | "app.install" | "app.update" | "app.rollback" | "app.remove"
        | "app.promote" => "apps",
        "ui.update" => "ui",
        "memory.read" | "memory.write" | "memory.search" | "memory.recall" => "memory",
        "skill.list" | "skill" => "skills",
        "team.read" | "team.write" => "team",
        "schedule.create" | "schedule.list" | "schedule.delete" => "schedule",
        "storage.status" | "storage.list" | "storage.checkpoint" | "storage.cleanup"
        | "storage.restore" => "storage",
        "audit.verify" | "audit.tail" | "audit.rotate" | "audit.export" => "audit",
        "security.status" | "security.freeze" | "security.resume" | "security.revoke" => "security",
        "update.status" | "update.list" | "update.verify" => "updates",
        "goal.set" | "goal.status" | "goal.clear" => "goals",
        "pkg.list" | "pkg.install" | "pkg.sign" | "dev.build" | "dev.install" => "packages",
        "calc" => "calc",
        _ => "external",
    }
}

/// Router words for a group (lowercase, RU/EN). A deterministic router uses
/// these instead of asking another model to choose tools.
pub fn group_terms(group: &str) -> &'static [&'static str] {
    match group {
        "web" => &[
            "интернет",
            "поиск",
            "поищи",
            "найди в интернете",
            "найди в сети",
            "search",
            "internet",
            "web",
            "url",
            "http",
            "сайт",
            "скачай",
            "download",
        ],
        "git" => &[
            "git",
            "github",
            "gitlab",
            "репозитор",
            "repo",
            "clone",
            "клон",
        ],
        "files" => &[
            "файл",
            "file",
            "прочит",
            "read",
            "запис",
            "write",
            "edit",
            "редактир",
            "патч",
            "patch",
            "директор",
            "list",
            "grep",
            "glob",
            "найди в файл",
        ],
        "shell" => &[
            "bash",
            "shell",
            "командная строка",
            "терминал",
            "запуст",
            "command",
            "run",
            "тест",
            "test",
            "собер",
            "build",
        ],
        "jobs" => &["job", "фон", "background", "задача"],
        "agents" => &[
            "агент",
            "agent",
            "worker",
            "спавн",
            "spawn",
            "делег",
            "call",
            "агентов",
        ],
        "apps" => &[
            "приложен",
            "app",
            "установ",
            "install",
            "пакет",
            "package",
            "pkg",
        ],
        "ui" => &["ui", "интерфейс", "виджет", "widget", "окно"],
        "storage" => &["хранилище", "storage", "чекпоинт", "checkpoint"],
        "audit" => &["аудит", "audit", "журнал"],
        "security" => &["безопас", "security", "freeze", "блокир"],
        "schedule" => &["расписан", "schedule", "таймер", "cron"],
        "memory" => &["памят", "memory", "запомн"],
        "skills" => &["skill", "навык", "инструкц"],
        "team" => &["команда", "team", "задач"],
        "goals" => &["цель", "goal", "задача"],
        "updates" => &["обнов", "update", "версия", "version"],
        "packages" => &["пакет", "package", "pkg"],
        "network" => &["пинг", "ping", "сеть", "network"],
        "todos" => &["todo", "задач", "план", "чеклист"],
        "session" => &["сессия", "история", "session", "transcript"],
        "calc" => &["калькулятор", "calc", "посчитай", "математ"],
        _ => &[],
    }
}

/// Tokenize text into lowercase Unicode alphanumeric words.
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// Coarse RU/EN stem used by deterministic routing and catalog search.
pub fn stem(word: &str) -> String {
    let word = word.to_lowercase();
    const SUFFIXES_RU: &[&str] = &[
        "ами", "ями", "ого", "его", "ому", "ему", "ыми", "ими", "ать", "ять", "ить", "еть", "уть",
        "ыть", "ной", "ний", "ный", "ная", "ное", "ние", "ский", "ская", "ское", "ских", "ской",
        "ов", "ев", "ам", "ям", "ах", "ях", "ом", "ем", "ей", "ий", "ый", "ая", "ое", "ые", "ие",
        "ую", "юю", "а", "я", "ы", "и", "е", "о", "у", "ю", "ь",
    ];
    const SUFFIXES_EN: &[&str] = &["ing", "ed", "es", "s"];
    for suffix in SUFFIXES_RU {
        if word.chars().count() > suffix.chars().count() + 2 && word.ends_with(suffix) {
            return word[..word.len() - suffix.len()].to_string();
        }
    }
    for suffix in SUFFIXES_EN {
        if word.chars().count() > suffix.chars().count() + 2 && word.ends_with(suffix) {
            return word[..word.len() - suffix.len()].to_string();
        }
    }
    word
}

/// True when a group term occurs on a word boundary (prefix stems allowed:
/// `файл` matches `файлы`, but `test` does not match `latest`).
fn text_matches_terms(text: &str, terms: &[&str]) -> usize {
    let haystack = words(text);
    let hay_words: Vec<String> = haystack.iter().map(|word| stem(word)).collect();
    let hay_joined = hay_words.join(" ");
    let mut matched = 0usize;
    for term in terms {
        let term = term.to_lowercase();
        let term_words = words(&term);
        if term_words.is_empty() {
            continue;
        }
        let hit = if term_words.len() > 1 {
            let needle: Vec<String> = term_words.iter().map(|word| stem(word)).collect();
            let needle = needle.join(" ");
            hay_joined.contains(&needle)
        } else {
            let needle = stem(&term_words[0]);
            hay_words.iter().any(|word| {
                word == &needle
                    || (needle.len() >= 3 && word.starts_with(&needle))
                    || (word.len() >= 3 && needle.starts_with(word))
            })
        };
        if hit {
            matched += 1;
        }
    }
    matched
}

/// Deterministic tool-group routing kept for skills/catalog grouping. The hot
/// agent path never calls it: visible tools come from core + pinned + on-demand.
pub fn route_groups(text: &str) -> Vec<&'static str> {
    const GROUPS: &[&str] = &[
        "web", "git", "files", "shell", "jobs", "agents", "apps", "ui", "storage", "audit",
        "security", "schedule", "memory", "skills", "team", "goals", "updates", "packages",
        "network", "todos", "session", "calc",
    ];
    let mut scored: Vec<(&'static str, usize)> = GROUPS
        .iter()
        .filter_map(|group| {
            let terms = group_terms(group);
            let score = text_matches_terms(text, terms);
            (score > 0).then_some((*group, score))
        })
        .collect();
    scored.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    scored.into_iter().take(2).map(|(group, _)| group).collect()
}

fn summary_of(description: &str) -> String {
    let first = description
        .split(['.', '\n'])
        .next()
        .unwrap_or(description)
        .trim();
    first.chars().take(120).collect()
}

/// Model-facing wire description: one short summary line, without the
/// approval marker (approval stays in policy/UI, not prompt tokens).
pub fn wire_description(description: &str) -> String {
    let cleaned = description.replace("Requires approval.", "");
    summary_of(cleaned.trim())
}

/// Search the allowed built-in catalog. The caller must pass the names that
/// are actually available to the agent; this function never widens access.
pub fn catalog_search(query: &str, allowed: &[String], limit: usize) -> Vec<ToolCatalogEntry> {
    let step = ToolStep::from_names(allowed.iter().cloned());
    catalog_search_in_step(&step, query, limit)
}

/// Search the allowed catalog of a ToolStep, including real external (MCP)
/// descriptions and compact parameter lists.
pub fn catalog_search_in_step(step: &ToolStep, query: &str, limit: usize) -> Vec<ToolCatalogEntry> {
    let query_words: Vec<String> = words(query).iter().map(|word| stem(word)).collect();
    if query_words.is_empty() {
        return Vec::new();
    }
    let normalized_query = query.trim().to_lowercase();
    let mut scored = Vec::new();
    for name in step.names() {
        if name.contains('*') {
            continue;
        }
        let (description, keywords, parameters) = if let Some(external) = step.external(name) {
            (
                external.description.clone(),
                Vec::<String>::new(),
                parameters_of(&external.input_schema),
            )
        } else if let Some(definition) = definition(name) {
            (
                definition.description.to_string(),
                definition
                    .keywords
                    .iter()
                    .map(|word| word.to_string())
                    .collect(),
                parameters_of(&schema_for(name).cloned().unwrap_or(Value::Null)),
            )
        } else {
            continue;
        };
        let group = group(name);
        let mut score = 0usize;
        let lower_name = name.to_lowercase();
        if lower_name == normalized_query {
            score += 100;
        } else if lower_name.contains(&normalized_query) || normalized_query.contains(&lower_name) {
            score += 25;
        }
        let name_stems: Vec<String> = words(name).iter().map(|word| stem(word)).collect();
        if !name_stems.is_empty()
            && query_words.iter().all(|word| {
                name_stems
                    .iter()
                    .any(|stem| stem == word || stem.starts_with(word) || word.starts_with(stem))
            })
        {
            score += 20;
        }
        let haystack = format!(
            "{} {} {} {} {}",
            name.to_lowercase(),
            description.to_lowercase(),
            keywords.join(" ").to_lowercase(),
            group_terms(group).join(" ").to_lowercase(),
            if group == "external" {
                name.replace("mcp.", " ").replace('.', " ")
            } else {
                String::new()
            }
        );
        let hay_words: Vec<String> = words(&haystack).iter().map(|word| stem(word)).collect();
        for word in &query_words {
            if name_stems.iter().any(|name_stem| name_stem == word) {
                score += 12;
            } else if keywords
                .iter()
                .map(|keyword| stem(keyword))
                .any(|keyword| keyword == *word || keyword.starts_with(word))
            {
                score += 7;
            } else if hay_words.iter().any(|hay| {
                hay == word
                    || (word.len() >= 3 && hay.starts_with(word))
                    || (hay.len() >= 3 && word.starts_with(hay))
            }) {
                score += 3;
            }
        }
        if score > 0 {
            scored.push((
                score,
                ToolCatalogEntry {
                    name: name.clone(),
                    group,
                    summary: summary_of(&description),
                    parameters,
                },
            ));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored
        .into_iter()
        .take(limit.clamp(1, 10))
        .map(|(_, entry)| entry)
        .collect()
}

fn parameters_of(schema: &Value) -> Vec<ToolParameter> {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    properties
        .iter()
        .map(|(name, schema)| ToolParameter {
            name: name.clone(),
            schema_type: schema
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("any")
                .to_string(),
            required: required.contains(&name.as_str()),
        })
        .collect()
}

/// Top-N similar allowed tool names for an UNKNOWN_TOOL hint.
pub fn suggest_tools(query: &str, allowed: &[String], limit: usize) -> Vec<String> {
    let wanted = words(query)
        .iter()
        .map(|word| stem(word))
        .collect::<Vec<_>>();
    let mut scored: Vec<(usize, String)> = allowed
        .iter()
        .filter(|name| !name.contains('*'))
        .map(|name| {
            let candidate_words: Vec<String> = words(name).iter().map(|word| stem(word)).collect();
            let mut score = 0usize;
            for word in &wanted {
                if candidate_words.iter().any(|candidate| {
                    candidate == word || candidate.starts_with(word) || word.starts_with(candidate)
                }) {
                    score += 4;
                }
            }
            if name.to_lowercase().contains(&query.to_lowercase()) {
                score += 6;
            }
            // Simple character-level similarity on the full name.
            let common = name
                .chars()
                .filter(|character| {
                    query
                        .to_lowercase()
                        .contains(character.to_ascii_lowercase())
                })
                .count();
            score += common / 3;
            (score, name.clone())
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, name)| name)
        .collect()
}

/// Canonicalize an MCP grant alias: `mcp.<server>` → `mcp.<server>.*`.
/// Other patterns (exact names, `*`, `mcp.*`, `mcp.<server>.*`,
/// `mcp.<server>.<tool>`) are returned unchanged.
pub fn canonicalize_grant(pattern: &str) -> String {
    let pattern = pattern.trim();
    if let Some(rest) = pattern.strip_prefix("mcp.") {
        if !rest.is_empty() && !rest.contains('.') && !rest.contains('*') {
            return format!("mcp.{rest}.*");
        }
    }
    pattern.to_string()
}

/// True when a grant pattern (exact, `*`, `mcp.*`, `mcp.<server>.*` or
/// `mcp.<server>.<tool>`) admits the concrete tool name.
pub fn tool_grant_matches(pattern: &str, name: &str) -> bool {
    let canonical = canonicalize_grant(pattern);
    if canonical == "*" || canonical == name {
        return true;
    }
    if let Some(prefix) = canonical.strip_suffix(".*") {
        if prefix.is_empty() {
            return true;
        }
        return name.starts_with(&format!("{prefix}."));
    }
    false
}

/// Attenuation: true when every concrete tool admitted by `child` is also
/// admitted by `parent`.
pub fn tool_grant_covers(parent: &str, child: &str) -> bool {
    let parent = canonicalize_grant(parent);
    let child = canonicalize_grant(child);
    if parent == "*" || parent == child {
        return true;
    }
    if let Some(prefix) = parent.strip_suffix(".*") {
        if prefix.is_empty() {
            return true;
        }
        if child == prefix || child == format!("{prefix}.*") {
            return true;
        }
        return child.starts_with(&format!("{prefix}."));
    }
    false
}

/// Validate the shape of an operator-supplied tool grant.
pub fn valid_tool_grant(pattern: &str) -> bool {
    let pattern = pattern.trim();
    if pattern == "*" || definition(pattern).is_some() {
        return true;
    }
    if pattern == "mcp.*" {
        return true;
    }
    let Some(rest) = pattern.strip_prefix("mcp.") else {
        return false;
    };
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return false;
    }
    if rest == "*" {
        return true;
    }
    let (server, tail) = match rest.split_once('.') {
        Some((server, tail)) => (server, Some(tail)),
        None => (rest, None),
    };
    if server.is_empty() || server == "*" || server.contains('*') {
        return false;
    }
    match tail {
        None => true,
        Some("*") => true,
        Some(tool) => !tool.is_empty() && !tool.contains(char::is_whitespace),
    }
}

/// Resolve one built-in definition.
pub fn definition(name: &str) -> Option<&'static ToolDefinition> {
    DEFINITIONS
        .iter()
        .find(|definition| definition.name == name)
}

/// Model-facing names in table order.
pub fn names() -> Vec<&'static str> {
    DEFINITIONS
        .iter()
        .map(|definition| definition.name)
        .collect()
}

/// Tools whose grant is part of the signed privilege core. Ordinary tools
/// can be enabled dynamically from the catalog; these may only be granted by
/// a signed manifest or an explicit operator decision.
pub fn is_critical(name: &str) -> bool {
    matches!(
        name,
        "agent.define"
            | "agent.spawn"
            | "agent.call"
            | "agent.stop"
            | "agent.interrupt"
            | "agent.promote"
            | "agent.update"
            | "agent.settings"
            | "agent.grant"
            | "app.pack"
            | "app.install"
            | "app.update"
            | "app.rollback"
            | "app.remove"
            | "app.promote"
            | "pkg.install"
            | "storage.cleanup"
            | "storage.restore"
            | "audit.rotate"
            | "security.freeze"
            | "security.resume"
            | "security.revoke"
    )
}

/// Compact model-facing description derived from the definition, including
/// the JSON Schema (A0 replaces hand-written one-line argument summaries).
pub fn describe(name: &str) -> Option<String> {
    let definition = definition(name)?;
    let schema: Value = serde_json::from_str(definition.input_schema).ok()?;
    let compact = serde_json::to_string(&schema).unwrap_or_else(|_| definition.input_schema.into());
    Some(format!(
        "{}: {} Arguments JSON Schema: {}",
        definition.name, definition.description, compact
    ))
}

/// Render model-facing descriptions for enabled built-ins only.
pub fn describe_tools(enabled: &[String]) -> String {
    enabled
        .iter()
        .map(|name| match describe(name) {
            Some(description) => format!("- {description}"),
            None => format!("- {name}: external tool; schema is owned by its manifest"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Generic A4 presentation metadata for UI and replay. Kept separate from
/// model-facing text and the canonical value.
pub fn presentation(name: &str, ok: bool) -> Value {
    serde_json::json!({
        "kind": if ok { "tool_result" } else { "tool_error" },
        "tool": name,
        "title": definition(name).map(|definition| definition.description).unwrap_or(name),
        "status": if ok { "ok" } else { "error" },
        "ok": ok,
        "tool_type": definition(name).map(|definition| definition.tool_type.as_str()).unwrap_or("external"),
    })
}

/// Validate a call against the built-in definition. Unknown names are
/// delegated to their own manifest (external `.tool`/MCP).
pub fn validate_call(name: &str, arguments: &Value) -> Result<(), ToolError> {
    let Some(definition) = definition(name) else {
        return Ok(());
    };
    let Some(schema) = schema_for(definition.name) else {
        return Err(ToolError::new(
            codes::ARGS_INVALID,
            "invalid tool schema".to_string(),
        ));
    };
    validate_schema(schema, arguments).map_err(|message| {
        ToolError::new(codes::ARGS_INVALID, format!("invalid arguments: {message}"))
    })?;
    if serde_json::to_string(arguments)
        .map(|text| text.len())
        .unwrap_or(0)
        > 32_000
    {
        return Err(ToolError::new(
            codes::ARGS_INVALID,
            "arguments are too large".to_string(),
        ));
    }
    Ok(())
}

/// Backwards-compatible string validator used by current callers.
pub fn validate(name: &str, arguments: &Value) -> Result<(), String> {
    validate_call(name, arguments).map_err(|error| error.message)
}

/// Validate one JSON value against the supported JSON Schema subset.
pub fn validate_value(schema: &Value, value: &Value) -> Result<(), String> {
    validate_schema(schema, value)
}

fn validate_schema(schema: &Value, value: &Value) -> Result<(), String> {
    validate_at(schema, value, "$")
}

fn validate_at(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    let Some(object) = schema.as_object() else {
        return Ok(());
    };
    if let Some(expected) = object.get("type").and_then(Value::as_str) {
        if !matches_type(expected, value) {
            return Err(format!("{path}: expected {expected}"));
        }
    }
    if let Some(allowed) = object.get("enum").and_then(Value::as_array) {
        if !allowed.iter().any(|candidate| candidate == value) {
            return Err(format!("{path}: value is not in enum"));
        }
    }
    if let Some(constant) = object.get("const") {
        if constant != value {
            return Err(format!("{path}: value does not match const"));
        }
    }
    if let Some(branches) = object.get("oneOf").and_then(Value::as_array) {
        let matches = branches
            .iter()
            .filter(|branch| validate_at(branch, value, path).is_ok())
            .count();
        if matches != 1 {
            return Err(format!("{path}: expected exactly one oneOf branch"));
        }
    }
    if let Some(minimum) = object.get("minimum").and_then(Value::as_f64) {
        if value
            .as_f64()
            .map(|number| number < minimum)
            .unwrap_or(true)
        {
            return Err(format!("{path}: value is below minimum"));
        }
    }
    if let Some(maximum) = object.get("maximum").and_then(Value::as_f64) {
        if value
            .as_f64()
            .map(|number| number > maximum)
            .unwrap_or(true)
        {
            return Err(format!("{path}: value is above maximum"));
        }
    }
    if let Some(items) = object.get("items") {
        let Some(array) = value.as_array() else {
            return Ok(());
        };
        for (index, item) in array.iter().enumerate() {
            validate_at(items, item, &format!("{path}[{index}]"))?;
        }
    }
    let Some(properties) = object.get("properties").and_then(Value::as_object) else {
        return Ok(());
    };
    let Some(value_object) = value.as_object() else {
        return Ok(());
    };
    if let Some(required) = object.get("required").and_then(Value::as_array) {
        for field in required.iter().filter_map(Value::as_str) {
            if !value_object.contains_key(field) {
                return Err(format!("{path}: missing required field '{field}'"));
            }
        }
    }
    for (key, child_schema) in properties {
        if let Some(child_value) = value_object.get(key) {
            validate_at(child_schema, child_value, &format!("{path}.{key}"))?;
        }
    }
    if object.get("additionalProperties") == Some(&Value::Bool(false)) {
        for key in value_object.keys() {
            if !properties.contains_key(key) {
                return Err(format!("{path}: unknown field '{key}'"));
            }
        }
    }
    Ok(())
}

fn matches_type(expected: &str, value: &Value) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.as_bool().is_some(),
        "null" => value.is_null(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "number" => value.is_number(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_definitions_have_valid_schemas_and_unique_names() {
        let mut names = std::collections::BTreeSet::new();
        for definition in DEFINITIONS {
            assert!(
                names.insert(definition.name),
                "duplicate {}",
                definition.name
            );
            let schema: Value = serde_json::from_str(definition.input_schema)
                .unwrap_or_else(|err| panic!("{}: invalid input schema: {err}", definition.name));
            assert_eq!(schema["type"], "object", "{}", definition.name);
            assert!(!definition.description.is_empty());
        }
    }

    #[test]
    fn accepts_valid_bash() {
        validate("bash", &json!({"command": "pwd", "persistent": true})).unwrap();
    }

    #[test]
    fn rejects_missing_required_with_stable_code() {
        let error = validate_call("fs.read", &json!({})).unwrap_err();
        assert_eq!(error.code, codes::ARGS_INVALID);
        assert!(error.message.contains("path"));
    }

    #[test]
    fn rejects_wrong_type_and_extra() {
        assert!(validate("fs.read", &json!({"path": 3})).is_err());
        assert!(validate("fs.read", &json!({"path": "/work/a", "x": 1})).is_err());
    }

    #[test]
    fn agent_define_accepts_optional_ui_contract() {
        validate_call(
            "agent.define",
            &json!({
                "name": "ui-app",
                "goal": "Show a small A2UI surface to the operator",
                "ui": {
                    "protocol": "a2ui/1.0",
                    "catalog": "harnessos/basic/v1",
                    "messages": [],
                    "actions": {}
                }
            }),
        )
        .unwrap();
    }

    #[test]
    fn unknown_external_tool_passes() {
        validate("mcp.some_tool", &json!({"anything": true})).unwrap();
    }

    #[test]
    fn glob_and_grep_shapes() {
        validate("glob", &json!({"pattern": "*.rs", "max": 10})).unwrap();
        validate(
            "grep",
            &json!({"pattern": "TODO", "case_insensitive": true}),
        )
        .unwrap();
        assert!(validate("grep", &json!({"pattern": "x", "case_insensitive": "yes"})).is_err());
    }

    #[test]
    fn result_and_error_envelopes_are_structured() {
        let result = ToolResult::text("ok");
        assert_eq!(result.to_json()["isError"], false);
        let error = ToolError::new(codes::TOOL_TIMEOUT, "too slow").retryable(true);
        let result = ToolResult::failure(error.clone());
        assert_eq!(result.to_json()["error"]["code"], codes::TOOL_TIMEOUT);
        assert_eq!(result.to_json()["error"]["retryable"], true);
    }

    #[test]
    fn definition_projects_to_contract_json() {
        let value = definition("fs.read").expect("definition").to_json();
        assert_eq!(value["name"], "fs.read");
        assert_eq!(value["tool_type"], "function");
        assert_eq!(value["input_schema"]["required"][0], "path");
        assert_eq!(value["permissions"]["read"][0], "/work");
    }

    #[test]
    fn external_tool_is_validated_and_described() {
        let step = ToolStep::from_names([] as [String; 0]).with_external([json!({
            "name": "mcp.echo.echo",
            "description": "Echo text",
            "inputSchema": {"type":"object","properties":{"text":{"type":"string"}},"required":["text"]},
            "permissions": {"read": [], "write": [], "net": false},
            "requires_approval": true
        })]);
        assert!(step.allows("mcp.echo.echo"));
        assert!(step.requires_approval("mcp.echo.echo"));
        assert!(step
            .validate("mcp.echo.echo", &json!({"text":"hi"}))
            .is_ok());
        assert_eq!(
            step.validate("mcp.echo.echo", &json!({})).unwrap_err().code,
            codes::ARGS_INVALID
        );
        assert!(step.describe().contains("Echo text"));
    }

    #[test]
    fn describe_includes_json_schema() {
        let text = describe("fs.read").expect("definition");
        assert!(text.contains("Arguments JSON Schema"));
        assert!(text.contains("\"path\""));
    }

    #[test]
    fn tool_registry_snapshot_and_restriction() {
        let registry = ToolRegistry::new([
            "fs.read".to_string(),
            "calc".to_string(),
            "mcp.extra".to_string(),
        ])
        .restrict(
            Some(vec!["fs.read".to_string(), "calc".to_string()]),
            Vec::<String>::new(),
        );
        let step = registry.snapshot();
        assert!(step.allows("fs.read"));
        assert!(step.allows("calc"));
        assert!(!step.allows("mcp.extra"));
        assert!(step.allows("fs.read"));
        assert!(step
            .validate("fs.read", &json!({"path": "/work/a"}))
            .is_ok());
        let error = step
            .validate("fs.write", &json!({"path": "/work/a", "content": "x"}))
            .unwrap_err();
        assert_eq!(error.code, codes::UNKNOWN_TOOL);
    }

    #[test]
    fn tool_step_keeps_external_names_for_the_manifest() {
        let step = ToolStep::from_names(["mcp.extra".to_string(), "calc".to_string()]);
        assert!(step.allows("mcp.extra"));
        assert!(step.validate("mcp.extra", &json!({"x": true})).is_ok());
        assert!(step.describe().contains("calc"));
        assert!(step.describe().contains("mcp.extra"));
    }

    #[test]
    fn deterministic_router_and_catalog_search() {
        assert_eq!(route_groups("поищи в интернете информацию"), vec!["web"]);
        assert!(route_groups("прочитай файл /work/a.txt").contains(&"files"));
        assert!(route_groups("запусти тесты в bash").contains(&"shell"));
        assert!(route_groups("скачай файл с сайта").contains(&"web"));
        assert!(route_groups("проверь GitHub").contains(&"git"));
        assert!(route_groups("посмотри расписание").contains(&"schedule"));
        assert!(route_groups("проверь аудит").contains(&"audit"));
        assert_eq!(route_groups("обнови систему"), vec!["updates"]);
        assert_eq!(route_groups("проверь команду"), vec!["team"]);
        assert_eq!(route_groups("привет"), Vec::<&str>::new());
        // Substring false positives from the old router must stay gone.
        assert_eq!(
            route_groups("latest specialist recall happy"),
            Vec::<&str>::new()
        );
        assert!(!route_groups("проверь профиль").contains(&"files"));
        for definition in DEFINITIONS {
            assert_ne!(
                group(definition.name),
                "external",
                "built-in tool {} has no group",
                definition.name
            );
            assert_eq!(definition.group(), group(definition.name));
            assert!(!definition.summary().is_empty());
            assert!(definition.summary().chars().count() <= 120);
            assert!(!definition.keywords.is_empty(), "{}", definition.name);
            if definition.group() != "core" {
                assert!(!definition.router_terms().is_empty());
            }
        }
        assert_eq!(group("agent.grant"), "external");
        assert_eq!(group("agent.settings"), "external");
        assert_eq!(group("job_output"), "jobs");
        assert_eq!(group("todo_write"), "todos");
        assert_eq!(group("session.search"), "session");
        assert!(!group_terms("updates").is_empty());
        assert!(!group_terms("jobs").is_empty());
        let allowed = vec![
            "web.search".to_string(),
            "http.fetch".to_string(),
            "fs.read".to_string(),
        ];
        let hits = catalog_search("поиск в интернете", &allowed, 5);
        let web = hits
            .iter()
            .find(|entry| entry.name == "web.search")
            .expect("web.search hit");
        assert!(web
            .parameters
            .iter()
            .any(|parameter| parameter.name == "queries"
                && parameter.required
                && parameter.schema_type == "array"));
        assert!(hits.iter().all(|entry| allowed.contains(&entry.name)));
        assert!(catalog_search("интернет", &["fs.read".to_string()], 5).is_empty());
    }

    #[test]
    fn wire_descriptions_trim_approval_marker_and_cap_length() {
        let long = format!("{} Requires approval.", "x".repeat(200));
        let trimmed = wire_description(&long);
        assert!(!trimmed.contains("Requires approval"));
        assert!(trimmed.chars().count() <= 120);
        assert_eq!(
            wire_description("Write a file. Requires approval."),
            "Write a file"
        );
        let step = ToolStep::from_names(["fs.write".to_string()]);
        let entries = step.schema_entries();
        assert!(!entries[0].1.contains("Requires approval"));
        assert!(step
            .compact_parameters("fs.write")
            .unwrap()
            .contains("path:string"));
        let bytes = step.visible_wire_bytes(step.names());
        assert!(bytes > 0);
    }

    #[test]
    fn tool_grant_matcher_coverage_and_canonicalization() {
        assert_eq!(canonicalize_grant("mcp.echo"), "mcp.echo.*");
        assert_eq!(canonicalize_grant("mcp.echo.*"), "mcp.echo.*");
        assert_eq!(canonicalize_grant("mcp.echo.echo"), "mcp.echo.echo");
        assert_eq!(canonicalize_grant("fs.read"), "fs.read");
        assert!(tool_grant_matches("mcp.*", "mcp.echo.echo"));
        assert!(!tool_grant_matches("mcp.*", "mcp"));
        assert!(tool_grant_matches("mcp.echo.*", "mcp.echo.echo"));
        assert!(!tool_grant_matches("mcp.echo.*", "mcp.other.echo"));
        assert!(tool_grant_matches("mcp.echo", "mcp.echo.echo"));
        assert!(tool_grant_matches("mcp.echo.echo", "mcp.echo.echo"));
        assert!(!tool_grant_matches("mcp.echo.echo", "mcp.echo.other"));
        assert!(tool_grant_matches("fs.read", "fs.read"));
        assert!(tool_grant_matches("*", "anything"));
        assert!(tool_grant_covers("mcp.*", "mcp.echo.*"));
        assert!(tool_grant_covers("mcp.*", "mcp.echo.echo"));
        assert!(tool_grant_covers("mcp.echo.*", "mcp.echo.echo"));
        assert!(tool_grant_covers("mcp.echo", "mcp.echo.*"));
        assert!(!tool_grant_covers("mcp.echo.*", "mcp.*"));
        assert!(!tool_grant_covers("mcp.echo.echo", "mcp.echo.other"));
        assert!(tool_grant_covers("fs.read", "fs.read"));
        assert!(!tool_grant_covers("mcp.echo.*", "fs.read"));
        assert!(valid_tool_grant("mcp.mcp-demo.*"));
        assert!(valid_tool_grant("mcp.mcp-demo.echo"));
        assert!(valid_tool_grant("mcp.mcp-demo"));
        assert!(!valid_tool_grant("mcp..echo"));
        assert!(!valid_tool_grant("nope"));
    }

    #[test]
    fn catalog_search_uses_external_descriptions_and_parameters() {
        let step = ToolStep::from_names(["tool.search".to_string()]).with_external([json!({
            "name": "mcp.mcp-demo.echo",
            "description": "Echo greeting text back to the caller",
            "inputSchema": {"type":"object","properties":{"text":{"type":"string"}},"required":["text"]},
            "permissions": {"read": [], "write": [], "net": false},
            "requires_approval": true
        })]);
        let hits = catalog_search_in_step(&step, "echo greeting", 5);
        let hit = hits
            .iter()
            .find(|entry| entry.name == "mcp.mcp-demo.echo")
            .expect("MCP hit from real description");
        assert_eq!(hit.parameters.len(), 1);
        assert!(hit.parameters[0].required);
        let similar = suggest_tools(
            "web.serch",
            &["web.search".to_string(), "fs.read".to_string()],
            3,
        );
        assert_eq!(similar.first().map(String::as_str), Some("web.search"));
    }

    #[test]
    fn select_only_narrows_tool_step() {
        let step = ToolStep::from_names(vec!["fs.read".to_string(), "calc".to_string()]);
        let selected = step.select(vec!["calc".to_string(), "fs.write".to_string()]);
        assert!(selected.allows("calc"));
        assert!(!selected.allows("fs.read"));
        assert!(!selected.allows("fs.write"));
    }

    #[test]
    fn presentation_meta_is_separate_from_model_content() {
        let result = ToolResult::text("4").with_meta(presentation("calc", true));
        let value = result.to_json();
        assert_eq!(value["isError"], false);
        assert_eq!(value["content"][0]["text"], "4");
        assert_eq!(value["meta"]["kind"], "tool_result");
        assert_eq!(value["meta"]["tool_type"], "function");
    }

    #[test]
    fn contract_schema_files_are_valid_json() {
        for (name, text) in [
            (
                "tool-definition",
                include_str!("../../../schemas/tool-definition.schema.json"),
            ),
            (
                "tool-error",
                include_str!("../../../schemas/tool-error.schema.json"),
            ),
            (
                "tool-result",
                include_str!("../../../schemas/tool-result.schema.json"),
            ),
        ] {
            let value: Value = serde_json::from_str(text)
                .unwrap_or_else(|err| panic!("{name} schema is not JSON: {err}"));
            assert_eq!(value["type"], "object", "{name}");
            assert!(
                value["$id"].as_str().unwrap_or("").contains(name),
                "{name} has no matching $id"
            );
        }
    }
    #[test]
    fn agent_define_schema_accepts_window_and_access() {
        let definition = definition("agent.define").expect("agent.define");
        let schema: serde_json::Value =
            serde_json::from_str(definition.input_schema).expect("schema json");
        assert!(schema["properties"].get("window").is_some());
        assert!(schema["properties"].get("access").is_some());
    }
}
