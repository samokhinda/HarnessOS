//! Hierarchical agent memory for HarnessOS.
//!
//! Model-visible conversation history is stateless replay; this crate adds the
//! OS-style memory layer from `PLAN-MEMORY.md`: content-addressed cells with
//! scores, goals with parent/child rollup, FTS5 search and an artifact store
//! for large tool outputs. The store is an indexed secondary view over the
//! session transcript; the transcript remains the journal/source of truth.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const CELL_TYPES: &[&str] = &[
    "fact",
    "goal",
    "task",
    "decision",
    "plan",
    "artifact",
    "note",
    "tool_result",
];

pub const SCOPES: &[&str] = &["session", "agent", "team", "os"];

/// Default number of characters kept inline in a summarized observation.
pub const DEFAULT_INLINE_BYTES: usize = 4000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Cell {
    pub id: String,
    pub scope: String,
    pub cell_type: String,
    pub digest: String,
    pub content: Value,
    pub score: f64,
    pub ttl_s: i64,
    pub status: String,
    pub created_by: String,
    pub ts: i64,
    pub access_count: i64,
    pub last_access: i64,
}

#[derive(Debug, Clone)]
pub struct CellInput {
    pub scope: String,
    pub cell_type: String,
    pub content: Value,
    pub score: f64,
    pub ttl_s: i64,
    pub status: String,
    pub created_by: String,
    pub ts: i64,
}

impl CellInput {
    pub fn new(scope: &str, cell_type: &str, content: Value) -> Self {
        Self {
            scope: scope.to_string(),
            cell_type: cell_type.to_string(),
            content,
            score: 0.0,
            ttl_s: 0,
            status: "open".to_string(),
            created_by: String::new(),
            ts: now_ms(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Goal {
    pub id: String,
    pub kind: String,
    pub parent: Option<String>,
    pub owner: String,
    pub assignee: Option<String>,
    pub deadline_ms: Option<i64>,
    pub priority: i64,
    pub progress_done: i64,
    pub progress_total: i64,
    pub result_ref: Option<String>,
    pub status: String,
    pub scope: String,
    pub content: Value,
    pub ts: i64,
}

#[derive(Debug, Clone)]
pub struct GoalInput {
    pub scope: String,
    pub kind: String,
    pub parent: Option<String>,
    pub owner: String,
    pub assignee: Option<String>,
    pub objective: String,
    pub acceptance: Option<String>,
    pub deadline_ms: Option<i64>,
    pub priority: i64,
    pub created_by: String,
    pub ts: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Artifact {
    pub digest: String,
    pub path: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Default)]
pub struct MemoryStats {
    pub cells: usize,
    pub by_type: Vec<(String, usize)>,
    pub by_scope: Vec<(String, usize)>,
    pub content_bytes: usize,
    pub artifacts: usize,
    pub artifact_bytes: u64,
}

pub struct MemoryStore {
    conn: Mutex<Connection>,
    artifact_dir: PathBuf,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Stable content-addressed id: `m-` + first 12 hex chars of the digest.
fn cell_id(scope: &str, cell_type: &str, content: &Value, ts: i64) -> String {
    let serialized = serde_json::to_string(&json!({
        "scope": scope,
        "type": cell_type,
        "content": content,
        "ts": ts,
    }))
    .unwrap_or_default();
    let digest = sha256_hex(&serialized);
    format!("m-{}", &digest[..12])
}

impl MemoryStore {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|err| format!("create memory dir: {err}"))?;
        let artifact_dir = dir.join("artifacts");
        std::fs::create_dir_all(&artifact_dir)
            .map_err(|err| format!("create artifact dir: {err}"))?;
        let db_path = dir.join("cells.sqlite");
        let conn = Connection::open(&db_path)
            .map_err(|err| format!("open {}: {err}", db_path.display()))?;
        conn.busy_timeout(std::time::Duration::from_millis(2_000))
            .map_err(|err| format!("busy timeout: {err}"))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|err| format!("wal mode: {err}"))?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS cells(
                id TEXT PRIMARY KEY,
                scope TEXT NOT NULL,
                cell_type TEXT NOT NULL,
                digest TEXT NOT NULL,
                score REAL NOT NULL DEFAULT 0,
                ttl_s INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'open',
                created_by TEXT NOT NULL DEFAULT '',
                ts INTEGER NOT NULL,
                access_count INTEGER NOT NULL DEFAULT 0,
                last_access INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS cell_content(
                id TEXT PRIMARY KEY,
                content TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS cell_fts USING fts5(
                id UNINDEXED,
                scope UNINDEXED,
                content
            );
            CREATE TABLE IF NOT EXISTS links(
                ref_from TEXT NOT NULL,
                ref_to TEXT NOT NULL,
                kind TEXT NOT NULL,
                PRIMARY KEY (ref_from, ref_to, kind)
            );
            CREATE TABLE IF NOT EXISTS goals(
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL DEFAULT 'local',
                parent TEXT,
                owner TEXT NOT NULL DEFAULT '',
                assignee TEXT,
                deadline_ms INTEGER,
                priority INTEGER NOT NULL DEFAULT 5,
                progress_done INTEGER NOT NULL DEFAULT 0,
                progress_total INTEGER NOT NULL DEFAULT 0,
                result_ref TEXT
            );
            CREATE TABLE IF NOT EXISTS meta(
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_cells_scope_ts ON cells(scope, ts);
            CREATE INDEX IF NOT EXISTS idx_links_from ON links(ref_from, kind);
            "#,
        )
        .map_err(|err| format!("init schema: {err}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
            artifact_dir,
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Insert or return the existing cell. Content-addressed, idempotent.
    pub fn put(&self, input: CellInput) -> Result<Cell, String> {
        let content_text = serde_json::to_string(&input.content)
            .map_err(|err| format!("serialize content: {err}"))?;
        let digest = sha256_hex(&content_text);
        let id = cell_id(&input.scope, &input.cell_type, &input.content, input.ts);
        let conn = self.conn();
        conn.execute(
            "INSERT OR IGNORE INTO cells(id, scope, cell_type, digest, score, ttl_s, status, created_by, ts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                input.scope,
                input.cell_type,
                digest,
                input.score.clamp(0.0, 1.0),
                input.ttl_s,
                input.status,
                input.created_by,
                input.ts
            ],
        )
        .map_err(|err| format!("insert cell: {err}"))?;
        conn.execute(
            "INSERT OR IGNORE INTO cell_content(id, content) VALUES (?1, ?2)",
            params![id, content_text],
        )
        .map_err(|err| format!("insert content: {err}"))?;
        conn.execute(
            "INSERT OR IGNORE INTO cell_fts(id, scope, content) VALUES (?1, ?2, ?3)",
            params![id, input.scope, content_text],
        )
        .map_err(|err| format!("insert fts: {err}"))?;
        drop(conn);
        self.get(&id)?
            .ok_or_else(|| "cell vanished after insert".to_string())
    }

    pub fn get(&self, id: &str) -> Result<Option<Cell>, String> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT c.id, c.scope, c.cell_type, c.digest, cc.content, c.score, c.ttl_s,
                        c.status, c.created_by, c.ts, c.access_count, c.last_access
                 FROM cells c JOIN cell_content cc ON cc.id = c.id WHERE c.id = ?1",
                params![id],
                |row| {
                    let content: String = row.get(4)?;
                    let content: Value =
                        serde_json::from_str(&content).unwrap_or(Value::String(content));
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        content,
                        row.get::<_, f64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, i64>(10)?,
                        row.get::<_, i64>(11)?,
                    ))
                },
            )
            .optional()
            .map_err(|err| format!("get cell: {err}"))?;
        Ok(row.map(
            |(
                id,
                scope,
                cell_type,
                digest,
                content,
                score,
                ttl_s,
                status,
                created_by,
                ts,
                access_count,
                last_access,
            )| Cell {
                id,
                scope,
                cell_type,
                digest,
                content,
                score,
                ttl_s,
                status,
                created_by,
                ts,
                access_count,
                last_access,
            },
        ))
    }

    pub fn list(
        &self,
        scope: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Cell>, String> {
        let ids: Vec<String> = {
            let conn = self.conn();
            let mut stmt = match scope {
                Some(_) => conn
                    .prepare(
                        "SELECT id FROM cells WHERE scope = ?1 ORDER BY ts DESC, id LIMIT ?2 OFFSET ?3",
                    )
                    .map_err(|err| format!("prepare list: {err}"))?,
                None => conn
                    .prepare("SELECT id FROM cells ORDER BY ts DESC, id LIMIT ?1 OFFSET ?2")
                    .map_err(|err| format!("prepare list: {err}"))?,
            };
            match scope {
                Some(scope) => stmt
                    .query_map(params![scope, limit as i64, offset as i64], |row| {
                        row.get(0)
                    })
                    .map_err(|err| format!("list: {err}"))?
                    .filter_map(Result::ok)
                    .collect(),
                None => stmt
                    .query_map(params![limit as i64, offset as i64], |row| row.get(0))
                    .map_err(|err| format!("list: {err}"))?
                    .filter_map(Result::ok)
                    .collect(),
            }
        };
        let mut cells = Vec::new();
        for id in ids {
            if let Some(cell) = self.get(&id)? {
                cells.push(cell);
            }
        }
        Ok(cells)
    }

    /// FTS5 full-text search, optionally scoped. Empty query falls back to
    /// the most recent cells in scope.
    pub fn search(&self, query: &str, scope: Option<&str>, k: usize) -> Result<Vec<Cell>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.list(scope, k, 0);
        }
        let fts_query = fts_query(trimmed);
        let ids: Vec<String> = {
            let conn = self.conn();
            let mut stmt = match scope {
                Some(_) => conn
                    .prepare(
                        "SELECT f.id FROM cell_fts f JOIN cells c ON c.id = f.id
                         WHERE cell_fts MATCH ?1 AND f.scope = ?2 ORDER BY bm25(cell_fts), c.ts DESC LIMIT ?3",
                    )
                    .map_err(|err| format!("prepare search: {err}"))?,
                None => conn
                    .prepare(
                        "SELECT f.id FROM cell_fts f JOIN cells c ON c.id = f.id
                         WHERE cell_fts MATCH ?1 ORDER BY bm25(cell_fts), c.ts DESC LIMIT ?2",
                    )
                    .map_err(|err| format!("prepare search: {err}"))?,
            };
            match scope {
                Some(scope) => stmt
                    .query_map(params![fts_query, scope, k as i64], |row| row.get(0))
                    .map_err(|err| format!("search: {err}"))?
                    .filter_map(Result::ok)
                    .collect(),
                None => stmt
                    .query_map(params![fts_query, k as i64], |row| row.get(0))
                    .map_err(|err| format!("search: {err}"))?
                    .filter_map(Result::ok)
                    .collect(),
            }
        };
        let mut cells = Vec::new();
        for id in ids {
            if let Some(cell) = self.get(&id)? {
                cells.push(cell);
            }
        }
        Ok(cells)
    }

    pub fn link(&self, from: &str, to: &str, kind: &str) -> Result<(), String> {
        let conn = self.conn();
        conn.execute(
            "INSERT OR IGNORE INTO links(ref_from, ref_to, kind) VALUES (?1, ?2, ?3)",
            params![from, to, kind],
        )
        .map_err(|err| format!("link: {err}"))?;
        Ok(())
    }

    pub fn links_to(&self, id: &str, kind: Option<&str>) -> Result<Vec<String>, String> {
        let conn = self.conn();
        let mut out = Vec::new();
        {
            let mut stmt = match kind {
                Some(_) => conn
                    .prepare("SELECT ref_from FROM links WHERE ref_to = ?1 AND kind = ?2")
                    .map_err(|err| format!("prepare links: {err}"))?,
                None => conn
                    .prepare("SELECT ref_from FROM links WHERE ref_to = ?1")
                    .map_err(|err| format!("prepare links: {err}"))?,
            };
            let kind_owned = kind.map(str::to_string);
            let mapper = |row: &rusqlite::Row<'_>| row.get::<_, String>(0);
            let mapped = match kind_owned.as_deref() {
                Some(kind) => stmt.query_map(params![id, kind], mapper),
                None => stmt.query_map(params![id], mapper),
            }
            .map_err(|err| format!("links: {err}"))?;
            for row in mapped {
                out.push(row.map_err(|err| format!("links: {err}"))?);
            }
        }
        Ok(out)
    }

    pub fn touch(&self, id: &str) -> Result<(), String> {
        let now = now_ms();
        let conn = self.conn();
        conn.execute(
            "UPDATE cells SET access_count = access_count + 1, last_access = ?1 WHERE id = ?2",
            params![now, id],
        )
        .map_err(|err| format!("touch: {err}"))?;
        Ok(())
    }

    pub fn adjust_score(&self, id: &str, delta: f64) -> Result<(), String> {
        let conn = self.conn();
        conn.execute(
            "UPDATE cells SET score = MIN(1.0, MAX(0.0, score + ?1)) WHERE id = ?2",
            params![delta, id],
        )
        .map_err(|err| format!("adjust score: {err}"))?;
        Ok(())
    }

    pub fn set_status(&self, id: &str, status: &str) -> Result<(), String> {
        let conn = self.conn();
        conn.execute(
            "UPDATE cells SET status = ?1 WHERE id = ?2",
            params![status, id],
        )
        .map_err(|err| format!("set status: {err}"))?;
        Ok(())
    }

    /// Evict lowest-score cells of one scope down to `keep` cells. Returns
    /// the ids that were evicted. Goal cells are never evicted.
    pub fn evict(&self, scope: &str, keep: usize) -> Result<Vec<String>, String> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT id FROM cells WHERE scope = ?1 AND cell_type != 'goal'
                 ORDER BY score ASC, access_count ASC, ts ASC",
            )
            .map_err(|err| format!("evict select: {err}"))?;
        let ids: Vec<String> = stmt
            .query_map(params![scope], |row| row.get(0))
            .map_err(|err| format!("evict select: {err}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        let drop = ids.len().saturating_sub(keep);
        let removed: Vec<String> = ids.into_iter().take(drop).collect();
        for id in &removed {
            conn.execute("DELETE FROM cells WHERE id = ?1", params![id])
                .map_err(|err| format!("evict cells: {err}"))?;
            conn.execute("DELETE FROM cell_content WHERE id = ?1", params![id])
                .map_err(|err| format!("evict content: {err}"))?;
            conn.execute("DELETE FROM cell_fts WHERE id = ?1", params![id])
                .map_err(|err| format!("evict fts: {err}"))?;
            conn.execute(
                "DELETE FROM links WHERE ref_from = ?1 OR ref_to = ?2",
                params![id, id],
            )
            .map_err(|err| format!("evict links: {err}"))?;
        }
        Ok(removed)
    }

    pub fn stats(&self) -> Result<MemoryStats, String> {
        let conn = self.conn();
        let cells: usize = conn
            .query_row("SELECT COUNT(*) FROM cells", [], |row| {
                row.get::<_, i64>(0).map(|value| value as usize)
            })
            .map_err(|err| format!("stats cells: {err}"))?;
        let by_type: Vec<(String, usize)> = {
            let mut stmt = conn
                .prepare("SELECT cell_type, COUNT(*) FROM cells GROUP BY cell_type ORDER BY 2 DESC")
                .map_err(|err| format!("stats types: {err}"))?;
            let mapped = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as usize)))
                .map_err(|err| format!("stats types: {err}"))?;
            mapped.filter_map(Result::ok).collect()
        };
        let by_scope: Vec<(String, usize)> = {
            let mut stmt = conn
                .prepare("SELECT scope, COUNT(*) FROM cells GROUP BY scope ORDER BY 2 DESC")
                .map_err(|err| format!("stats scopes: {err}"))?;
            let mapped = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as usize)))
                .map_err(|err| format!("stats scopes: {err}"))?;
            mapped.filter_map(Result::ok).collect()
        };
        let content_bytes: usize = conn
            .query_row(
                "SELECT COALESCE(SUM(LENGTH(content)), 0) FROM cell_content",
                [],
                |row| row.get::<_, i64>(0).map(|value| value as usize),
            )
            .map_err(|err| format!("stats content: {err}"))?;
        let artifacts: usize = std::fs::read_dir(&self.artifact_dir)
            .map(|entries| entries.filter_map(Result::ok).count())
            .unwrap_or(0);
        let artifact_bytes: u64 = std::fs::read_dir(&self.artifact_dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| entry.metadata().ok())
                    .map(|meta| meta.len())
                    .sum()
            })
            .unwrap_or(0);
        Ok(MemoryStats {
            cells,
            by_type,
            by_scope,
            content_bytes,
            artifacts,
            artifact_bytes,
        })
    }

    // ---- artifacts -------------------------------------------------------

    /// Store a large text payload under its content digest. Idempotent.
    pub fn put_artifact(&self, text: &str) -> Result<Artifact, String> {
        let digest = sha256_hex(text);
        let path = self.artifact_dir.join(&digest);
        if !path.exists() {
            let tmp = self.artifact_dir.join(format!(".{digest}.tmp"));
            std::fs::write(&tmp, text).map_err(|err| format!("write artifact: {err}"))?;
            std::fs::rename(&tmp, &path).map_err(|err| format!("rename artifact: {err}"))?;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(Artifact {
            digest,
            path: path.to_string_lossy().to_string(),
            bytes: text.len(),
        })
    }

    pub fn read_artifact(&self, digest: &str) -> Result<String, String> {
        if !digest
            .chars()
            .all(|character| character.is_ascii_hexdigit())
        {
            return Err("invalid artifact digest".to_string());
        }
        let path = self.artifact_dir.join(digest);
        std::fs::read_to_string(&path)
            .map_err(|err| format!("read artifact {}: {err}", path.display()))
    }

    /// Keep small text inline; move large text to the artifact store and
    /// return a bounded summary with the artifact digest.
    pub fn summarize(&self, text: &str, inline_bytes: usize) -> Result<Value, String> {
        if text.len() <= inline_bytes {
            return Ok(json!({ "bytes": text.len(), "summary": text }));
        }
        let artifact = self.put_artifact(text)?;
        let prefix: String = text.chars().take(400).collect();
        Ok(json!({
            "bytes": text.len(),
            "artifact": artifact.digest,
            "summary": format!("{prefix}…[artifact {} ({} bytes)]", artifact.digest, text.len()),
        }))
    }

    // ---- goals -----------------------------------------------------------

    pub fn put_goal(&self, input: GoalInput) -> Result<Cell, String> {
        let content = json!({
            "objective": input.objective,
            "acceptance": input.acceptance,
        });
        let cell = self.put(CellInput {
            scope: input.scope,
            cell_type: "goal".to_string(),
            content,
            score: 1.0,
            ttl_s: 0,
            status: "pending".to_string(),
            created_by: input.created_by,
            ts: input.ts,
        })?;
        let conn = self.conn();
        conn.execute(
            "INSERT OR IGNORE INTO goals(id, kind, parent, owner, assignee, deadline_ms, priority)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                cell.id,
                input.kind,
                input.parent,
                input.owner,
                input.assignee,
                input.deadline_ms,
                input.priority.clamp(0, 9),
            ],
        )
        .map_err(|err| format!("put goal: {err}"))?;
        Ok(cell)
    }

    pub fn goal(&self, id: &str) -> Result<Option<Goal>, String> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT g.id, g.kind, g.parent, g.owner, g.assignee, g.deadline_ms, g.priority,
                        g.progress_done, g.progress_total, g.result_ref, c.status, c.scope, cc.content, c.ts
                 FROM goals g JOIN cells c ON c.id = g.id JOIN cell_content cc ON cc.id = g.id
                 WHERE g.id = ?1",
                params![id],
                |row| {
                    let content: String = row.get(12)?;
                    let content: Value =
                        serde_json::from_str(&content).unwrap_or(Value::String(content));
                    Ok(Goal {
                        id: row.get(0)?,
                        kind: row.get(1)?,
                        parent: row.get(2)?,
                        owner: row.get(3)?,
                        assignee: row.get(4)?,
                        deadline_ms: row.get(5)?,
                        priority: row.get(6)?,
                        progress_done: row.get(7)?,
                        progress_total: row.get(8)?,
                        result_ref: row.get(9)?,
                        status: row.get(10)?,
                        scope: row.get(11)?,
                        content,
                        ts: row.get(13)?,
                    })
                },
            )
            .optional()
            .map_err(|err| format!("get goal: {err}"))?;
        Ok(row)
    }

    pub fn goals_by_parent(&self, parent: &str) -> Result<Vec<Goal>, String> {
        let conn = self.conn();
        let ids: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT g.id FROM goals g JOIN cells c ON c.id = g.id WHERE g.parent = ?1 ORDER BY g.priority ASC, c.ts ASC")
                .map_err(|err| format!("prepare children: {err}"))?;
            let mapped = stmt
                .query_map(params![parent], |row| row.get(0))
                .map_err(|err| format!("children: {err}"))?;
            mapped.filter_map(Result::ok).collect()
        };
        drop(conn);
        let mut out = Vec::new();
        for id in ids {
            if let Some(goal) = self.goal(&id)? {
                out.push(goal);
            }
        }
        Ok(out)
    }

    pub fn open_goals(&self, scope: &str, limit: usize) -> Result<Vec<Goal>, String> {
        let ids: Vec<String> = {
            let conn = self.conn();
            let mut stmt = conn
                .prepare(
                    "SELECT g.id FROM goals g JOIN cells c ON c.id = g.id
                     WHERE c.scope = ?1 AND c.status NOT IN ('done', 'failed')
                     ORDER BY g.priority ASC, c.ts ASC LIMIT ?2",
                )
                .map_err(|err| format!("prepare open goals: {err}"))?;
            let mapped = stmt
                .query_map(params![scope, limit as i64], |row| row.get(0))
                .map_err(|err| format!("open goals: {err}"))?;
            mapped.filter_map(Result::ok).collect()
        };
        let mut out = Vec::new();
        for id in ids {
            if let Some(goal) = self.goal(&id)? {
                out.push(goal);
            }
        }
        Ok(out)
    }

    pub fn set_goal_progress(&self, id: &str, done: i64, total: i64) -> Result<(), String> {
        let conn = self.conn();
        conn.execute(
            "UPDATE goals SET progress_done = ?1, progress_total = ?2 WHERE id = ?3",
            params![done.max(0), total.max(done), id],
        )
        .map_err(|err| format!("goal progress: {err}"))?;
        Ok(())
    }

    pub fn set_goal_status(
        &self,
        id: &str,
        status: &str,
        result_ref: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.conn();
        conn.execute(
            "UPDATE cells SET status = ?1 WHERE id = ?2",
            params![status, id],
        )
        .map_err(|err| format!("goal status cells: {err}"))?;
        conn.execute(
            "UPDATE goals SET result_ref = COALESCE(?1, result_ref) WHERE id = ?2",
            params![result_ref, id],
        )
        .map_err(|err| format!("goal status: {err}"))?;
        if status == "done" {
            conn.execute(
                "UPDATE goals SET progress_done = MAX(progress_done, progress_total) WHERE id = ?1",
                params![id],
            )
            .map_err(|err| format!("goal done progress: {err}"))?;
        }
        Ok(())
    }

    /// Roll up child statuses to the parent: blocked wins, then failed, then
    /// done only when every child is done. Returns the new parent status.
    pub fn rollup_goal(&self, id: &str) -> Result<Option<String>, String> {
        let children = self.goals_by_parent(id)?;
        if children.is_empty() {
            return Ok(None);
        }
        let new_status = if children.iter().any(|goal| goal.status == "blocked") {
            "blocked"
        } else if children.iter().any(|goal| goal.status == "failed") {
            "failed"
        } else if children.iter().all(|goal| goal.status == "done") {
            "done"
        } else if children
            .iter()
            .any(|goal| goal.status == "active" || goal.status == "pending")
        {
            "active"
        } else {
            "pending"
        };
        self.set_goal_status(id, new_status, None)?;
        Ok(Some(new_status.to_string()))
    }

    // ---- generic metadata ------------------------------------------------

    pub fn meta_get(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn();
        conn.query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| format!("meta get: {err}"))
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(|err| format!("meta set: {err}"))?;
        Ok(())
    }

    // ---- per-session goal bookkeeping ------------------------------------

    pub fn session_goal(&self, session: &str) -> Result<Option<String>, String> {
        self.meta_get(&format!("session_goal:{session}"))
    }

    pub fn set_session_goal(&self, session: &str, goal_id: &str) -> Result<(), String> {
        self.meta_set(&format!("session_goal:{session}"), goal_id)
    }
}

/// Minimal HTTP client for the local llama-server `/embedding` endpoint.
/// Reads a single JSON response and accepts the common llama.cpp/OpenAI
/// response shapes. The caller falls back to FTS5 on any error.
pub fn embed_text(url: &str, text: &str) -> Result<Vec<f32>, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "embedding URL must use http://".to_string())?;
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, "/embedding".to_string()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse::<u16>()
                .map_err(|_| "invalid embedding port".to_string())?,
        ),
        None => (authority, 80u16),
    };
    let body = serde_json::to_string(&json!({"input": text}))
        .map_err(|err| format!("encode embedding request: {err}"))?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect((host, port))
        .map_err(|err| format!("embedding endpoint unavailable: {err}"))?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
    stream
        .write_all(request.as_bytes())
        .map_err(|err| format!("embedding request write: {err}"))?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|err| format!("embedding response read: {err}"))?;
    let text = String::from_utf8_lossy(&raw);
    let (headers, payload) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| "malformed embedding response".to_string())?;
    let status = headers.lines().next().unwrap_or("");
    if !status.contains(" 200") {
        return Err(format!(
            "embedding endpoint HTTP error: {}",
            payload.chars().take(200).collect::<String>()
        ));
    }
    let value: Value =
        serde_json::from_str(payload).map_err(|err| format!("embedding response json: {err}"))?;
    let first = value
        .as_array()
        .and_then(|items| items.first())
        .cloned()
        .unwrap_or_else(|| value.clone());
    let vector = if let Some(items) = first.get("embedding").and_then(Value::as_array) {
        // llama-server batch shape: [{"index":0,"embedding":[[...]]}]
        if items.first().is_some_and(Value::is_array) {
            items[0].as_array().cloned().unwrap_or_default()
        } else {
            items.clone()
        }
    } else if let Some(items) = first.pointer("/data/0/embedding").and_then(Value::as_array) {
        items.clone()
    } else if let Some(items) = first.pointer("/embeddings/0").and_then(Value::as_array) {
        items.clone()
    } else {
        return Err("embedding response has no vector".to_string());
    };
    let vector: Vec<f32> = vector
        .iter()
        .filter_map(|item| item.as_f64().map(|number| number as f32))
        .collect();
    if vector.is_empty() {
        return Err("embedding response vector is empty".to_string());
    }
    Ok(vector)
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a == 0.0 || norm_b == 0.0 {
        0.0
    } else {
        dot / (norm_a.sqrt() * norm_b.sqrt())
    }
}

/// Quote each whitespace-separated token and OR them together for FTS5.
fn fts_query(query: &str) -> String {
    query
        .split_whitespace()
        .map(|token| {
            let escaped = token.replace('"', "\"\"");
            format!("\"{escaped}\"")
        })
        .collect::<Vec<_>>()
        .join(" OR ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("harnessos-memory-{nanos}"))
    }

    fn open() -> MemoryStore {
        MemoryStore::open(&temp_dir()).expect("open")
    }

    fn input(scope: &str, cell_type: &str, content: Value) -> CellInput {
        CellInput {
            ts: 1000,
            ..CellInput::new(scope, cell_type, content)
        }
    }

    #[test]
    fn put_is_content_addressed_and_idempotent() {
        let store = open();
        let a = store
            .put(input("session", "fact", json!({"k": "v", "n": 1})))
            .expect("put");
        let b = store
            .put(input("session", "fact", json!({"k": "v", "n": 1})))
            .expect("put again");
        assert_eq!(a.id, b.id, "same content+ts must be the same cell");
        assert!(a.id.starts_with("m-"));
        assert_eq!(a.digest, b.digest);
        let listed = store.list(Some("session"), 10, 0).expect("list");
        assert_eq!(listed.len(), 1);
    }

    #[test]
    fn search_finds_substrings_with_scope_filter() {
        let store = open();
        store
            .put(input(
                "session",
                "fact",
                json!({"text": "файловый менеджер создан"}),
            ))
            .expect("session cell");
        store
            .put(input("os", "fact", json!({"text": "другой каталог"})))
            .expect("os cell");
        let hits = store.search("файловый менеджер", None, 5).expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].scope, "session");
        let scoped = store.search("каталог", Some("os"), 5).expect("scoped");
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].scope, "os");
        let none = store.search("нет такого слова", None, 5).expect("none");
        assert!(none.is_empty());
    }

    #[test]
    fn links_touch_and_score() {
        let store = open();
        let a = store
            .put(input("session", "note", json!({"t": "a"})))
            .expect("a");
        let b = store
            .put(input("session", "note", json!({"t": "b"})))
            .expect("b");
        store.link(&a.id, &b.id, "parent").expect("link");
        assert_eq!(
            store.links_to(&b.id, None).expect("links"),
            vec![a.id.clone()]
        );
        store.touch(&b.id).expect("touch");
        store.adjust_score(&b.id, 0.5).expect("score");
        let b = store.get(&b.id).expect("get").expect("cell");
        assert_eq!(b.access_count, 1);
        assert!((b.score - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn artifacts_and_summaries_round_trip() {
        let store = open();
        let small = store.summarize("hello", 4000).expect("small");
        assert_eq!(small["summary"], "hello");
        assert!(small.get("artifact").is_none());
        let big = "x".repeat(10_000);
        let large = store.summarize(&big, 4000).expect("large");
        let digest = large["artifact"].as_str().expect("artifact").to_string();
        assert!(large["summary"].as_str().unwrap().contains("artifact"));
        let restored = store.read_artifact(&digest).expect("read");
        assert_eq!(restored, big);
    }

    #[test]
    fn goals_roll_up_statuses() {
        let store = open();
        let root = store
            .put_goal(GoalInput {
                scope: "session".to_string(),
                kind: "global".to_string(),
                parent: None,
                owner: "session".to_string(),
                assignee: None,
                objective: "создать приложение".to_string(),
                acceptance: None,
                deadline_ms: None,
                priority: 5,
                created_by: "agent".to_string(),
                ts: 1,
            })
            .expect("root");
        let mut child_ids = Vec::new();
        for name in ["a", "b"] {
            let child = store
                .put_goal(GoalInput {
                    scope: "session".to_string(),
                    kind: "local".to_string(),
                    parent: Some(root.id.clone()),
                    owner: "session".to_string(),
                    assignee: Some(format!("worker-{name}")),
                    objective: format!("шаг {name}"),
                    acceptance: None,
                    deadline_ms: None,
                    priority: 5,
                    created_by: "agent".to_string(),
                    ts: 2,
                })
                .expect("child");
            store
                .set_goal_status(&child.id, "active", None)
                .expect("active");
            child_ids.push(child.id);
        }
        let children = store.goals_by_parent(&root.id).expect("children");
        assert_eq!(children.len(), 2);
        let after_active = store.rollup_goal(&root.id).expect("rollup");
        assert_eq!(after_active.as_deref(), Some("active"));

        for id in &child_ids {
            store.set_goal_status(id, "done", None).expect("done");
        }
        assert_eq!(
            store.rollup_goal(&root.id).expect("rollup").as_deref(),
            Some("done")
        );

        store
            .set_goal_status(&child_ids[0], "blocked", None)
            .expect("blocked");
        assert_eq!(
            store.rollup_goal(&root.id).expect("rollup").as_deref(),
            Some("blocked")
        );
        let root_goal = store.goal(&root.id).expect("goal").expect("exists");
        assert_eq!(root_goal.kind, "global");
    }

    #[test]
    fn session_goal_mapping_persists_across_reopen() {
        let dir = temp_dir();
        let session = "s-abc123";
        {
            let store = MemoryStore::open(&dir).expect("open");
            let goal = store
                .put_goal(GoalInput {
                    scope: "session".to_string(),
                    kind: "global".to_string(),
                    parent: None,
                    owner: session.to_string(),
                    assignee: None,
                    objective: "задача".to_string(),
                    acceptance: None,
                    deadline_ms: None,
                    priority: 5,
                    created_by: "agent".to_string(),
                    ts: 3,
                })
                .expect("goal");
            store.set_session_goal(session, &goal.id).expect("set");
        }
        let store = MemoryStore::open(&dir).expect("reopen");
        let id = store
            .session_goal(session)
            .expect("session goal")
            .expect("id");
        assert!(store.goal(&id).expect("goal").is_some());
    }

    #[test]
    fn evict_keeps_highest_scores_and_never_goals() {
        let store = open();
        let goal = store
            .put_goal(GoalInput {
                scope: "session".to_string(),
                kind: "local".to_string(),
                parent: None,
                owner: "session".to_string(),
                assignee: None,
                objective: "g".to_string(),
                acceptance: None,
                deadline_ms: None,
                priority: 5,
                created_by: "agent".to_string(),
                ts: 1,
            })
            .expect("goal");
        let mut cells = Vec::new();
        for index in 0..4 {
            let mut entry = input("session", "note", json!({ "i": index }));
            entry.score = index as f64 * 0.1;
            cells.push(store.put(entry).expect("cell"));
        }
        let removed = store.evict("session", 3).expect("evict");
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0], cells[0].id, "lowest score goes first");
        assert!(store.get(&goal.id).expect("goal cell").is_some());
        assert_eq!(store.list(Some("session"), 10, 0).expect("list").len(), 4);
    }

    #[test]
    fn stats_count_types_and_scopes() {
        let store = open();
        store
            .put(input("session", "fact", json!({"x": 1})))
            .expect("f");
        store
            .put(input("agent", "note", json!({"x": 2})))
            .expect("n");
        let stats = store.stats().expect("stats");
        assert_eq!(stats.cells, 2);
        assert_eq!(stats.by_scope.len(), 2);
        assert!(stats.by_type.iter().any(|(kind, _)| kind == "fact"));
    }
    #[test]
    fn embed_client_parses_llama_response_and_cosine() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let body = r#"{"embedding":[1.0,2.0,3.0]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });
        let url = format!("http://{addr}/embedding");
        let vector = embed_text(&url, "привет").expect("embedding");
        assert_eq!(vector, vec![1.0, 2.0, 3.0]);
        assert!(cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) > 0.99);
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
        server.join().expect("server");
        assert!(embed_text("http://127.0.0.1:1/embedding", "x").is_err());
    }

    #[test]
    fn embed_client_parses_llama_batch_shape() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let body = r#"[{"index":0,"embedding":[[1.0,2.0,3.0]]}]"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });
        let url = format!("http://{addr}/embedding");
        let vector = embed_text(&url, "привет").expect("batch embedding");
        assert_eq!(vector, vec![1.0, 2.0, 3.0]);
        server.join().expect("server");
    }
}
