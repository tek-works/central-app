//! The network half: consent, the queue, heartbeats and website notifications.
//!
//! Everything here runs under `Hub::net`, one operation at a time, and every
//! request is made as one named account.

use std::collections::HashMap;

use reqwest::Method;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{AppError, AppResult};

use super::*;

const RECONCILE_MS: i64 = 5 * 60_000;
const NOTIFY_MS: i64 = 2 * 60_000;
const PRUNE_MS: i64 = 60 * 60_000;
/// After a 404 (no such routes) or a refusal that will not change soon.
const UNAVAILABLE_MS: i64 = 60 * 60_000;
const OFFLINE_MS: i64 = 60_000;
const BACKOFF_MS: i64 = 30_000;
const BACKOFF_MAX_MS: i64 = 60 * 60_000;
const RECORD_BATCH: usize = 500;
const ALERT_BATCH: usize = 50;
/// Under the server's 1 MiB with room for the envelope.
const BATCH_BYTES: usize = 900_000;
const BATCHES_PER_FLUSH: usize = 10;
const SERVER_RETENTION_DAYS: u32 = 90;

pub(super) struct Timers {
    /// The account the rest describes.
    account: Option<String>,
    reconciled: Option<i64>,
    sync_blocked_until: i64,
    notified: Option<i64>,
    notify_blocked_until: i64,
    heartbeats: HashMap<String, i64>,
    web: WebState,
    retention_days: Option<u32>,
    pruned: Option<i64>,
}

impl Default for Timers {
    fn default() -> Self {
        Self {
            account: None,
            reconciled: None,
            sync_blocked_until: 0,
            notified: None,
            notify_blocked_until: 0,
            heartbeats: HashMap::new(),
            web: WebState::Unknown,
            retention_days: None,
            pruned: None,
        }
    }
}

enum Reply {
    Ok(String),
    /// 404: the server has no such route.
    Missing,
    ConsentRequired,
    /// The server will never take this request as it is.
    Invalid,
    /// Try again later.
    Later(AppError),
}

fn classify(status: u16, text: String) -> Reply {
    let error = || {
        crate::api::decode::<Value>(
            reqwest::StatusCode::from_u16(status).unwrap_or_default(),
            &text,
        )
        .err()
        .unwrap_or_else(|| AppError::new("server_error", "The request failed."))
    };

    match status {
        200..=299 => Reply::Ok(text),
        404 => Reply::Missing,
        // A daily or rate limit: wait, whatever the status, and keep the data.
        _ if error().code == "rate_limited" => Reply::Later(error()),
        403 if error().code == "consent_required" => Reply::ConsentRequired,
        400 | 413 | 422 => Reply::Invalid,
        _ => Reply::Later(error()),
    }
}

fn unavailable() -> AppError {
    AppError::new(
        "unavailable",
        "Web sync is not available on this server yet.",
    )
}

fn failed(reply: Reply) -> AppError {
    match reply {
        Reply::Missing => unavailable(),
        Reply::ConsentRequired => AppError::new("consent_required", "Consent is needed first."),
        Reply::Later(e) => e,
        Reply::Invalid => AppError::invalid("TekWorks refused the request."),
        Reply::Ok(_) => AppError::internal("not a failure"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    device_id: String,
    tool_id: String,
    declaration_version: u32,
    enabled: Vec<String>,
    #[serde(default)]
    record_count: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncState {
    sources: Vec<Source>,
    retention_days: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebItem {
    id: String,
    created_at: String,
    category: String,
    severity: String,
    title: String,
    body: String,
    path: Option<String>,
    read_at: Option<String>,
}

#[derive(Deserialize)]
struct WebPage {
    items: Vec<WebItem>,
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

struct Batch {
    data_type: String,
    version: u32,
    seqs: Vec<i64>,
    payloads: Vec<Value>,
}

impl Hub {
    fn timers(&self) -> MutexGuard<'_, Timers> {
        let mut timers = self.timers.lock().unwrap_or_else(|e| e.into_inner());
        let account = self.api.account_id();

        // Nothing learnt for one member carries over to another.
        if timers.account != account {
            *timers = Timers {
                account,
                pruned: timers.pruned,
                ..Default::default()
            };
        }

        timers
    }

    pub(super) fn web_state(&self) -> (WebState, Option<u32>) {
        let timers = self.timers();
        (timers.web, timers.retention_days)
    }

    fn account(&self) -> AppResult<String> {
        self.api.account_id().ok_or_else(AppError::unauthorized)
    }

    async fn call(
        &self,
        account: &str,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> AppResult<Reply> {
        let (status, text) = self
            .api
            .request_as(account, method, path, query, body)
            .await?;

        Ok(classify(status, text))
    }

    /// `GET /sync` for this device. `Ok(None)`: no sync routes.
    async fn sources(&self, account: &str) -> AppResult<Option<SyncState>> {
        let query = [("deviceId", self.device_id())];

        match self
            .call(account, Method::GET, "/sync", &query, None)
            .await?
        {
            Reply::Ok(text) => {
                let mut state: SyncState = serde_json::from_str(&text)
                    .map_err(|_| AppError::new("server_error", "Unexpected response."))?;
                state.sources.retain(|s| s.device_id == self.device_id);

                let mut timers = self.timers();
                timers.web = WebState::Available;
                timers.retention_days = Some(state.retention_days);

                Ok(Some(state))
            }
            Reply::Missing => {
                let until = self.now() + UNAVAILABLE_MS;
                let mut timers = self.timers();
                timers.web = WebState::Unavailable;
                timers.sync_blocked_until = until;

                Ok(None)
            }
            other => Err(failed(other)),
        }
    }

    /// `PUT /sync/{tool}`. Returns the source's record count.
    async fn put_source(
        &self,
        account: &str,
        tool: &str,
        snapshot: &Snapshot,
        enabled: &[String],
        heartbeat: bool,
    ) -> AppResult<i64> {
        let heartbeat = snapshot
            .heartbeat_sec
            .filter(|_| heartbeat && !enabled.is_empty());
        let body = json!({
            "deviceId": self.device_id,
            "deviceName": self.device_name(),
            "toolName": snapshot.tool_name,
            "declarationVersion": snapshot.declaration_version,
            "dataTypes": snapshot.data_types,
            "enabled": enabled,
            "heartbeatSec": heartbeat,
        });

        match self
            .call(
                account,
                Method::PUT,
                &format!("/sync/{tool}"),
                &[],
                Some(&body),
            )
            .await?
        {
            Reply::Ok(text) => Ok(serde_json::from_str::<Source>(&text)
                .map(|s| s.record_count)
                .unwrap_or(0)),
            other => Err(failed(other)),
        }
    }

    // ------------------------------------------------------------ Consent

    /// What the consent prompt shows. Needs the server: the retention period is
    /// its to state, and without sync routes there is nothing to consent to.
    pub async fn prompt(&self, tool: &str) -> AppResult<ConsentPrompt> {
        let _net = self.net.lock().await;
        let account = self.account()?;
        let declaration = self.tool(tool)?.declaration;
        let data_types = declaration.web_types();

        if data_types.is_empty() {
            return Err(AppError::invalid("This tool does not support the web."));
        }

        let state = self.sources(&account).await?.ok_or_else(unavailable)?;

        Ok(ConsentPrompt {
            tool_id: declaration.id,
            tool_name: declaration.name,
            declaration_version: declaration.declaration_version,
            account_id: account,
            device_name: self.device_name(),
            data_types,
            retention_days: if state.retention_days == 0 {
                SERVER_RETENTION_DAYS
            } else {
                state.retention_days
            },
            heartbeat_sec: declaration.heartbeat_sec,
        })
    }

    /// The member accepted a prompt. `account` and `version` are what it showed.
    pub async fn accept(
        &self,
        tool: &str,
        version: u32,
        account: &str,
        enabled: Vec<String>,
    ) -> AppResult<()> {
        let _net = self.net.lock().await;

        if self.account()? != account {
            return Err(AppError::account_changed());
        }

        let declaration = self.tool(tool)?.declaration;

        if declaration.declaration_version != version {
            return Err(AppError::invalid(
                "The tool changed while you were deciding. Review it again.",
            ));
        }

        let snapshot = declaration.snapshot();
        // In declaration order, without repeats.
        let chosen: Vec<String> = snapshot
            .data_types
            .iter()
            .filter(|t| enabled.contains(&t.id))
            .map(|t| t.id.clone())
            .collect();

        if chosen.is_empty() || enabled.iter().any(|e| !chosen.contains(e)) {
            return Err(AppError::invalid("Choose what to share."));
        }

        let records = self
            .put_source(account, tool, &snapshot, &chosen, true)
            .await?;
        let now = self.now();

        {
            let mut db = self.db();
            let tx = db.transaction()?;
            tx.execute(
                "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2",
                params![account, tool],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO consent
                   (account, tool_id, status, snapshot, enabled, consented_at, web_records)
                 VALUES (?1, ?2, 'on', ?3, ?4, ?5, ?6)",
                params![
                    account,
                    tool,
                    serde_json::to_string(&snapshot)?,
                    serde_json::to_string(&chosen)?,
                    now,
                    records
                ],
            )?;
            tx.commit()?;
        }

        // The member just spoke to the server; the next cycle may send at once.
        let mut timers = self.timers();
        timers.reconciled = Some(now);
        timers.sync_blocked_until = 0;
        timers.heartbeats.remove(tool);
        drop(timers);
        self.emit(Event::Data);

        Ok(())
    }

    /// Stop here at once, whatever the server can be told right now.
    fn stop_locally(&self, account: &str, tool: &str, data_type: Option<&str>) -> AppResult<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let Some(consent) = consent_of(&tx, account, tool)? else {
            return Ok(());
        };
        let left: Vec<String> = match data_type {
            Some(gone) => consent.enabled.into_iter().filter(|e| e != gone).collect(),
            None => Vec::new(),
        };

        if left.is_empty() {
            tx.execute(
                "UPDATE consent SET status = 'off', enabled = '[]', reason = NULL,
                   pending_off = 1, failures = 0, not_before = 0
                 WHERE account = ?1 AND tool_id = ?2",
                params![account, tool],
            )?;
            tx.execute(
                "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2",
                params![account, tool],
            )?;
        } else {
            tx.execute(
                "UPDATE consent SET enabled = ?3, pending_off = 1
                 WHERE account = ?1 AND tool_id = ?2",
                params![account, tool, serde_json::to_string(&left)?],
            )?;
            tx.execute(
                "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2 AND data_type = ?3",
                params![account, tool, data_type],
            )?;
        }
        tx.commit()?;

        Ok(())
    }

    /// Tell the server about a reduction. It is sent only what both sides still
    /// have on, so this can never turn back on what the website turned off.
    async fn reduce(&self, account: &str, tool: &str, heartbeat: bool) -> AppResult<()> {
        let consent = consent_of(&self.db(), account, tool)?;
        let Some((consent, snapshot)) = consent.and_then(|c| c.snapshot.clone().map(|s| (c, s)))
        else {
            return Ok(());
        };
        let state = self.sources(account).await?.ok_or_else(unavailable)?;
        let Some(source) = state.sources.iter().find(|s| s.tool_id == tool) else {
            return Ok(());
        };

        let enabled: Vec<String> =
            if consent.on() && source.declaration_version == snapshot.declaration_version {
                consent
                    .enabled
                    .iter()
                    .filter(|e| source.enabled.contains(e))
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };

        // Already off there: nothing to say.
        if enabled.is_empty() && source.enabled.is_empty() && heartbeat {
            return Ok(());
        }

        self.put_source(account, tool, &snapshot, &enabled, heartbeat)
            .await
            .map(|_| ())
    }

    async fn push_reduction(&self, account: &str, tool: &str) -> AppResult<()> {
        let paused = consent_of(&self.db(), account, tool)?.is_some_and(|c| c.heartbeat_paused);
        self.reduce(account, tool, !paused).await?;
        self.db().execute(
            "UPDATE consent SET pending_off = 0 WHERE account = ?1 AND tool_id = ?2",
            params![account, tool],
        )?;

        Ok(())
    }

    /// Turn off a tool, or one of its data types. Stored web data is kept.
    pub async fn turn_off(&self, tool: &str, data_type: Option<&str>) -> AppResult<()> {
        let _net = self.net.lock().await;
        let account = self.account()?;

        self.stop_locally(&account, tool, data_type)?;
        self.emit(Event::Data);

        // Retried by `tick` if the server cannot be told now.
        if let Err(e) = self.push_reduction(&account, tool).await {
            tracing::warn!("could not tell TekWorks yet: {e}");
        }
        self.emit(Event::Data);

        Ok(())
    }

    /// Remove the tool's web copy from this device's account, and consent.
    pub async fn delete_web(&self, tool: &str) -> AppResult<()> {
        let _net = self.net.lock().await;
        let account = self.account()?;
        self.declaration(tool)?;

        self.stop_locally(&account, tool, None)?;
        self.emit(Event::Data);

        let query = [("deviceId", self.device_id())];
        match self
            .call(
                &account,
                Method::DELETE,
                &format!("/sync/{tool}"),
                &query,
                None,
            )
            .await?
        {
            Reply::Ok(_) => {
                self.db().execute(
                    "DELETE FROM consent WHERE account = ?1 AND tool_id = ?2",
                    params![account, tool],
                )?;
                self.emit(Event::Data);
                Ok(())
            }
            other => Err(failed(other)),
        }
    }

    /// Re-arm the "stopped reporting" alarm after a sign-out turned it off.
    pub async fn resume_heartbeat(&self, tool: &str) -> AppResult<()> {
        let _net = self.net.lock().await;
        let account = self.account()?;
        let on = consent_of(&self.db(), &account, tool)?.is_some_and(|c| c.on());

        if !on {
            return Err(AppError::invalid("Web sync is off for this tool."));
        }

        self.reduce(&account, tool, true).await?;
        self.db().execute(
            "UPDATE consent SET heartbeat_paused = 0 WHERE account = ?1 AND tool_id = ?2",
            params![account, tool],
        )?;
        self.timers().heartbeats.remove(tool);
        self.emit(Event::Data);

        Ok(())
    }

    /// Bring local consent in line with the server. Only ever takes away.
    async fn reconcile(&self, account: &str) -> AppResult<()> {
        let Some(state) = self.sources(account).await? else {
            return Ok(());
        };

        {
            let mut db = self.db();
            let tx = db.transaction()?;
            let tools: Vec<String> = tx
                .prepare("SELECT id FROM tools")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;

            for tool in tools {
                let source = state.sources.iter().find(|s| s.tool_id == tool);
                let count = source.map(|s| s.record_count);
                let Some(consent) = consent_of(&tx, account, &tool)? else {
                    // Left on the website from before: show it, as off.
                    if let Some(count) = count {
                        tx.execute(
                            "INSERT INTO consent (account, tool_id, status, web_records)
                             VALUES (?1, ?2, 'off', ?3)",
                            params![account, tool, count],
                        )?;
                    }
                    continue;
                };

                tx.execute(
                    "UPDATE consent SET web_records = ?3 WHERE account = ?1 AND tool_id = ?2",
                    params![account, tool, count],
                )?;

                if consent.status == "off" || consent.pending_off {
                    continue;
                }

                let stop = |status: &str, reason: &str| -> AppResult<()> {
                    tx.execute(
                        "UPDATE consent SET status = ?3, reason = ?4, enabled = '[]'
                         WHERE account = ?1 AND tool_id = ?2",
                        params![account, tool, status, reason],
                    )?;
                    tx.execute(
                        "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2",
                        params![account, tool],
                    )?;
                    Ok(())
                };

                let Some(source) = source.filter(|s| !s.enabled.is_empty()) else {
                    stop("off", "Turned off or deleted on the website.")?;
                    continue;
                };

                if !consent.on() {
                    continue;
                }

                if consent.snapshot.as_ref().map(|s| s.declaration_version)
                    != Some(source.declaration_version)
                {
                    stop(
                        "needs_consent",
                        "The website has a different version of this tool.",
                    )?;
                    continue;
                }

                let (kept, gone): (Vec<String>, Vec<String>) = consent
                    .enabled
                    .into_iter()
                    .partition(|e| source.enabled.contains(e));

                if kept.is_empty() {
                    stop("off", "Turned off on the website.")?;
                } else if !gone.is_empty() {
                    tx.execute(
                        "UPDATE consent SET enabled = ?3 WHERE account = ?1 AND tool_id = ?2",
                        params![account, tool, serde_json::to_string(&kept)?],
                    )?;
                    for data_type in gone {
                        tx.execute(
                            "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2 AND data_type = ?3",
                            params![account, tool, data_type],
                        )?;
                    }
                }
            }

            tx.commit()?;
        }

        let now = self.now();
        self.timers().reconciled = Some(now);
        self.emit(Event::Data);

        Ok(())
    }

    /// The member opened Data and sync: ask the server now.
    pub async fn refresh(&self) -> AppResult<()> {
        let _net = self.net.lock().await;
        let account = self.account()?;

        self.reconcile(&account).await
    }

    // ------------------------------------------------------------ The queue

    fn tools_where(&self, account: &str, condition: &str) -> AppResult<Vec<String>> {
        Ok(self
            .db()
            .prepare(&format!(
                "SELECT tool_id FROM consent WHERE account = ?1 AND {condition} ORDER BY tool_id"
            ))?
            .query_map([account], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The oldest run of one data type that is still allowed to be sent.
    fn next_batch(&self, account: &str, tool: &str) -> AppResult<Option<Batch>> {
        let db = self.db();
        let Some(consent) = consent_of(&db, account, tool)?.filter(Consent::on) else {
            return Ok(None);
        };
        let rows: Vec<(i64, String, u32, String)> = db
            .prepare(
                "SELECT seq, data_type, version, payload FROM queue
                 WHERE account = ?1 AND tool_id = ?2 ORDER BY seq LIMIT ?3",
            )?
            .query_map(params![account, tool, RECORD_BATCH as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_, _>>()?;

        let mut batch: Option<Batch> = None;
        let mut bytes = 0;

        for (seq, data_type, version, payload) in rows {
            let parsed = serde_json::from_str::<Value>(&payload).ok();
            let Some(parsed) = parsed.filter(|_| consent.allows(&data_type, version)) else {
                db.execute("DELETE FROM queue WHERE seq = ?1", [seq])?;
                continue;
            };
            let limit = if data_type == ALERTS {
                ALERT_BATCH
            } else {
                RECORD_BATCH
            };
            let batch = batch.get_or_insert_with(|| Batch {
                data_type: data_type.clone(),
                version,
                seqs: Vec::new(),
                payloads: Vec::new(),
            });

            if batch.data_type != data_type
                || batch.version != version
                || batch.seqs.len() >= limit
                || bytes + payload.len() > BATCH_BYTES
            {
                break;
            }

            bytes += payload.len() + 1;
            batch.seqs.push(seq);
            batch.payloads.push(parsed);
        }

        Ok(batch)
    }

    fn drop_rows(&self, seqs: &[i64]) -> AppResult<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        for seq in seqs {
            tx.execute("DELETE FROM queue WHERE seq = ?1", [seq])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn back_off(&self, account: &str, tool: &str) -> AppResult<()> {
        let db = self.db();
        let failures: u32 = db.query_row(
            "SELECT failures FROM consent WHERE account = ?1 AND tool_id = ?2",
            params![account, tool],
            |r| r.get(0),
        )?;
        let wait = (BACKOFF_MS << failures.min(10)).min(BACKOFF_MAX_MS);
        db.execute(
            "UPDATE consent SET failures = ?3, not_before = ?4 WHERE account = ?1 AND tool_id = ?2",
            params![account, tool, failures.saturating_add(1), self.now() + wait],
        )?;
        Ok(())
    }

    /// The server says it has no consent for this: stop the tool and ask.
    fn consent_lost(&self, account: &str, tool: &str) -> AppResult<()> {
        {
            let db = self.db();
            db.execute(
                "UPDATE consent SET status = 'needs_consent', enabled = '[]',
                   reason = 'TekWorks asked for consent again.'
                 WHERE account = ?1 AND tool_id = ?2",
                params![account, tool],
            )?;
            db.execute(
                "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2",
                params![account, tool],
            )?;
        }
        let name = self
            .declaration(tool)
            .map(|d| d.name)
            .unwrap_or_else(|_| tool.to_string());
        self.app_notice(
            tool,
            &format!("{name} stopped syncing"),
            "Nothing more is sent until you review it in Settings, Data and sync.",
        )?;
        self.emit(Event::Data);

        Ok(())
    }

    async fn flush(&self, account: &str) -> AppResult<()> {
        let due = format!("status = 'on' AND not_before <= {}", self.now());

        for tool in self.tools_where(account, &due)? {
            for _ in 0..BATCHES_PER_FLUSH {
                let Some(batch) = self.next_batch(account, &tool)? else {
                    break;
                };
                let (route, field) = if batch.data_type == ALERTS {
                    ("alerts", "alerts")
                } else {
                    ("records", "records")
                };
                let mut body = json!({
                    "deviceId": self.device_id,
                    "declarationVersion": batch.version,
                });
                if batch.data_type != ALERTS {
                    body["dataType"] = json!(batch.data_type);
                }
                body[field] = Value::Array(batch.payloads);

                let path = format!("/sync/{tool}/{route}");
                let reply = match self
                    .call(account, Method::POST, &path, &[], Some(&body))
                    .await
                {
                    Ok(reply) => reply,
                    Err(e) if e.code == "network" => Reply::Later(e),
                    Err(e) => return Err(e),
                };

                match reply {
                    Reply::Ok(_) => {
                        self.drop_rows(&batch.seqs)?;
                        self.db().execute(
                            "UPDATE consent SET failures = 0, not_before = 0
                             WHERE account = ?1 AND tool_id = ?2",
                            params![account, tool],
                        )?;
                    }
                    Reply::ConsentRequired => {
                        self.consent_lost(account, &tool)?;
                        break;
                    }
                    Reply::Invalid => {
                        tracing::error!("TekWorks refused a batch from {tool}; dropped it");
                        self.drop_rows(&batch.seqs)?;
                    }
                    Reply::Missing => {
                        let until = self.now() + UNAVAILABLE_MS;
                        let mut timers = self.timers();
                        timers.web = WebState::Unavailable;
                        timers.sync_blocked_until = until;
                        return Ok(());
                    }
                    Reply::Later(e) => {
                        tracing::warn!("sync of {tool} will retry: {e}");
                        self.back_off(account, &tool)?;
                        break;
                    }
                }
            }
        }

        Ok(())
    }

    async fn heartbeat(&self, account: &str) -> AppResult<()> {
        let now = self.now();
        let mut due = Vec::new();

        for tool in self.tools_where(
            account,
            "status = 'on' AND heartbeat_paused = 0 AND pending_off = 0",
        )? {
            let every = consent_of(&self.db(), account, &tool)?
                .and_then(|c| c.snapshot)
                .and_then(|s| s.heartbeat_sec);
            let Some(every) = every else { continue };
            // A tool that is not here is not reporting.
            if !self.installed().contains_key(&tool) {
                continue;
            }
            let last = self.timers().heartbeats.get(&tool).copied();
            if last.is_none_or(|at| now - at >= i64::from(every) * 1000) {
                due.push(tool);
            }
        }

        for chunk in due.chunks(50) {
            let body = json!({ "deviceId": self.device_id, "toolIds": chunk });
            match self
                .call(account, Method::POST, "/sync/heartbeat", &[], Some(&body))
                .await?
            {
                Reply::Ok(_) => {
                    let mut timers = self.timers();
                    for tool in chunk {
                        timers.heartbeats.insert(tool.clone(), now);
                    }
                }
                Reply::Missing => break,
                other => return Err(failed(other)),
            }
        }

        Ok(())
    }

    // ------------------------------------------------------------ Notifications

    /// Send read marks the server has not had yet. `all` marks everything.
    async fn push_read(&self, account: &str, all: bool) -> AppResult<()> {
        let pending: Vec<String> = self
            .db()
            .prepare(
                "SELECT id FROM notifications
                 WHERE source = 'web' AND account = ?1 AND read_pending = 1 LIMIT 100",
            )?
            .query_map([account], |r| r.get(0))?
            .collect::<Result<_, _>>()?;

        if pending.is_empty() && !all {
            return Ok(());
        }

        let body = if all {
            json!({ "all": true })
        } else {
            json!({ "ids": pending })
        };

        match self
            .call(
                account,
                Method::POST,
                "/notifications/read",
                &[],
                Some(&body),
            )
            .await?
        {
            // A refused id (deleted there) is not worth retrying either.
            Reply::Ok(_) | Reply::Invalid => {
                let db = self.db();
                if all {
                    db.execute(
                        "UPDATE notifications SET read_pending = 0 WHERE account = ?1",
                        [account],
                    )?;
                } else {
                    for id in pending {
                        db.execute(
                            "UPDATE notifications SET read_pending = 0
                             WHERE source = 'web' AND account = ?1 AND id = ?2",
                            params![account, id],
                        )?;
                    }
                }
                Ok(())
            }
            Reply::Missing => Ok(()),
            other => Err(failed(other)),
        }
    }

    async fn fetch_web(&self, account: &str) -> AppResult<()> {
        let now = self.now();
        self.timers().notified = Some(now);

        if let Err(e) = self.push_read(account, false).await {
            tracing::warn!("could not mark notifications read: {e}");
        }

        let page: WebPage = match self
            .call(account, Method::GET, "/notifications", &[], None)
            .await?
        {
            Reply::Ok(text) => serde_json::from_str(&text)
                .map_err(|_| AppError::new("server_error", "Unexpected response."))?,
            Reply::Missing => {
                self.timers().notify_blocked_until = now + UNAVAILABLE_MS;
                return Ok(());
            }
            other => return Err(failed(other)),
        };

        // Signed out while the request was in flight.
        if self.api.account_id().as_deref() != Some(account) {
            return Ok(());
        }

        let mut fresh = Vec::new();
        let mut changed = false;
        {
            let mut db = self.db();
            let tx = db.transaction()?;
            // The first fetch after signing in is a backlog, not news.
            let seen_key = format!("web_seen:{account}");
            let first = db::meta_get(&tx, &seen_key)?.is_none();
            let muted = Hub::web_muted(&tx)?;

            for item in page.items.into_iter().take(100) {
                if item.id.is_empty() || item.id.len() > 200 {
                    continue;
                }
                let read = item.read_at.is_some();
                let existing: Option<bool> = tx
                    .query_row(
                        "SELECT read FROM notifications
                         WHERE source = 'web' AND account = ?1 AND id = ?2",
                        params![account, item.id],
                        |r| r.get(0),
                    )
                    .optional()?;

                if let Some(was_read) = existing {
                    if read && !was_read {
                        tx.execute(
                            "UPDATE notifications SET read = 1
                             WHERE source = 'web' AND account = ?1 AND id = ?2",
                            params![account, item.id],
                        )?;
                        changed = true;
                    }
                    continue;
                }

                let title = cut(&item.title, 200);
                let body = cut(&item.body, 1000);
                tx.execute(
                    "INSERT INTO notifications
                       (source, account, id, created, category, severity, title, body, path, read)
                     VALUES ('web', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        account,
                        item.id,
                        parse_iso(&item.created_at).unwrap_or(now),
                        cut(&item.category, 20),
                        Severity::parse(&item.severity).as_str(),
                        title,
                        body,
                        item.path.filter(|p| p.len() <= 512),
                        read
                    ],
                )?;
                changed = true;

                // The website's copy of an alert this machine already showed.
                let echo = item.category == "tool"
                    && tx.query_row(
                        "SELECT COUNT(*) FROM notifications
                         WHERE source = 'local' AND title = ?1 AND body = ?2 AND created > ?3",
                        params![title, body, now - 60 * 60_000],
                        |r| r.get::<_, i64>(0),
                    )? > 0;

                if !read && !first && !muted && !echo {
                    fresh.push((title, body));
                }
            }

            db::meta_set(&tx, &seen_key, "1")?;
            tx.commit()?;
        }

        if fresh.len() > 3 {
            self.emit(Event::Popup {
                title: "TekWorks".to_string(),
                body: format!("{} new notifications", fresh.len()),
            });
        } else {
            for (title, body) in fresh {
                self.emit(Event::Popup { title, body });
            }
        }

        if changed {
            self.emit(Event::Notifications);
        }

        Ok(())
    }

    /// Ask the website now. Quiet when signed out or unsupported.
    pub async fn refresh_notifications(&self) -> AppResult<()> {
        let _net = self.net.lock().await;

        match self.api.account_id() {
            Some(account) => self.fetch_web(&account).await,
            None => Ok(()),
        }
    }

    /// `None` marks everything. Applied here at once; the website is told now
    /// or on a later cycle.
    pub async fn mark_read(&self, ids: Option<&[String]>) -> AppResult<()> {
        let account = self.api.account_id();
        {
            let mut db = self.db();
            let tx = db.transaction()?;
            let account = account.clone().unwrap_or_default();
            const SET: &str = "UPDATE notifications SET read = 1, read_pending = (source = 'web')
                 WHERE read = 0 AND (account = '' OR account = ?1)";

            match ids {
                None => {
                    tx.execute(SET, [&account])?;
                }
                Some(ids) => {
                    for id in ids.iter().take(500) {
                        if let Some((source, id)) = id.split_once(':') {
                            tx.execute(
                                &format!("{SET} AND source = ?2 AND id = ?3"),
                                params![account, source, id],
                            )?;
                        }
                    }
                }
            }
            tx.commit()?;
        }
        self.emit(Event::Notifications);

        if let Some(account) = account {
            let _net = self.net.lock().await;
            if let Err(e) = self.push_read(&account, ids.is_none()).await {
                tracing::warn!("could not mark notifications read: {e}");
            }
        }

        Ok(())
    }

    // ------------------------------------------------------------ Sign-out

    /// While the session still works: turn the silence alarms off, so a
    /// sign-out on purpose does not raise one. Never a `PUT`: that records
    /// consent, and signing out is not a consent action.
    pub async fn before_sign_out(&self) -> AppResult<()> {
        let _net = self.net.lock().await;
        let Some(account) = self.api.account_id() else {
            return Ok(());
        };
        let mut armed = Vec::new();

        for tool in self.tools_where(
            &account,
            "heartbeat_paused = 0 AND (status != 'off' OR pending_off = 1)",
        )? {
            let monitored = consent_of(&self.db(), &account, &tool)?
                .and_then(|c| c.snapshot)
                .is_some_and(|s| s.heartbeat_sec.is_some());
            if monitored {
                armed.push(tool);
            }
        }

        for chunk in armed.chunks(50) {
            let body = json!({ "deviceId": self.device_id, "toolIds": chunk });
            match self
                .call(
                    &account,
                    Method::POST,
                    "/sync/heartbeat/stop",
                    &[],
                    Some(&body),
                )
                .await?
            {
                Reply::Ok(_) => {
                    let db = self.db();
                    for tool in chunk {
                        db.execute(
                            "UPDATE consent SET heartbeat_paused = 1
                             WHERE account = ?1 AND tool_id = ?2",
                            params![account, tool],
                        )?;
                    }
                }
                // No such route, so no monitoring to turn off either.
                Reply::Missing => return Ok(()),
                other => return Err(failed(other)),
            }
        }

        Ok(())
    }

    /// The member stopped a monitored tool on purpose: turn its silence alarm
    /// off, as signing out does. Best effort and never a `PUT`.
    pub async fn pause_heartbeat(&self, tool: &str) -> AppResult<()> {
        let _net = self.net.lock().await;
        let Some(account) = self.api.account_id() else {
            return Ok(());
        };
        let armed = consent_of(&self.db(), &account, tool)?.is_some_and(|c| {
            c.on() && !c.heartbeat_paused && c.snapshot.is_some_and(|s| s.heartbeat_sec.is_some())
        });
        if !armed {
            return Ok(());
        }

        let body = json!({ "deviceId": self.device_id, "toolIds": [tool] });
        let path = "/sync/heartbeat/stop";
        if let Reply::Ok(_) = self
            .call(&account, Method::POST, path, &[], Some(&body))
            .await?
        {
            self.db().execute(
                "UPDATE consent SET heartbeat_paused = 1 WHERE account = ?1 AND tool_id = ?2",
                params![account, tool],
            )?;
            self.emit(Event::Data);
        }

        Ok(())
    }

    /// The member signed out on purpose: drop what was waiting to be sent and
    /// their website notifications. Consent itself is theirs and remains.
    pub fn after_sign_out(&self, account: &str) -> AppResult<()> {
        {
            let db = self.db();
            db.execute("DELETE FROM queue WHERE account = ?1", [account])?;
            db.execute("DELETE FROM notifications WHERE account = ?1", [account])?;
            db::meta_delete(&db, &format!("web_seen:{account}"))?;
        }
        self.emit(Event::Notifications);
        self.emit(Event::Data);

        Ok(())
    }

    // ------------------------------------------------------------ Shutting down

    /// Wait out anything being sent and fold the write-ahead log into the
    /// database. Nothing else is sent until the returned value is dropped.
    pub async fn quiesce(&self) -> tokio::sync::MutexGuard<'_, ()> {
        let net = self.net.lock().await;

        if let Err(e) = self.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)") {
            tracing::warn!("could not flush the database: {e}");
        }

        net
    }

    // ------------------------------------------------------------ The cycle

    /// One round of background work; call every few seconds. Signed out, only
    /// local upkeep happens.
    pub async fn tick(&self) -> AppResult<()> {
        let now = self.now();
        let prune = {
            let mut timers = self.timers();
            let due = timers.pruned.is_none_or(|at| now - at >= PRUNE_MS);
            if due {
                timers.pruned = Some(now);
            }
            due
        };
        if prune {
            self.prune()?;
        }

        let _net = self.net.lock().await;
        let Some(account) = self.api.account_id() else {
            return Ok(());
        };

        if let Err(e) = self.sync_cycle(&account).await {
            tracing::warn!("sync: {e}");
            self.timers().sync_blocked_until = self.now() + OFFLINE_MS;
        }

        let fetch = {
            let timers = self.timers();
            now >= timers.notify_blocked_until
                && timers.notified.is_none_or(|at| now - at >= NOTIFY_MS)
        };
        if fetch && let Err(e) = self.fetch_web(&account).await {
            tracing::warn!("notifications: {e}");
        }

        Ok(())
    }

    async fn sync_cycle(&self, account: &str) -> AppResult<()> {
        let now = self.now();
        if now < self.timers().sync_blocked_until {
            return Ok(());
        }

        // With nothing turned on, the sync routes are never called.
        if self
            .tools_where(account, "(status = 'on' OR pending_off = 1)")?
            .is_empty()
        {
            return Ok(());
        }

        for tool in self.tools_where(account, "pending_off = 1")? {
            self.push_reduction(account, &tool).await?;
        }

        let last = self.timers().reconciled;
        if last.is_none_or(|at| now - at >= RECONCILE_MS) {
            self.reconcile(account).await?;
        }
        // Never send before hearing what the website turned off meanwhile.
        if self.timers().reconciled.is_none() {
            return Ok(());
        }

        self.flush(account).await?;
        self.heartbeat(account).await
    }
}
