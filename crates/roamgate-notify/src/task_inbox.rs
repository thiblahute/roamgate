//! The task inbox (notifications/task-inbox.ts): the newest 500 task events
//! of the last 24 hours, in a private SQLite file next to settings.json
//! (`<settings.json>.task-inbox.sqlite`), shared by every client of the
//! server whatever their Web Push enrollment, with its read state.
//!
//! An event is kept at once; its terminal and workspace label, read from
//! Herdr afterwards, are added to its row only while the same database
//! handle is open. An entry's target (where opening it goes) is given only
//! while its connection is ready and still connects to what it did when the
//! event came (its recovery fingerprint).
//!
//! Opened through [`SqliteDb::open`] (0600 file in a 0700 directory, WAL),
//! schema version 1. A file the Bun server made (version 0, the same
//! table) is taken as it is; `isRead`, which came later, is added in place.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use roamgate_base::log::NowFn;
use roamgate_base::paths::DataContext;
use roamgate_base::settings::js_trim;
use roamgate_base::sqlite::{SqliteDb, SqliteError, SqliteSpec, Synchronous, VersionRule};
use rusqlite::params;
use serde_json::{Map, Value, json};

/// How long an event is kept.
pub const RETENTION_MS: i64 = 24 * 60 * 60 * 1000;
/// How many events are kept at most.
pub const MAX_ENTRIES: i64 = 500;
pub const SCHEMA_VERSION: i64 = 1;

/// The schema (contract/storage/sqlite/task-inbox.sql).
pub const SCHEMA: &str = "
  CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    receivedAt INTEGER NOT NULL,
    kind TEXT NOT NULL,
    agent TEXT NOT NULL,
    title TEXT,
    connectionId TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    connectionLabel TEXT NOT NULL,
    workspaceLabel TEXT,
    tabLabel TEXT,
    workspaceId TEXT,
    paneId TEXT,
    terminalId TEXT,
    isRead INTEGER NOT NULL DEFAULT 0
  )
";

fn spec() -> SqliteSpec<'static> {
    SqliteSpec {
        name: "task inbox",
        busy_timeout_ms: 1_000,
        foreign_keys: false,
        synchronous: Synchronous::Full,
        incremental_vacuum: false,
        schema: SCHEMA,
        user_version: SCHEMA_VERSION,
        versions: VersionRule::Exact,
    }
}

/// `<settings.json>.task-inbox.sqlite`.
pub fn task_inbox_path(settings_path: &Path) -> PathBuf {
    let mut name = settings_path.as_os_str().to_owned();
    name.push(".task-inbox.sqlite");
    PathBuf::from(name)
}

/// The connection an event came from.
#[derive(Debug, Clone)]
pub struct Source {
    pub connection_id: String,
    /// The connection's recovery fingerprint when the event came.
    pub fingerprint: String,
    pub connection_label: String,
}

/// What Herdr said of an event's pane and workspace afterwards.
#[derive(Debug, Clone, Default)]
pub struct Metadata {
    pub terminal_id: Option<String>,
    pub workspace_label: Option<String>,
}

/// A label as kept: trimmed, at most 200 UTF-16 units (`slice(0, 200)`),
/// None when empty.
fn label(value: Option<&str>) -> Option<String> {
    let trimmed = js_trim(value?);
    let mut units = 0;
    let kept: String = trimmed
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 200
        })
        .collect();
    (!kept.is_empty()).then_some(kept)
}

fn text<'a>(event: &'a Value, key: &str) -> Option<&'a str> {
    event.get(key).and_then(Value::as_str)
}

struct Open {
    db: SqliteDb,
    /// Which opening this is: an enrichment only updates its own.
    handle: u64,
}

pub type PathFn = Arc<dyn Fn() -> std::io::Result<PathBuf> + Send + Sync>;

/// The inbox: its database opened on first use, again after a close or a
/// failed open.
pub struct TaskInbox {
    context: DataContext,
    path: PathFn,
    now: NowFn,
    storage: Mutex<Option<Open>>,
    openings: AtomicU64,
}

fn open(context: &DataContext, path: &Path) -> Result<SqliteDb, SqliteError> {
    let db = SqliteDb::open(context, path, spec())?;
    db.conn.execute_batch("PRAGMA secure_delete = ON")?;
    let transaction = db.conn.unchecked_transaction()?;
    let has_read: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('events') WHERE name = 'isRead'",
        [],
        |row| row.get(0),
    )?;
    if has_read == 0 {
        transaction
            .execute_batch("ALTER TABLE events ADD COLUMN isRead INTEGER NOT NULL DEFAULT 0")?;
    }
    transaction.commit()?;
    Ok(db)
}

impl TaskInbox {
    pub fn new(context: DataContext, path: PathFn, now: NowFn) -> Self {
        Self {
            context,
            path,
            now,
            storage: Mutex::new(None),
            openings: AtomicU64::new(0),
        }
    }

    fn with<T>(
        &self,
        run: impl FnOnce(&SqliteDb, u64) -> Result<T, SqliteError>,
    ) -> Result<T, SqliteError> {
        let mut storage = self.storage.lock().unwrap();
        if storage.is_none() {
            let path = (self.path)()?;
            let db = open(&self.context, &path)?;
            let handle = self.openings.fetch_add(1, Ordering::SeqCst) + 1;
            *storage = Some(Open { db, handle });
        }
        let open = storage.as_ref().expect("opened");
        run(&open.db, open.handle)
    }

    fn cutoff(&self) -> i64 {
        (self.now)() - RETENTION_MS
    }

    /// Keeps a task event (`kind`, `agent`, `title`, `workspaceId`,
    /// `paneId`, `terminalId`, `workspaceLabel`, `tabLabel`) at once, then
    /// adds what `enrich` reads to its row while the same database stays
    /// open.
    pub async fn add<F>(
        &self,
        event: &Value,
        source: &Source,
        received_at: i64,
        enrich: Option<F>,
    ) -> Result<(), SqliteError>
    where
        F: Future<Output = Metadata>,
    {
        let cutoff = self.cutoff();
        let (id, handle) = self.with(|db, handle| {
            let transaction = db.conn.unchecked_transaction()?;
            transaction.execute(
                "INSERT INTO events ( receivedAt, kind, agent, title, connectionId, fingerprint, connectionLabel, workspaceLabel, tabLabel, workspaceId, paneId, terminalId ) VALUES ( ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12 )",
                params![
                    received_at,
                    text(event, "kind").unwrap_or("completed"),
                    label(text(event, "agent")).unwrap_or_else(|| "Agent".into()),
                    label(text(event, "title")),
                    source.connection_id,
                    source.fingerprint,
                    label(Some(&source.connection_label)).unwrap_or_else(|| "Herdr".into()),
                    label(text(event, "workspaceLabel")),
                    label(text(event, "tabLabel")),
                    text(event, "workspaceId"),
                    text(event, "paneId"),
                    text(event, "terminalId"),
                ],
            )?;
            let id = transaction.last_insert_rowid();
            transaction.execute("DELETE FROM events WHERE receivedAt <= ?", params![cutoff])?;
            transaction.execute(
                "DELETE FROM events WHERE id IN ( SELECT id FROM events ORDER BY receivedAt DESC, id DESC LIMIT -1 OFFSET ? )",
                params![MAX_ENTRIES],
            )?;
            transaction.commit()?;
            Ok((id, handle))
        })?;
        let Some(enrich) = enrich else {
            return Ok(());
        };
        // The receipt is committed before the host reads; only this
        // opening's row is updated.
        let metadata = enrich.await;
        if metadata.terminal_id.is_none() && metadata.workspace_label.is_none() {
            return Ok(());
        }
        let storage = self.storage.lock().unwrap();
        if let Some(open) = storage.as_ref().filter(|open| open.handle == handle) {
            open.db.conn.execute(
                "UPDATE events SET terminalId = COALESCE(?, terminalId), workspaceLabel = COALESCE(?, workspaceLabel) WHERE id = ?",
                params![
                    metadata.terminal_id,
                    label(metadata.workspace_label.as_deref()),
                    id
                ],
            )?;
        }
        Ok(())
    }

    /// The entries of the last 24 hours, newest first (`TaskInboxEntry`):
    /// a target only when `generation_for` gives the connection's
    /// generation for the fingerprint the event came with.
    pub fn list(
        &self,
        generation_for: impl Fn(&str, &str) -> Option<u64>,
    ) -> Result<Vec<Value>, SqliteError> {
        let cutoff = self.cutoff();
        self.with(|db, _| {
            db.conn
                .execute("DELETE FROM events WHERE receivedAt <= ?", params![cutoff])?;
            let mut statement = db.conn.prepare(
                "SELECT id, receivedAt, kind, agent, title, connectionId, fingerprint, connectionLabel, workspaceLabel, tabLabel, workspaceId, paneId, terminalId, isRead FROM events WHERE receivedAt > ? ORDER BY receivedAt DESC, id DESC",
            )?;
            let rows = statement.query_map(params![cutoff], |row| {
                let connection_id: String = row.get(5)?;
                let fingerprint: String = row.get(6)?;
                let workspace_id: Option<String> = row.get(10)?;
                let pane_id: Option<String> = row.get(11)?;
                let terminal_id: Option<String> = row.get(12)?;
                let is_read: i64 = row.get(13)?;
                let mut entry = Map::new();
                entry.insert("id".into(), json!(row.get::<_, i64>(0)?));
                entry.insert("receivedAt".into(), json!(row.get::<_, i64>(1)?));
                entry.insert("kind".into(), json!(row.get::<_, String>(2)?));
                entry.insert("agent".into(), json!(row.get::<_, String>(3)?));
                entry.insert("title".into(), json!(row.get::<_, Option<String>>(4)?));
                entry.insert(
                    "connectionLabel".into(),
                    json!(row.get::<_, String>(7)?),
                );
                entry.insert(
                    "workspaceLabel".into(),
                    json!(row.get::<_, Option<String>>(8)?),
                );
                entry.insert("tabLabel".into(), json!(row.get::<_, Option<String>>(9)?));
                entry.insert("read".into(), json!(is_read == 1));
                let filled = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.is_empty());
                let target = match generation_for(&connection_id, &fingerprint) {
                    Some(generation)
                        if filled(&workspace_id) && filled(&pane_id) && filled(&terminal_id) =>
                    {
                        json!({
                            "connectionId": connection_id,
                            "runtimeGeneration": generation,
                            "workspaceId": workspace_id,
                            "paneId": pane_id,
                            "terminalId": terminal_id,
                        })
                    }
                    _ => Value::Null,
                };
                entry.insert("target".into(), target);
                Ok(Value::Object(entry))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// How many entries of the last 24 hours are unread.
    pub fn unread_count(&self) -> Result<i64, SqliteError> {
        let cutoff = self.cutoff();
        self.with(|db, _| {
            Ok(db.conn.query_row(
                "SELECT COUNT(*) AS count FROM events WHERE isRead = 0 AND receivedAt > ?",
                params![cutoff],
                |row| row.get(0),
            )?)
        })
    }

    /// Marks an entry read, for every client.
    pub fn mark_read(&self, id: i64) -> Result<(), SqliteError> {
        let cutoff = self.cutoff();
        self.with(|db, _| {
            db.conn.execute(
                "UPDATE events SET isRead = 1 WHERE id = ? AND isRead = 0 AND receivedAt > ?",
                params![id, cutoff],
            )?;
            Ok(())
        })
    }

    /// Closes the database; the next use opens it again.
    pub fn close(&self) {
        self.storage.lock().unwrap().take();
    }
}

#[cfg(test)]
mod tests;
