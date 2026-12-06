//! # er-store
//!
//! Persistent state of **ENYELL RECOVER 2026** in SQLite:
//! recovery sessions (with progress, so they can be resumed), found items, recovered files
//! with their SHA-256, an auditable log, settings and plugin state.
//!
//! The schema is versioned with `PRAGMA user_version`; [`MIGRATIONS`] are applied in order,
//! each inside a transaction, so old databases are upgraded safely.

pub mod export;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Versioned migrations. Never edit an existing entry: append a new one.
pub const MIGRATIONS: &[&str] = &[
    // v1 — sessions, results, recovered files, logs, settings
    r#"
    CREATE TABLE sessions (
        id              INTEGER PRIMARY KEY AUTOINCREMENT,
        created_unix    INTEGER NOT NULL,
        updated_unix    INTEGER NOT NULL,
        source          TEXT NOT NULL,
        source_kind     TEXT NOT NULL,
        mode            TEXT NOT NULL,
        status          TEXT NOT NULL,
        progress        REAL NOT NULL DEFAULT 0,
        resume_offset   INTEGER NOT NULL DEFAULT 0,
        files_found     INTEGER NOT NULL DEFAULT 0,
        files_recovered INTEGER NOT NULL DEFAULT 0,
        bytes_scanned   INTEGER NOT NULL DEFAULT 0,
        destination     TEXT,
        options_json    TEXT NOT NULL DEFAULT '{}',
        error           TEXT
    );
    CREATE TABLE found_items (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id  INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        engine      TEXT NOT NULL,
        path        TEXT NOT NULL,
        name        TEXT NOT NULL,
        extension   TEXT NOT NULL,
        category    TEXT NOT NULL,
        size        INTEGER NOT NULL,
        deleted     INTEGER NOT NULL,
        quality     TEXT NOT NULL,
        modified    INTEGER,
        payload     TEXT NOT NULL
    );
    CREATE INDEX found_items_session ON found_items(session_id);
    CREATE TABLE recovered_files (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id  INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        item_id     INTEGER REFERENCES found_items(id) ON DELETE SET NULL,
        output      TEXT NOT NULL,
        sha256      TEXT NOT NULL,
        bytes       INTEGER NOT NULL,
        at_unix     INTEGER NOT NULL
    );
    CREATE TABLE logs (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id  INTEGER,
        at_unix     INTEGER NOT NULL,
        level       TEXT NOT NULL,
        message     TEXT NOT NULL
    );
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    "#,
    // v2 — plugin state
    r#"
    CREATE TABLE plugin_state (
        plugin_id   TEXT PRIMARY KEY,
        enabled     INTEGER NOT NULL,
        updated_unix INTEGER NOT NULL
    );
    "#,
    // v3 — where each found item lives on the source, so results can be recovered in a
    // later run of the app without scanning again
    r#"
    CREATE TABLE item_locators (
        item_id     INTEGER PRIMARY KEY REFERENCES found_items(id) ON DELETE CASCADE,
        locator     TEXT NOT NULL
    );
    "#,
];

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub id: i64,
    pub created_unix: i64,
    pub updated_unix: i64,
    pub source: String,
    pub source_kind: String,
    pub mode: String,
    pub status: String,
    pub progress: f64,
    pub resume_offset: i64,
    pub files_found: i64,
    pub files_recovered: i64,
    pub bytes_scanned: i64,
    pub destination: Option<String>,
    pub options_json: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FoundItem {
    pub id: i64,
    pub session_id: i64,
    pub engine: String,
    pub path: String,
    pub name: String,
    pub extension: String,
    pub category: String,
    pub size: i64,
    pub deleted: bool,
    /// Integrity verdict (carving) or chance (file systems).
    pub quality: String,
    pub modified: Option<i64>,
    /// Engine-specific JSON needed to recover the item later.
    pub payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveredFile {
    pub id: i64,
    pub session_id: i64,
    pub item_id: Option<i64>,
    pub output: String,
    pub sha256: String,
    pub bytes: i64,
    pub at_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: i64,
    pub session_id: Option<i64>,
    pub at_unix: i64,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stats {
    pub sessions: i64,
    pub completed_sessions: i64,
    pub files_found: i64,
    pub files_recovered: i64,
    pub bytes_recovered: i64,
    pub last_session_unix: Option<i64>,
}

pub struct Store {
    conn: Connection,
}

fn session_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: r.get(0)?,
        created_unix: r.get(1)?,
        updated_unix: r.get(2)?,
        source: r.get(3)?,
        source_kind: r.get(4)?,
        mode: r.get(5)?,
        status: r.get(6)?,
        progress: r.get(7)?,
        resume_offset: r.get(8)?,
        files_found: r.get(9)?,
        files_recovered: r.get(10)?,
        bytes_scanned: r.get(11)?,
        destination: r.get(12)?,
        options_json: r.get(13)?,
        error: r.get(14)?,
    })
}

const ITEM_COLS: &str = "id, session_id, engine, path, name, extension, category, size, deleted, quality, modified, payload";

fn item_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FoundItem> {
    Ok(FoundItem {
        id: r.get(0)?,
        session_id: r.get(1)?,
        engine: r.get(2)?,
        path: r.get(3)?,
        name: r.get(4)?,
        extension: r.get(5)?,
        category: r.get(6)?,
        size: r.get(7)?,
        deleted: r.get(8)?,
        quality: r.get(9)?,
        modified: r.get(10)?,
        payload: r.get(11)?,
    })
}

/// Filter for [`Store::query_items`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemQuery {
    pub session_id: i64,
    pub search: Option<String>,
    pub category: Option<String>,
    #[serde(default)]
    pub deleted_only: bool,
    /// Only files that were in a Recycle Bin: their original path is known from the `$I`
    /// record (it starts with a drive letter), or they still sit under `$Recycle.Bin`.
    #[serde(default)]
    pub recycle_bin_only: bool,
    /// `id` (default), `size`, `name` or `quality`.
    pub sort: Option<String>,
    pub limit: i64,
    #[serde(default)]
    pub offset: i64,
}

const SESSION_COLS: &str = "id, created_unix, updated_unix, source, source_kind, mode, status, progress, resume_offset, files_found, files_recovered, bytes_scanned, destination, options_json, error";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| StoreError::Other(e.to_string()))?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL").ok();
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut me = Self { conn };
        me.migrate()?;
        Ok(me)
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    fn migrate(&mut self) -> Result<()> {
        let current = self.schema_version()? as usize;
        if current > MIGRATIONS.len() {
            return Err(StoreError::Other(format!(
                "database schema v{current} is newer than this version of ENYELL RECOVER supports (v{})",
                MIGRATIONS.len()
            )));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    // ----- sessions -----
    pub fn create_session(
        &self,
        source: &str,
        source_kind: &str,
        mode: &str,
        options_json: &str,
    ) -> Result<i64> {
        let t = now();
        self.conn.execute(
            "INSERT INTO sessions (created_unix, updated_unix, source, source_kind, mode, status, options_json) VALUES (?1, ?1, ?2, ?3, ?4, 'running', ?5)",
            params![t, source, source_kind, mode, options_json],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_progress(
        &self,
        id: i64,
        progress: f64,
        resume_offset: u64,
        bytes_scanned: u64,
        files_found: i64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET progress=?2, resume_offset=?3, bytes_scanned=?4, files_found=?5, updated_unix=?6 WHERE id=?1",
            params![id, progress, resume_offset as i64, bytes_scanned as i64, files_found, now()],
        )?;
        Ok(())
    }

    pub fn set_status(&self, id: i64, status: &str, error: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET status=?2, error=?3, updated_unix=?4 WHERE id=?1",
            params![id, status, error, now()],
        )?;
        Ok(())
    }

    pub fn set_destination(&self, id: i64, dest: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET destination=?2, updated_unix=?3 WHERE id=?1",
            params![id, dest, now()],
        )?;
        Ok(())
    }

    pub fn session(&self, id: i64) -> Result<Option<Session>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {SESSION_COLS} FROM sessions WHERE id=?1"),
                [id],
                session_row,
            )
            .optional()?)
    }

    pub fn sessions(&self, limit: i64) -> Result<Vec<Session>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {SESSION_COLS} FROM sessions ORDER BY id DESC LIMIT ?1"
        ))?;
        let rows = st
            .query_map([limit], session_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Sessions that were interrupted (app closed or crashed while running/paused).
    pub fn resumable_sessions(&self) -> Result<Vec<Session>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {SESSION_COLS} FROM sessions WHERE status IN ('running','paused','interrupted') ORDER BY id DESC"
        ))?;
        let rows = st
            .query_map([], session_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Called at start-up: sessions left "running" by a previous process become "interrupted".
    pub fn mark_interrupted(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE sessions SET status='interrupted', updated_unix=?1 WHERE status IN ('running','paused')",
            [now()],
        )?)
    }

    pub fn delete_session(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM sessions WHERE id=?1", [id])?;
        Ok(())
    }

    // ----- found items -----
    pub fn add_items(&mut self, session_id: i64, items: &[FoundItem]) -> Result<Vec<i64>> {
        let tx = self.conn.transaction()?;
        let mut ids = Vec::with_capacity(items.len());
        {
            let mut st = tx.prepare(
                "INSERT INTO found_items (session_id, engine, path, name, extension, category, size, deleted, quality, modified, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for it in items {
                st.execute(params![
                    session_id,
                    it.engine,
                    it.path,
                    it.name,
                    it.extension,
                    it.category,
                    it.size,
                    it.deleted,
                    it.quality,
                    it.modified,
                    it.payload
                ])?;
                ids.push(tx.last_insert_rowid());
            }
        }
        tx.execute(
            "UPDATE sessions SET files_found=(SELECT COUNT(*) FROM found_items WHERE session_id=?1), updated_unix=?2 WHERE id=?1",
            params![session_id, now()],
        )?;
        tx.commit()?;
        Ok(ids)
    }

    pub fn items(
        &self,
        session_id: i64,
        search: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<FoundItem>> {
        Ok(self
            .query_items(&ItemQuery {
                session_id,
                search: search.map(String::from),
                limit,
                offset,
                ..Default::default()
            })?
            .0)
    }

    /// Filtered, paginated items plus the total number of matches.
    pub fn query_items(&self, q: &ItemQuery) -> Result<(Vec<FoundItem>, i64)> {
        let pattern = format!("%{}%", q.search.as_deref().unwrap_or(""));
        let cat = q.category.clone().unwrap_or_default();
        let order = match q.sort.as_deref() {
            Some("size") => "size DESC",
            Some("name") => "name COLLATE NOCASE",
            Some("quality") => "quality",
            _ => "id",
        };
        let filter = "session_id=?1 AND (path LIKE ?2 OR name LIKE ?2) AND (?3 = '' OR category = ?3) AND (?4 = 0 OR deleted = 1) AND (?5 = 0 OR path GLOB '[A-Za-z]:*' OR path LIKE '/$Recycle.Bin/%')";
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM found_items WHERE {filter}"),
            params![
                q.session_id,
                pattern,
                cat,
                q.deleted_only,
                q.recycle_bin_only
            ],
            |r| r.get(0),
        )?;
        let mut st = self.conn.prepare(&format!(
            "SELECT {ITEM_COLS} FROM found_items WHERE {filter} ORDER BY {order} LIMIT ?6 OFFSET ?7"
        ))?;
        let rows = st
            .query_map(
                params![
                    q.session_id,
                    pattern,
                    cat,
                    q.deleted_only,
                    q.recycle_bin_only,
                    q.limit,
                    q.offset
                ],
                item_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((rows, total))
    }

    /// Item counts per category for one session.
    pub fn category_counts(&self, session_id: i64) -> Result<Vec<(String, i64)>> {
        let mut st = self.conn.prepare("SELECT category, COUNT(*) FROM found_items WHERE session_id=?1 GROUP BY category ORDER BY 2 DESC")?;
        let rows = st
            .query_map([session_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn item(&self, id: i64) -> Result<Option<FoundItem>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {ITEM_COLS} FROM found_items WHERE id=?1"),
                [id],
                item_row,
            )
            .optional()?)
    }

    /// Saves how to read items back from the source (engine-specific JSON), by item id.
    pub fn set_locators(&mut self, locators: &[(i64, String)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare(
                "INSERT OR REPLACE INTO item_locators (item_id, locator) VALUES (?1, ?2)",
            )?;
            for (id, loc) in locators {
                st.execute(params![id, loc])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Locators of a session's items: the given ids, or all of them (in id order) when `ids`
    /// is `None`. Items without a locator are left out.
    pub fn locators(&self, session_id: i64, ids: Option<&[i64]>) -> Result<Vec<(i64, String)>> {
        let mut st = self.conn.prepare(
            "SELECT l.item_id, l.locator FROM item_locators l JOIN found_items i ON i.id = l.item_id
             WHERE i.session_id = ?1 ORDER BY l.item_id",
        )?;
        let rows = st
            .query_map([session_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(match ids {
            None => rows,
            Some(ids) => {
                let want: std::collections::HashSet<i64> = ids.iter().copied().collect();
                rows.into_iter()
                    .filter(|(id, _)| want.contains(id))
                    .collect()
            }
        })
    }

    /// Whether any item of the session can be read back from its source.
    pub fn has_locators(&self, session_id: i64) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM item_locators l JOIN found_items i ON i.id = l.item_id WHERE i.session_id = ?1)",
            [session_id],
            |r| r.get::<_, bool>(0),
        )?)
    }

    // ----- recovered files -----
    pub fn add_recovered(
        &self,
        session_id: i64,
        item_id: Option<i64>,
        output: &str,
        sha256: &str,
        bytes: u64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO recovered_files (session_id, item_id, output, sha256, bytes, at_unix) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![session_id, item_id, output, sha256, bytes as i64, now()],
        )?;
        let id = self.conn.last_insert_rowid();
        self.conn.execute(
            "UPDATE sessions SET files_recovered=(SELECT COUNT(*) FROM recovered_files WHERE session_id=?1), updated_unix=?2 WHERE id=?1",
            params![session_id, now()],
        )?;
        Ok(id)
    }

    pub fn recovered(&self, session_id: Option<i64>, limit: i64) -> Result<Vec<RecoveredFile>> {
        let mut st = self.conn.prepare(
            "SELECT id, session_id, item_id, output, sha256, bytes, at_unix FROM recovered_files
             WHERE (?1 IS NULL OR session_id=?1) ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = st
            .query_map(params![session_id, limit], |r| {
                Ok(RecoveredFile {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    item_id: r.get(2)?,
                    output: r.get(3)?,
                    sha256: r.get(4)?,
                    bytes: r.get(5)?,
                    at_unix: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ----- logs -----
    pub fn log(&self, session_id: Option<i64>, level: &str, message: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO logs (session_id, at_unix, level, message) VALUES (?1, ?2, ?3, ?4)",
            params![session_id, now(), level, message],
        )?;
        Ok(())
    }

    pub fn logs(&self, session_id: Option<i64>, limit: i64) -> Result<Vec<LogEntry>> {
        let mut st = self.conn.prepare(
            "SELECT id, session_id, at_unix, level, message FROM logs WHERE (?1 IS NULL OR session_id=?1) ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = st
            .query_map(params![session_id, limit], |r| {
                Ok(LogEntry {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    at_unix: r.get(2)?,
                    level: r.get(3)?,
                    message: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ----- settings & plugins -----
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn plugin_enabled(&self, id: &str) -> Result<Option<bool>> {
        Ok(self
            .conn
            .query_row(
                "SELECT enabled FROM plugin_state WHERE plugin_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_plugin_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO plugin_state (plugin_id, enabled, updated_unix) VALUES (?1, ?2, ?3)
             ON CONFLICT(plugin_id) DO UPDATE SET enabled=excluded.enabled, updated_unix=excluded.updated_unix",
            params![id, enabled, now()],
        )?;
        Ok(())
    }

    pub fn stats(&self) -> Result<Stats> {
        Ok(self.conn.query_row(
            "SELECT
               (SELECT COUNT(*) FROM sessions),
               (SELECT COUNT(*) FROM sessions WHERE status='completed'),
               (SELECT COUNT(*) FROM found_items),
               (SELECT COUNT(*) FROM recovered_files),
               (SELECT COALESCE(SUM(bytes),0) FROM recovered_files),
               (SELECT MAX(created_unix) FROM sessions)",
            [],
            |r| {
                Ok(Stats {
                    sessions: r.get(0)?,
                    completed_sessions: r.get(1)?,
                    files_found: r.get(2)?,
                    files_recovered: r.get(3)?,
                    bytes_recovered: r.get(4)?,
                    last_session_unix: r.get(5)?,
                })
            },
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> FoundItem {
        FoundItem {
            id: 0,
            session_id: 0,
            engine: "ntfs".into(),
            path: format!("/docs/{name}"),
            name: name.into(),
            extension: "pdf".into(),
            category: "document".into(),
            size: 1234,
            deleted: true,
            quality: "good".into(),
            modified: Some(1_700_000_000),
            payload: "{}".into(),
        }
    }

    #[test]
    fn migrations_run_once_and_upgrade_old_databases() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("er.db");
        {
            // Simulate a v1 database.
            let c = Connection::open(&path).unwrap();
            c.execute_batch(MIGRATIONS[0]).unwrap();
            c.pragma_update(None, "user_version", 1).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len() as i64);
        s.set_plugin_enabled("x", true).unwrap();
        drop(s);
        let s = Store::open(&path).unwrap(); // idempotent
        assert_eq!(s.plugin_enabled("x").unwrap(), Some(true));
    }

    #[test]
    fn recycle_bin_filter_keeps_only_files_that_were_in_a_recycle_bin() {
        let mut s = Store::in_memory().unwrap();
        let id = s.create_session("C:", "volume", "quick", "{}").unwrap();
        let at = |p: &str| FoundItem {
            path: p.into(),
            ..item("x.pdf")
        };
        s.add_items(
            id,
            &[
                at(r"C:\Users\Ana\Documents\x.pdf"), // emptied bin, original path known
                at("/$Recycle.Bin/S-1-5-21/$RAB12CD.pdf"), // still in the bin folder
                at("/Users/Ana/Documents/x.pdf"),    // deleted without the bin
                at("/$Orphans/x.pdf"),
            ],
        )
        .unwrap();
        let q = |only| ItemQuery {
            session_id: id,
            recycle_bin_only: only,
            limit: 100,
            ..Default::default()
        };
        assert_eq!(s.query_items(&q(false)).unwrap().1, 4);
        let (rows, n) = s.query_items(&q(true)).unwrap();
        assert_eq!(n, 2);
        assert!(rows
            .iter()
            .all(|r| r.path.starts_with("C:") || r.path.starts_with("/$Recycle.Bin/")));
    }

    #[test]
    fn locators_are_kept_per_item_and_removed_with_the_session() {
        let mut s = Store::in_memory().unwrap();
        let a = s.create_session("D:", "volume", "quick", "{}").unwrap();
        let b = s.create_session("E:", "volume", "quick", "{}").unwrap();
        let ia = s
            .add_items(a, &[item("a.pdf"), item("b.pdf"), item("c.pdf")])
            .unwrap();
        let ib = s.add_items(b, &[item("x.pdf")]).unwrap();
        assert!(!s.has_locators(a).unwrap());
        s.set_locators(&[
            (ia[0], "{\"n\":0}".into()),
            (ia[2], "{\"n\":2}".into()),
            (ib[0], "{}".into()),
        ])
        .unwrap();
        assert!(s.has_locators(a).unwrap());
        let all = s.locators(a, None).unwrap();
        assert_eq!(
            all.iter().map(|x| x.0).collect::<Vec<_>>(),
            vec![ia[0], ia[2]]
        );
        // Asking for an item of another session or one without a locator returns nothing for it.
        let some = s.locators(a, Some(&[ia[1], ia[2], ib[0]])).unwrap();
        assert_eq!(some, vec![(ia[2], "{\"n\":2}".to_string())]);
        s.delete_session(a).unwrap();
        assert!(s.locators(a, None).unwrap().is_empty());
        assert_eq!(s.locators(b, None).unwrap().len(), 1);
    }

    #[test]
    fn session_lifecycle_items_and_stats() {
        let mut s = Store::in_memory().unwrap();
        let id = s
            .create_session("disk:1", "physical_device", "quick", "{}")
            .unwrap();
        let ids = s
            .add_items(id, &[item("a.pdf"), item("b.pdf"), item("report.pdf")])
            .unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(s.items(id, Some("report"), 50, 0).unwrap().len(), 1);
        s.update_progress(id, 0.5, 4096, 8192, 3).unwrap();
        s.add_recovered(id, Some(ids[0]), "D:/out/a.pdf", "abc", 1234)
            .unwrap();
        s.set_status(id, "completed", None).unwrap();
        let sess = s.session(id).unwrap().unwrap();
        assert_eq!(
            (sess.files_found, sess.files_recovered, sess.status.as_str()),
            (3, 1, "completed")
        );
        let st = s.stats().unwrap();
        assert_eq!(
            (
                st.sessions,
                st.completed_sessions,
                st.files_found,
                st.files_recovered,
                st.bytes_recovered
            ),
            (1, 1, 3, 1, 1234)
        );
        s.delete_session(id).unwrap();
        assert_eq!(s.stats().unwrap().files_found, 0);
    }

    #[test]
    fn interrupted_sessions_are_detected() {
        let s = Store::in_memory().unwrap();
        let a = s.create_session("img", "image_file", "deep", "{}").unwrap();
        let b = s
            .create_session("img2", "image_file", "deep", "{}")
            .unwrap();
        s.set_status(b, "completed", None).unwrap();
        assert_eq!(s.mark_interrupted().unwrap(), 1);
        let r = s.resumable_sessions().unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].id, r[0].status.as_str()), (a, "interrupted"));
    }

    #[test]
    fn logs_and_settings() {
        let s = Store::in_memory().unwrap();
        s.log(None, "info", "app started").unwrap();
        s.set_setting("language", "es").unwrap();
        s.set_setting("language", "en").unwrap();
        assert_eq!(s.setting("language").unwrap().as_deref(), Some("en"));
        assert_eq!(s.logs(None, 10).unwrap()[0].message, "app started");
    }
}
