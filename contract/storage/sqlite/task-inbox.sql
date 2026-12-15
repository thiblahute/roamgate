-- The statements the server runs on this database (crates/roamgate-notify,
-- task_inbox.rs, through roamgate-base's SqliteDb::open), whitespace
-- collapsed, ? where the code puts a value.

-- module: crates/roamgate-notify/src/task_inbox.rs
PRAGMA busy_timeout = 1000;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS events ( id INTEGER PRIMARY KEY AUTOINCREMENT, receivedAt INTEGER NOT NULL, kind TEXT NOT NULL, agent TEXT NOT NULL, title TEXT, connectionId TEXT NOT NULL, fingerprint TEXT NOT NULL, connectionLabel TEXT NOT NULL, workspaceLabel TEXT, tabLabel TEXT, workspaceId TEXT, paneId TEXT, terminalId TEXT, isRead INTEGER NOT NULL DEFAULT 0 ); PRAGMA user_version = 1; COMMIT;
PRAGMA secure_delete = ON;
SELECT COUNT(*) FROM pragma_table_info('events') WHERE name = 'isRead';
ALTER TABLE events ADD COLUMN isRead INTEGER NOT NULL DEFAULT 0;
INSERT INTO events ( receivedAt, kind, agent, title, connectionId, fingerprint, connectionLabel, workspaceLabel, tabLabel, workspaceId, paneId, terminalId ) VALUES ( ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12 );
DELETE FROM events WHERE receivedAt <= ?;
DELETE FROM events WHERE id IN ( SELECT id FROM events ORDER BY receivedAt DESC, id DESC LIMIT -1 OFFSET ? );
UPDATE events SET terminalId = COALESCE(?, terminalId), workspaceLabel = COALESCE(?, workspaceLabel) WHERE id = ?;
SELECT id, receivedAt, kind, agent, title, connectionId, fingerprint, connectionLabel, workspaceLabel, tabLabel, workspaceId, paneId, terminalId, isRead FROM events WHERE receivedAt > ? ORDER BY receivedAt DESC, id DESC;
SELECT COUNT(*) AS count FROM events WHERE isRead = 0 AND receivedAt > ?;
UPDATE events SET isRead = 1 WHERE id = ? AND isRead = 0 AND receivedAt > ?;
