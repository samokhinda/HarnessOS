//! SQLite session store (WAL) for agentd.
//!
//! Schema:
//!   sessions(id, created_at, updated_at, model, model_profile, model_source,
//!            steps, tokens_in, tokens_out)
//!   messages(session_id, seq, role, content, ts)
//!
//! The store is intentionally small: one connection, one process (agentd).

use rusqlite::{params, Connection};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionModel {
    pub model: String,
    pub profile: String,
    pub source: String,
}

pub struct SessionStore {
    conn: Connection,
}

impl SessionStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .map_err(|err| format!("cannot open {}: {err}", path.display()))?;
        let _: String = conn
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .map_err(|err| format!("WAL mode failed: {err}"))?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|err| format!("synchronous pragma failed: {err}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                 id TEXT PRIMARY KEY,
                 created_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL,
                 model TEXT NOT NULL,
                 model_profile TEXT NOT NULL DEFAULT '',
                 model_source TEXT NOT NULL DEFAULT 'agent_default',
                 steps INTEGER NOT NULL DEFAULT 0,
                 tokens_in INTEGER NOT NULL DEFAULT 0,
                 tokens_out INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS messages (
                 session_id TEXT NOT NULL,
                 seq INTEGER NOT NULL,
                 role TEXT NOT NULL,
                 content TEXT NOT NULL,
                 ts INTEGER NOT NULL,
                 PRIMARY KEY (session_id, seq)
             );",
        )
        .map_err(|err| format!("schema creation failed: {err}"))?;
        ensure_column(
            &conn,
            "sessions",
            "model_profile",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column(
            &conn,
            "sessions",
            "model_source",
            "TEXT NOT NULL DEFAULT 'agent_default'",
        )?;
        Ok(Self { conn })
    }

    pub fn create_session(&self, model: &str) -> Result<String, String> {
        let id = new_session_id();
        self.create_session_with_id(&id, model, "", "agent_default")?;
        Ok(id)
    }

    /// Create a session with a caller-provided id (the control plane creates
    /// chat sessions before the first message) and its selected model.
    pub fn create_session_with_id(
        &self,
        id: &str,
        model: &str,
        model_profile: &str,
        model_source: &str,
    ) -> Result<(), String> {
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO sessions(id, created_at, updated_at, model, model_profile, model_source, steps, tokens_in, tokens_out)
                 VALUES (?1, ?2, ?2, ?3, ?4, ?5, 0, 0, 0)",
                params![id, now, model, model_profile, model_source],
            )
            .map_err(|err| format!("insert session failed: {err}"))?;
        Ok(())
    }

    pub fn ensure_session(
        &self,
        id: &str,
        model: &str,
        model_profile: &str,
        model_source: &str,
    ) -> Result<(), String> {
        if self.session_exists(id)? {
            return Ok(());
        }
        self.create_session_with_id(id, model, model_profile, model_source)
    }

    pub fn session_model(&self, id: &str) -> Result<Option<SessionModel>, String> {
        self.conn
            .query_row(
                "SELECT model, model_profile, model_source FROM sessions WHERE id = ?1",
                params![id],
                |row| {
                    Ok(SessionModel {
                        model: row.get(0)?,
                        profile: row.get(1)?,
                        source: row.get(2)?,
                    })
                },
            )
            .map(Some)
            .or_else(|err| match err {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(format!("session model lookup failed: {other}")),
            })
    }

    pub fn set_session_model(
        &self,
        session: &str,
        model: &str,
        model_profile: &str,
        model_source: &str,
    ) -> Result<(), String> {
        let now = now_ms();
        self.conn
            .execute(
                "UPDATE sessions SET model = ?2, model_profile = ?3, model_source = ?4, updated_at = ?5 WHERE id = ?1",
                params![session, model, model_profile, model_source, now],
            )
            .map_err(|err| format!("update session model failed: {err}"))?;
        Ok(())
    }

    pub fn session_exists(&self, id: &str) -> Result<bool, String> {
        self.conn
            .query_row("SELECT 1 FROM sessions WHERE id = ?1", params![id], |_| {
                Ok(())
            })
            .map(|_| true)
            .or_else(|err| match err {
                rusqlite::Error::QueryReturnedNoRows => Ok(false),
                other => Err(format!("session lookup failed: {other}")),
            })
    }

    pub fn append(&self, session: &str, role: &str, content: &str) -> Result<(), String> {
        let seq: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE session_id = ?1",
                params![session],
                |row| row.get(0),
            )
            .map_err(|err| format!("seq lookup failed: {err}"))?;
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO messages(session_id, seq, role, content, ts) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![session, seq, role, content, now],
            )
            .map_err(|err| format!("append message failed: {err}"))?;
        self.conn
            .execute(
                "UPDATE sessions SET updated_at = ?2 WHERE id = ?1",
                params![session, now],
            )
            .map_err(|err| format!("touch session failed: {err}"))?;
        Ok(())
    }

    pub fn messages(&self, session: &str) -> Result<Vec<StoredMessage>, String> {
        let mut statement = self
            .conn
            .prepare("SELECT role, content FROM messages WHERE session_id = ?1 ORDER BY seq")
            .map_err(|err| format!("prepare messages failed: {err}"))?;
        let rows = statement
            .query_map(params![session], |row| {
                Ok(StoredMessage {
                    role: row.get(0)?,
                    content: row.get(1)?,
                })
            })
            .map_err(|err| format!("query messages failed: {err}"))?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row.map_err(|err| format!("read message failed: {err}"))?);
        }
        Ok(result)
    }

    pub fn update_usage(
        &self,
        session: &str,
        steps: u64,
        tokens_in: u64,
        tokens_out: u64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE sessions SET steps = ?2, tokens_in = ?3, tokens_out = ?4, updated_at = ?5
                 WHERE id = ?1",
                params![
                    session,
                    steps as i64,
                    tokens_in as i64,
                    tokens_out as i64,
                    now_ms()
                ],
            )
            .map_err(|err| format!("update usage failed: {err}"))?;
        Ok(())
    }

    pub fn sessions_count(&self) -> Result<i64, String> {
        self.conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
            .map_err(|err| format!("count sessions failed: {err}"))
    }
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|err| format!("read schema failed: {err}"))?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|err| format!("read schema failed: {err}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| format!("read schema failed: {err}"))?;
    if columns.iter().any(|name| name == column) {
        return Ok(());
    }
    conn.execute(
        &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
        [],
    )
    .map_err(|err| format!("migrate {table}.{column} failed: {err}"))?;
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn new_session_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("s-{:x}", nanos ^ (std::process::id() as u128))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("harnessos-sessions-{nanos}.db"))
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    #[test]
    fn stores_and_reads_messages() {
        let path = temp_db();
        let store = SessionStore::open(&path).expect("open");
        let session = store.create_session("test-model").expect("session");
        assert!(store.session_exists(&session).unwrap());
        store.append(&session, "user", "hello").unwrap();
        store.append(&session, "assistant", "hi").unwrap();
        let messages = store.messages(&session).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[1].content, "hi");

        store.update_usage(&session, 3, 100, 20).unwrap();
        assert_eq!(store.sessions_count().unwrap(), 1);

        drop(store);
        cleanup(&path);
    }

    #[test]
    fn unknown_session_is_detected() {
        let path = temp_db();
        let store = SessionStore::open(&path).expect("open");
        assert!(!store.session_exists("s-missing").unwrap());
        drop(store);
        cleanup(&path);
    }

    #[test]
    fn persists_across_reopen() {
        let path = temp_db();
        {
            let store = SessionStore::open(&path).expect("open");
            let session = store.create_session("m").expect("session");
            store.append(&session, "user", "before restart").unwrap();
        }
        let store = SessionStore::open(&path).expect("reopen");
        let sessions = store.sessions_count().unwrap();
        assert_eq!(sessions, 1);
        drop(store);
        cleanup(&path);
    }

    #[test]
    fn session_model_roundtrip() {
        let path = temp_db();
        let store = SessionStore::open(&path).expect("open");
        store
            .create_session_with_id("s-1", "deepseek-flash", "deepseek", "agent_default")
            .expect("create");
        let model = store.session_model("s-1").unwrap().unwrap();
        assert_eq!(model.model, "deepseek-flash");
        assert_eq!(model.profile, "deepseek");
        assert_eq!(model.source, "agent_default");
        store
            .set_session_model("s-1", "local-model", "local", "user")
            .unwrap();
        let updated = store.session_model("s-1").unwrap().unwrap();
        assert_eq!(updated.profile, "local");
        assert_eq!(updated.source, "user");
        store.ensure_session("s-1", "x", "x", "user").unwrap();
        assert!(store.session_exists("s-1").unwrap());
        drop(store);
        cleanup(&path);
    }

    #[test]
    fn migrates_old_sessions_table_without_model_columns() {
        let path = temp_db();
        {
            let conn = rusqlite::Connection::open(&path).expect("old db");
            conn.execute_batch(
                "CREATE TABLE sessions (
                     id TEXT PRIMARY KEY,
                     created_at INTEGER NOT NULL,
                     updated_at INTEGER NOT NULL,
                     model TEXT NOT NULL,
                     steps INTEGER NOT NULL DEFAULT 0,
                     tokens_in INTEGER NOT NULL DEFAULT 0,
                     tokens_out INTEGER NOT NULL DEFAULT 0
                 );",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO sessions(id, created_at, updated_at, model) VALUES ('s-old', 1, 1, 'local-model')",
                [],
            )
            .unwrap();
        }
        let store = SessionStore::open(&path).expect("migrate");
        let model = store.session_model("s-old").unwrap().unwrap();
        assert_eq!(model.model, "local-model");
        assert_eq!(model.profile, "");
        assert_eq!(model.source, "agent_default");
        drop(store);
        cleanup(&path);
    }
}
