//! The SQLite file: schema and opening. Queries live with what they serve.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::AppResult;

const VERSION: i64 = 3;

// `account` is '' for what belongs to the device rather than a member.
const SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE tools (
  id TEXT PRIMARY KEY,
  declaration TEXT NOT NULL,
  muted INTEGER NOT NULL DEFAULT 0,
  retention_days INTEGER NOT NULL
);
CREATE TABLE records (
  tool_id TEXT NOT NULL,
  id TEXT NOT NULL,
  data_type TEXT NOT NULL,
  series TEXT NOT NULL,
  time INTEGER NOT NULL,
  data TEXT NOT NULL,
  PRIMARY KEY (tool_id, id)
);
CREATE INDEX records_time ON records (tool_id, data_type, time);
CREATE TABLE coverage (tool_id TEXT NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL, every INTEGER NOT NULL);
CREATE INDEX coverage_end ON coverage (tool_id, end);
CREATE TABLE consent (
  account TEXT NOT NULL,
  tool_id TEXT NOT NULL,
  status TEXT NOT NULL,
  snapshot TEXT,
  enabled TEXT NOT NULL DEFAULT '[]',
  consented_at INTEGER,
  reason TEXT,
  pending_off INTEGER NOT NULL DEFAULT 0,
  heartbeat_paused INTEGER NOT NULL DEFAULT 0,
  failures INTEGER NOT NULL DEFAULT 0,
  not_before INTEGER NOT NULL DEFAULT 0,
  web_records INTEGER,
  PRIMARY KEY (account, tool_id)
);
CREATE TABLE queue (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  account TEXT NOT NULL,
  tool_id TEXT NOT NULL,
  data_type TEXT NOT NULL,
  version INTEGER NOT NULL,
  time INTEGER NOT NULL,
  payload TEXT NOT NULL
);
CREATE INDEX queue_tool ON queue (account, tool_id, seq);
CREATE TABLE notifications (
  source TEXT NOT NULL,
  account TEXT NOT NULL,
  id TEXT NOT NULL,
  created INTEGER NOT NULL,
  category TEXT NOT NULL,
  severity TEXT NOT NULL,
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  tool_id TEXT,
  path TEXT,
  read INTEGER NOT NULL DEFAULT 0,
  read_pending INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (source, account, id)
);
CREATE INDEX notifications_created ON notifications (created);
";

/// Added in version 2: what installed tools keep besides records.
const SCHEMA_2: &str = "
CREATE TABLE kv (tool_id TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (tool_id, key));
CREATE TABLE monitors (
  tool_id TEXT NOT NULL,
  id TEXT NOT NULL,
  config TEXT NOT NULL,
  down INTEGER,
  failures INTEGER NOT NULL DEFAULT 0,
  next_run INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (tool_id, id)
);
";

/// Added in version 3: finding a tool's oldest records without sorting them.
const SCHEMA_3: &str = "
CREATE INDEX records_age ON records (tool_id, time);
";

fn prepare(path: &Path) -> Result<Connection, rusqlite::Error> {
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    // Deleting local data should remove it from the file, not just unlink it.
    db.pragma_update(None, "secure_delete", "ON")?;

    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;

    if version < VERSION {
        let missing: String = [(1, SCHEMA), (2, SCHEMA_2), (3, SCHEMA_3)]
            .iter()
            .filter(|(added, _)| *added > version)
            .map(|(_, sql)| *sql)
            .collect();
        db.execute_batch(&format!(
            "BEGIN; {missing} PRAGMA user_version = {VERSION}; COMMIT;"
        ))?;
    }

    Ok(db)
}

/// Open or create the database, owner-only. A file that cannot be read is moved
/// aside rather than stopping the app; consent is then gone, so nothing syncs.
pub(super) fn open(path: &Path) -> AppResult<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }

    // Create it private before SQLite does with the default mode; the WAL files
    // copy the database's mode.
    let mut options = std::fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    drop(options.open(path)?);

    match prepare(path) {
        Ok(db) => Ok(db),
        Err(e)
            if matches!(
                e.sqlite_error_code(),
                Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
            ) =>
        {
            tracing::error!("the data file is damaged, starting a new one: {e}");
            let mut aside = path.as_os_str().to_owned();
            aside.push(".damaged");
            std::fs::rename(path, aside)?;
            open(path)
        }
        Err(e) => Err(e.into()),
    }
}

pub(super) fn meta_get(db: &Connection, key: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub(super) fn meta_set(db: &Connection, key: &str, value: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub(super) fn meta_delete(db: &Connection, key: &str) -> AppResult<()> {
    db.execute("DELETE FROM meta WHERE key = ?1", [key])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_database_gains_only_what_it_lacks() {
        let dir = tempfile::tempdir().unwrap();
        for (version, schema) in [
            (0, String::new()),
            (1, SCHEMA.to_string()),
            (2, format!("{SCHEMA}{SCHEMA_2}")),
        ] {
            let path = dir.path().join(format!("{version}.db"));
            let db = Connection::open(&path).unwrap();
            db.execute_batch(&format!("{schema} PRAGMA user_version = {version};"))
                .unwrap();
            drop(db);

            let db = open(&path).unwrap();
            let found: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master
                     WHERE name IN ('records', 'monitors', 'records_age')",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(found, 3, "from {version}");
        }
    }
}
