//! What installed tools need from their namespace beyond writing records:
//! paged queries, deletion, a small key-value store and monitor definitions.
//! Every statement is bound to the tool's id.

use rusqlite::{OptionalExtension, params, params_from_iter, types::Value as Sql};
use serde_json::Value;

use super::{Record, ToolStore};
use crate::error::{AppError, AppResult};

pub const MAX_PAGE: u32 = 500;
/// Oldest records go first past this, per tool: a tool cannot fill the disk.
const RECORD_CAP: i64 = 200_000;
const MAX_KEYS: i64 = 500;
const MAX_KEY: usize = 120;
const MAX_VALUE: usize = 16 * 1024;

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub series: Option<String>,
    /// Unix milliseconds, inclusive.
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl Query {
    fn clause(&self, tool: &str, data_type: &str) -> (String, Vec<Sql>) {
        let mut sql = String::from("tool_id = ? AND data_type = ? AND time >= ? AND time <= ?");
        let mut args = vec![
            Sql::Text(tool.to_string()),
            Sql::Text(data_type.to_string()),
            Sql::Integer(self.from.unwrap_or(i64::MIN)),
            Sql::Integer(self.to.unwrap_or(i64::MAX)),
        ];
        if let Some(series) = &self.series {
            sql.push_str(" AND series = ?");
            args.push(Sql::Text(series.clone()));
        }
        (sql, args)
    }
}

pub struct Page {
    pub items: Vec<Record>,
    pub next_cursor: Option<String>,
}

/// A monitor as stored; `config` belongs to the tool system.
#[derive(Debug, Clone)]
pub struct MonitorRow {
    pub tool_id: String,
    pub id: String,
    pub config: String,
    /// `None` until the first verdict.
    pub down: Option<bool>,
    pub failures: u32,
    pub next_run: i64,
}

impl ToolStore<'_> {
    fn check_type(&self, data_type: &str) -> AppResult<()> {
        self.declaration
            .data_types
            .iter()
            .any(|t| t.id == data_type)
            .then_some(())
            .ok_or_else(|| AppError::invalid("The tool did not declare that data type."))
    }

    /// Newest first, `limit` at a time.
    pub fn query(
        &self,
        data_type: &str,
        query: &Query,
        limit: u32,
        cursor: Option<&str>,
    ) -> AppResult<Page> {
        self.check_type(data_type)?;
        let limit = limit.clamp(1, MAX_PAGE);
        let (mut sql, mut args) = query.clause(self.id(), data_type);

        if let Some(cursor) = cursor {
            let (time, row) = cursor
                .split_once(':')
                .and_then(|(t, r)| Some((t.parse::<i64>().ok()?, r.parse::<i64>().ok()?)))
                .ok_or_else(|| AppError::invalid("Bad page cursor."))?;
            sql.push_str(" AND (time < ? OR (time = ? AND rowid < ?))");
            args.extend([Sql::Integer(time), Sql::Integer(time), Sql::Integer(row)]);
        }
        args.push(Sql::Integer(i64::from(limit) + 1));

        let db = self.hub.db();
        let mut statement = db.prepare(&format!(
            "SELECT id, series, time, data, rowid FROM records WHERE {sql}
             ORDER BY time DESC, rowid DESC LIMIT ?"
        ))?;
        let mut rows = statement
            .query_map(params_from_iter(args), |r| {
                let data: String = r.get(3)?;
                Ok((
                    Record {
                        id: r.get(0)?,
                        series: r.get(1)?,
                        time: r.get(2)?,
                        data: serde_json::from_str(&data).unwrap_or(Value::Null),
                    },
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|(record, row)| format!("{}:{row}", record.time));

        Ok(Page {
            items: rows.into_iter().map(|(record, _)| record).collect(),
            next_cursor,
        })
    }

    /// Delete matching records, and what of them was still waiting to be sent.
    pub fn delete(&self, data_type: &str, query: &Query) -> AppResult<u64> {
        self.check_type(data_type)?;
        let (sql, args) = query.clause(self.id(), data_type);
        let mut db = self.hub.db();
        let tx = db.transaction()?;

        tx.execute(
            &format!(
                "DELETE FROM queue WHERE tool_id = ? AND json_extract(payload, '$.id') IN
                   (SELECT id FROM records WHERE {sql})"
            ),
            params_from_iter(std::iter::once(Sql::Text(self.id().to_string())).chain(args.clone())),
        )?;
        let deleted = tx.execute(
            &format!("DELETE FROM records WHERE {sql}"),
            params_from_iter(args),
        )?;
        tx.commit()?;

        Ok(deleted as u64)
    }

    /// Keep the namespace within its cap. Cheap enough to call now and then.
    pub fn trim(&self) -> AppResult<()> {
        self.hub.db().execute(
            "DELETE FROM records WHERE tool_id = ?1 AND rowid IN (
               SELECT rowid FROM records WHERE tool_id = ?1
               ORDER BY time DESC LIMIT -1 OFFSET ?2)",
            params![self.id(), RECORD_CAP],
        )?;
        Ok(())
    }

    pub fn kv_get(&self, key: &str) -> AppResult<Option<Value>> {
        check_key(key)?;
        let text: Option<String> = self
            .hub
            .db()
            .query_row(
                "SELECT value FROM kv WHERE tool_id = ?1 AND key = ?2",
                params![self.id(), key],
                |r| r.get(0),
            )
            .optional()?;

        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn kv_set(&self, key: &str, value: &Value) -> AppResult<()> {
        check_key(key)?;
        let text = value.to_string();
        if text.len() > MAX_VALUE {
            return Err(AppError::new("limit", "A stored value is at most 16 KiB."));
        }

        let db = self.hub.db();
        let others: i64 = db.query_row(
            "SELECT COUNT(*) FROM kv WHERE tool_id = ?1 AND key != ?2",
            params![self.id(), key],
            |r| r.get(0),
        )?;
        if others >= MAX_KEYS {
            return Err(AppError::new("limit", "A tool keeps at most 500 keys."));
        }
        db.execute(
            "INSERT INTO kv (tool_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT (tool_id, key) DO UPDATE SET value = excluded.value",
            params![self.id(), key, text],
        )?;

        Ok(())
    }

    pub fn kv_delete(&self, key: &str) -> AppResult<()> {
        check_key(key)?;
        self.hub.db().execute(
            "DELETE FROM kv WHERE tool_id = ?1 AND key = ?2",
            params![self.id(), key],
        )?;
        Ok(())
    }
}

fn check_key(key: &str) -> AppResult<()> {
    if key.is_empty() || key.chars().count() > MAX_KEY {
        return Err(AppError::invalid("A key is 1 to 120 characters."));
    }
    Ok(())
}

impl super::Hub {
    /// Every monitor, or one tool's.
    pub fn monitor_rows(&self, tool: Option<&str>) -> AppResult<Vec<MonitorRow>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT tool_id, id, config, down, failures, next_run FROM monitors
             WHERE ?1 IS NULL OR tool_id = ?1 ORDER BY tool_id, id",
        )?;
        let rows = statement.query_map([tool], |r| {
            Ok(MonitorRow {
                tool_id: r.get(0)?,
                id: r.get(1)?,
                config: r.get(2)?,
                down: r.get(3)?,
                failures: r.get(4)?,
                next_run: r.get(5)?,
            })
        })?;

        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Add or replace a definition; its verdict starts over and it is due now.
    pub fn monitor_put(&self, tool: &str, id: &str, config: &str) -> AppResult<()> {
        self.db().execute(
            "INSERT INTO monitors (tool_id, id, config) VALUES (?1, ?2, ?3)
             ON CONFLICT (tool_id, id) DO UPDATE
             SET config = excluded.config, down = NULL, failures = 0, next_run = 0",
            params![tool, id, config],
        )?;
        Ok(())
    }

    pub fn monitor_delete(&self, tool: &str, id: Option<&str>) -> AppResult<()> {
        self.db().execute(
            "DELETE FROM monitors WHERE tool_id = ?1 AND (?2 IS NULL OR id = ?2)",
            params![tool, id],
        )?;
        Ok(())
    }

    /// Record a verdict. Does nothing if the monitor is gone meanwhile.
    pub fn monitor_state(&self, row: &MonitorRow) -> AppResult<()> {
        self.db().execute(
            "UPDATE monitors SET down = ?4, failures = ?5, next_run = ?6
             WHERE tool_id = ?1 AND id = ?2 AND config = ?3",
            params![
                row.tool_id,
                row.id,
                row.config,
                row.down,
                row.failures,
                row.next_run
            ],
        )?;
        Ok(())
    }
}
