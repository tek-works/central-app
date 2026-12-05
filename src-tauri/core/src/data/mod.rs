//! Local storage, web-sync consent, the outgoing queue and notifications.
//!
//! Everything is local by default. The rules that keep it so:
//! - A record or alert is queued only inside the transaction that finds consent
//!   on, for that data type, for the member signed in at that moment. Nothing
//!   written before consent, or signed out, is ever sent.
//! - Queue rows carry the account, and a request is only made with a token the
//!   server issued to that account.
//! - Only an explicit member action turns anything on. What the server says is
//!   used to turn things off, never on.
//!
//! This module is the local half; [`sync`] is the network half.

mod db;
mod local;
mod sync;
mod types;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::api::ApiClient;
use crate::error::{AppError, AppResult};

pub use local::{MonitorRow, Page, Query};
pub use types::*;

/// Oldest entries are dropped past this, per account and tool. A server limit
/// never drops anything by itself.
const QUEUE_CAP: i64 = 20_000;
const NOTIFICATION_CAP: i64 = 500;
const NOTIFICATION_DAYS: i64 = 90;
/// Pop-ups per tool per minute; the rest only appear in the list.
const POPUPS_PER_MINUTE: usize = 5;
const DAY_MS: i64 = 86_400_000;
/// A record may be stamped this long before consent and still count as new.
const CONSENT_SLACK_MS: i64 = 60_000;
const WEB_MUTED: &str = "web_muted";

/// What the shell is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Show an OS notification.
    Popup { title: String, body: String },
    /// The notification list changed.
    Notifications,
    /// Tool data or sync state changed.
    Data,
}

type Events = Box<dyn Fn(Event) + Send + Sync>;
type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

fn system_clock() -> Clock {
    Box::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0)
    })
}

pub struct Hub {
    db: Mutex<Connection>,
    api: Arc<ApiClient>,
    installed: Mutex<BTreeMap<String, Declaration>>,
    device_id: String,
    /// Serialises everything that talks to the sync routes, so turning a type
    /// off cannot interleave with a batch of it being sent.
    net: tokio::sync::Mutex<()>,
    timers: Mutex<sync::Timers>,
    popups: Mutex<HashMap<String, VecDeque<i64>>>,
    events: Events,
    clock: Clock,
}

/// Where the database lives; other API bases get their own.
pub fn database_path(data_dir: &Path, base: &str) -> PathBuf {
    data_dir.join(match crate::base::scope(base) {
        Some(scope) => format!("data-{scope}.db"),
        None => "data.db".to_string(),
    })
}

/// An alert to list.
pub struct Alert<'a> {
    pub id: &'a str,
    /// Unix milliseconds.
    pub time: i64,
    pub severity: Severity,
    pub title: &'a str,
    pub message: &'a str,
    /// Also an OS notification, unless the tool is muted.
    pub desktop: bool,
}

/// A tool's own namespace. Every statement is bound to its id.
pub struct ToolStore<'a> {
    hub: &'a Hub,
    declaration: Declaration,
}

#[derive(Debug, Clone)]
pub(crate) struct Consent {
    pub status: String,
    pub snapshot: Option<Snapshot>,
    pub enabled: Vec<String>,
    pub consented_at: Option<i64>,
    pub reason: Option<String>,
    pub pending_off: bool,
    pub heartbeat_paused: bool,
    pub web_records: Option<i64>,
}

impl Consent {
    pub fn on(&self) -> bool {
        self.status == "on"
    }

    /// Whether `data_type`, as declared at `version`, may be sent.
    fn allows(&self, data_type: &str, version: u32) -> bool {
        self.on()
            && self.enabled.iter().any(|e| e == data_type)
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.declaration_version == version)
    }
}

pub(crate) fn consent_of(db: &Connection, account: &str, tool: &str) -> AppResult<Option<Consent>> {
    Ok(db
        .query_row(
            "SELECT status, snapshot, enabled, consented_at, reason, pending_off,
                    heartbeat_paused, web_records
             FROM consent WHERE account = ?1 AND tool_id = ?2",
            params![account, tool],
            |r| {
                let snapshot: Option<String> = r.get(1)?;
                let enabled: String = r.get(2)?;
                Ok(Consent {
                    status: r.get(0)?,
                    snapshot: snapshot.and_then(|s| serde_json::from_str(&s).ok()),
                    enabled: serde_json::from_str(&enabled).unwrap_or_default(),
                    consented_at: r.get(3)?,
                    reason: r.get(4)?,
                    pending_off: r.get(5)?,
                    heartbeat_paused: r.get(6)?,
                    web_records: r.get(7)?,
                })
            },
        )
        .optional()?)
}

fn enqueue(
    db: &Connection,
    account: &str,
    tool: &str,
    data_type: &str,
    version: u32,
    time: i64,
    payload: &Value,
) -> AppResult<()> {
    db.execute(
        "INSERT INTO queue (account, tool_id, data_type, version, time, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![account, tool, data_type, version, time, payload.to_string()],
    )?;
    db.execute(
        "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2 AND seq <= (
           SELECT seq FROM queue WHERE account = ?1 AND tool_id = ?2
           ORDER BY seq DESC LIMIT 1 OFFSET ?3)",
        params![account, tool, QUEUE_CAP],
    )?;
    Ok(())
}

impl Hub {
    pub fn open(
        path: &Path,
        api: Arc<ApiClient>,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> AppResult<Self> {
        Self::open_with(path, api, Box::new(events), system_clock())
    }

    fn open_with(
        path: &Path,
        api: Arc<ApiClient>,
        events: Events,
        clock: Clock,
    ) -> AppResult<Self> {
        let db = db::open(path)?;
        let device_id = match db::meta_get(&db, "device_id")? {
            Some(id) => id,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                db::meta_set(&db, "device_id", &id)?;
                id
            }
        };

        Ok(Self {
            db: Mutex::new(db),
            api,
            installed: Default::default(),
            device_id,
            net: Default::default(),
            timers: Default::default(),
            popups: Default::default(),
            events,
            clock,
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn installed(&self) -> MutexGuard<'_, BTreeMap<String, Declaration>> {
        self.installed.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn now(&self) -> i64 {
        (self.clock)()
    }

    fn emit(&self, event: Event) {
        (self.events)(event);
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn device_name(&self) -> String {
        crate::auth::client_info("0", None).name
    }

    // ------------------------------------------------------------ The registry

    /// A tool is present. If what it would send differs from what was consented
    /// to, its sync stops until the member is asked again.
    pub fn register(&self, declaration: Declaration) -> AppResult<()> {
        declaration.validate()?;
        let snapshot = declaration.snapshot();

        {
            let mut db = self.db();
            let tx = db.transaction()?;

            tx.execute(
                "INSERT INTO tools (id, declaration, retention_days) VALUES (?1, ?2, ?3)
                 ON CONFLICT (id) DO UPDATE SET declaration = excluded.declaration",
                params![
                    declaration.id,
                    serde_json::to_string(&declaration)?,
                    DEFAULT_RETENTION_DAYS
                ],
            )?;

            let stale: Vec<String> = {
                let mut statement = tx.prepare(
                    "SELECT account, snapshot FROM consent WHERE tool_id = ?1 AND status = 'on'",
                )?;
                let rows = statement.query_map([&declaration.id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .filter(|(_, stored)| {
                        stored
                            .as_deref()
                            .and_then(|s| serde_json::from_str::<Snapshot>(s).ok())
                            .as_ref()
                            != Some(&snapshot)
                    })
                    .map(|(account, _)| account)
                    .collect()
            };

            for account in stale {
                tx.execute(
                    "UPDATE consent SET status = 'needs_consent', reason = ?3
                     WHERE account = ?1 AND tool_id = ?2",
                    params![account, declaration.id, "What this tool sends has changed."],
                )?;
                tx.execute(
                    "DELETE FROM queue WHERE account = ?1 AND tool_id = ?2",
                    params![account, declaration.id],
                )?;
            }

            tx.commit()?;
        }

        self.installed().insert(declaration.id.clone(), declaration);
        self.emit(Event::Data);

        Ok(())
    }

    /// The tool is gone. Its stored data stays until deleted.
    pub fn unregister(&self, id: &str) {
        self.installed().remove(id);
        self.emit(Event::Data);
    }

    /// Remove every local trace of a tool, consent included.
    pub fn forget(&self, id: &str) -> AppResult<()> {
        self.installed().remove(id);
        let mut db = self.db();
        let tx = db.transaction()?;

        for table in [
            "records",
            "coverage",
            "queue",
            "consent",
            "notifications",
            "kv",
            "monitors",
        ] {
            tx.execute(&format!("DELETE FROM {table} WHERE tool_id = ?1"), [id])?;
        }
        tx.execute("DELETE FROM tools WHERE id = ?1", [id])?;
        tx.commit()?;

        Ok(())
    }

    /// Whether anything was ever consented to for a tool, by anyone here.
    pub fn has_consent(&self, id: &str) -> AppResult<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM consent WHERE tool_id = ?1)",
            [id],
            |r| r.get(0),
        )?)
    }

    /// Drop the development stand-ins a debug build may have left behind.
    pub fn forget_samples(&self) -> AppResult<()> {
        let stored: Vec<String> = self
            .db()
            .prepare("SELECT declaration FROM tools")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;

        for declaration in stored
            .iter()
            .filter_map(|d| serde_json::from_str::<Declaration>(d).ok())
        {
            if declaration.sample {
                self.forget(&declaration.id)?;
            }
        }

        Ok(())
    }

    /// The only way a tool reads or writes.
    pub fn tool(&self, id: &str) -> AppResult<ToolStore<'_>> {
        let declaration = self
            .installed()
            .get(id)
            .cloned()
            .ok_or_else(|| AppError::new("not_found", "No such tool."))?;

        Ok(ToolStore {
            hub: self,
            declaration,
        })
    }

    /// The stored declaration, installed or not.
    fn declaration(&self, id: &str) -> AppResult<Declaration> {
        let text: Option<String> = self
            .db()
            .query_row("SELECT declaration FROM tools WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;

        text.and_then(|t| serde_json::from_str(&t).ok())
            .ok_or_else(|| AppError::new("not_found", "No such tool."))
    }

    // ------------------------------------------------------------ Local controls

    pub fn set_retention(&self, tool: &str, days: u32) -> AppResult<()> {
        if !(1..=MAX_RETENTION_DAYS).contains(&days) {
            return Err(AppError::invalid("Keep history for 1 to 3650 days."));
        }
        self.declaration(tool)?;
        self.db().execute(
            "UPDATE tools SET retention_days = ?2 WHERE id = ?1",
            params![tool, days],
        )?;
        self.prune()?;
        self.emit(Event::Data);

        Ok(())
    }

    /// Delete a tool's data on this device. The web copy and consent stay.
    pub fn delete_local(&self, tool: &str) -> AppResult<()> {
        self.declaration(tool)?;
        {
            let mut db = self.db();
            let tx = db.transaction()?;
            for table in ["records", "coverage", "queue", "notifications", "kv"] {
                tx.execute(&format!("DELETE FROM {table} WHERE tool_id = ?1"), [tool])?;
            }
            tx.commit()?;
        }
        self.emit(Event::Data);
        self.emit(Event::Notifications);

        Ok(())
    }

    /// `None` is the website's own notifications.
    pub fn set_muted(&self, tool: Option<&str>, muted: bool) -> AppResult<()> {
        match tool {
            Some(tool) => {
                self.declaration(tool)?;
                self.db().execute(
                    "UPDATE tools SET muted = ?2 WHERE id = ?1",
                    params![tool, muted],
                )?;
            }
            None => db::meta_set(&self.db(), WEB_MUTED, if muted { "1" } else { "0" })?,
        }
        self.emit(Event::Data);
        self.emit(Event::Notifications);

        Ok(())
    }

    /// Whether the member turned a tool's notifications off.
    pub fn muted(&self, tool: &str) -> bool {
        self.db()
            .query_row("SELECT muted FROM tools WHERE id = ?1", [tool], |r| {
                r.get(0)
            })
            .unwrap_or(false)
    }

    fn web_muted(db: &Connection) -> AppResult<bool> {
        Ok(db::meta_get(db, WEB_MUTED)?.as_deref() == Some("1"))
    }

    /// Apply retention.
    pub fn prune(&self) -> AppResult<()> {
        let now = self.now();
        let db = self.db();
        let tools: Vec<(String, i64)> = db
            .prepare("SELECT id, retention_days FROM tools")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;

        for (tool, days) in tools {
            let cutoff = now - days * DAY_MS;
            db.execute(
                "DELETE FROM records WHERE tool_id = ?1 AND time < ?2",
                params![tool, cutoff],
            )?;
            db.execute(
                "DELETE FROM queue WHERE tool_id = ?1 AND time < ?2",
                params![tool, cutoff],
            )?;
            db.execute(
                "DELETE FROM coverage WHERE tool_id = ?1 AND end < ?2",
                params![tool, cutoff],
            )?;
        }

        db.execute(
            "DELETE FROM notifications WHERE created < ?1",
            [now - NOTIFICATION_DAYS * DAY_MS],
        )?;
        db.execute(
            "DELETE FROM notifications WHERE rowid IN (
               SELECT rowid FROM notifications ORDER BY created DESC LIMIT -1 OFFSET ?1)",
            [NOTIFICATION_CAP],
        )?;

        Ok(())
    }

    // ------------------------------------------------------------ Notifications

    /// Local alerts and, for the signed-in member only, website notifications.
    pub fn notifications(&self) -> AppResult<NotificationList> {
        let account = self.api.account_id().unwrap_or_default();
        let db = self.db();
        let web_muted = Self::web_muted(&db)?;

        let mut statement = db.prepare(
            "SELECT n.source, n.id, n.created, n.category, n.severity, n.title, n.body,
                    n.tool_id, n.path, n.read, t.muted, t.declaration
             FROM notifications n LEFT JOIN tools t ON t.id = n.tool_id
             WHERE n.account = '' OR n.account = ?1
             ORDER BY n.created DESC, n.rowid DESC LIMIT 200",
        )?;
        let items = statement
            .query_map([&account], |r| {
                let source: String = r.get(0)?;
                let web = source == "web";
                let id: String = r.get(1)?;
                let severity: String = r.get(4)?;
                let path: Option<String> = r.get(8)?;
                let muted: Option<bool> = r.get(10)?;
                let declaration: Option<String> = r.get(11)?;

                Ok(Notification {
                    id: format!("{source}:{id}"),
                    source: if web { "web" } else { "local" },
                    created_at: iso(r.get(2)?),
                    category: r.get(3)?,
                    severity: Severity::parse(&severity),
                    title: r.get(5)?,
                    body: r.get(6)?,
                    tool_id: r.get(7)?,
                    tool_name: declaration
                        .and_then(|d| serde_json::from_str::<Declaration>(&d).ok())
                        .map(|d| d.name),
                    can_open: path
                        .is_some_and(|p| crate::site::site_path_url(self.api.base(), &p).is_some()),
                    read: r.get(9)?,
                    muted: if web {
                        web_muted
                    } else {
                        muted.unwrap_or(false)
                    },
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let unread = items.iter().filter(|n| !n.read && !n.muted).count() as u64;

        Ok(NotificationList { items, unread })
    }

    /// The website page of a notification, checked again at the moment of use.
    pub fn notification_url(&self, id: &str) -> AppResult<String> {
        let none = || AppError::new("not_found", "That notification has no page.");
        let (source, id) = id.split_once(':').ok_or_else(none)?;
        let account = self.api.account_id().unwrap_or_default();
        let path: Option<Option<String>> = self
            .db()
            .query_row(
                "SELECT path FROM notifications
                 WHERE source = ?1 AND id = ?2 AND (account = '' OR account = ?3)",
                params![source, id, account],
                |r| r.get(0),
            )
            .optional()?;

        path.flatten()
            .and_then(|p| crate::site::site_path_url(self.api.base(), &p))
            .ok_or_else(none)
    }

    fn popup_allowed(&self, key: &str) -> bool {
        let now = self.now();
        let mut popups = self.popups.lock().unwrap_or_else(|e| e.into_inner());
        let recent = popups.entry(key.to_string()).or_default();
        recent.retain(|at| now - at < 60_000);

        if recent.len() >= POPUPS_PER_MINUTE {
            return false;
        }
        recent.push_back(now);
        true
    }

    /// A notification from the app itself about a tool. Local only.
    fn app_notice(&self, tool: &str, title: &str, body: &str) -> AppResult<()> {
        self.db().execute(
            "INSERT INTO notifications
               (source, account, id, created, category, severity, title, body, tool_id)
             VALUES ('local', '', ?1, ?2, 'account', 'warning', ?3, ?4, ?5)",
            params![
                uuid::Uuid::new_v4().to_string(),
                self.now(),
                title,
                body,
                tool
            ],
        )?;
        self.emit(Event::Popup {
            title: title.to_string(),
            body: body.to_string(),
        });
        self.emit(Event::Notifications);

        Ok(())
    }

    /// A quiet entry from the app itself: listed, never popped up.
    pub fn record_note(&self, title: &str, body: &str) -> AppResult<()> {
        self.db().execute(
            "INSERT INTO notifications
               (source, account, id, created, category, severity, title, body)
             VALUES ('local', '', ?1, ?2, 'account', 'info', ?3, ?4)",
            params![uuid::Uuid::new_v4().to_string(), self.now(), title, body],
        )?;
        self.emit(Event::Notifications);

        Ok(())
    }

    // ------------------------------------------------------------ Overview

    pub fn overview(&self) -> AppResult<Overview> {
        let account = self.api.account_id();
        let (web, server_retention_days) = self.web_state();
        let installed: Vec<String> = self.installed().keys().cloned().collect();
        let now = self.now();
        let db = self.db();

        let rows: Vec<(String, bool, u32)> = db
            .prepare("SELECT declaration, muted, retention_days FROM tools ORDER BY id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;

        let mut tools = Vec::new();

        for (text, muted, retention_days) in rows {
            let Ok(d) = serde_json::from_str::<Declaration>(&text) else {
                continue;
            };
            let counts: HashMap<String, u64> = db
                .prepare(
                    "SELECT data_type, COUNT(*) FROM records WHERE tool_id = ?1 GROUP BY data_type",
                )?
                .query_map([&d.id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?
                .collect::<Result<_, _>>()?;
            let oldest: Option<i64> = db.query_row(
                "SELECT MIN(time) FROM records WHERE tool_id = ?1",
                [&d.id],
                |r| r.get(0),
            )?;

            let mut data_types: Vec<TypeInfo> = d
                .data_types
                .iter()
                .map(|t| TypeInfo {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    description: t.description.clone(),
                    syncable: t.syncable,
                    local_count: Some(counts.get(&t.id).copied().unwrap_or(0)),
                })
                .collect();
            if let Some(alerts) = d.web_types().into_iter().find(|t| t.id == ALERTS) {
                data_types.push(TypeInfo {
                    id: alerts.id,
                    name: alerts.name,
                    description: alerts.description,
                    syncable: true,
                    local_count: None,
                });
            }

            let web_support = !d.web_types().is_empty();
            let consent = match &account {
                Some(account) => consent_of(&db, account, &d.id)?,
                None => None,
            };
            let queued = db.query_row(
                "SELECT COUNT(*) FROM queue WHERE account = ?1 AND tool_id = ?2",
                params![account, d.id],
                |r| r.get::<_, i64>(0),
            )? as u64;

            tools.push(ToolData {
                installed: installed.contains(&d.id),
                sample: d.sample,
                muted,
                record_count: counts.values().sum(),
                oldest_at: oldest.map(iso),
                retention_days,
                web_support,
                sync: sync_info(consent, web_support, queued),
                coverage: coverage(&db, &d.id, now - DAY_MS, now)?,
                data_types,
                id: d.id,
                name: d.name,
                description: d.description,
            });
        }

        Ok(Overview {
            device_id: self.device_id.clone(),
            device_name: self.device_name(),
            account_id: account,
            web,
            server_retention_days,
            web_muted: Self::web_muted(&db)?,
            tools,
        })
    }
}

fn sync_info(consent: Option<Consent>, web_support: bool, queued: u64) -> SyncInfo {
    let status = match consent.as_ref().map(|c| c.status.as_str()) {
        _ if !web_support => SyncStatus::Unsupported,
        Some("on") => SyncStatus::On,
        Some("needs_consent") => SyncStatus::NeedsConsent,
        _ => SyncStatus::Off,
    };
    let on = status == SyncStatus::On;
    let heartbeat = match &consent {
        Some(c)
            if on
                && c.snapshot
                    .as_ref()
                    .is_some_and(|s| s.heartbeat_sec.is_some()) =>
        {
            if c.heartbeat_paused {
                Heartbeat::Paused
            } else {
                Heartbeat::On
            }
        }
        _ => Heartbeat::None,
    };
    let web_record_count = consent
        .as_ref()
        .and_then(|c| c.web_records)
        .and_then(|n| u64::try_from(n).ok());

    SyncInfo {
        status,
        enabled: consent
            .as_ref()
            .filter(|_| on)
            .map(|c| c.enabled.clone())
            .unwrap_or_default(),
        consented_at: consent
            .as_ref()
            .filter(|_| on)
            .and_then(|c| c.consented_at)
            .map(iso),
        reason: consent
            .as_ref()
            .filter(|_| !on)
            .and_then(|c| c.reason.clone()),
        queued,
        heartbeat,
        web_record_count,
        // Anything ever consented may have left something there until it is
        // deleted, which removes the row.
        has_web_copy: consent.is_some(),
        pending_off: consent.is_some_and(|c| c.pending_off),
    }
}

/// When watching began within a window, and the unwatched `(from, to)` spans.
type Watched = (Option<i64>, Vec<(i64, i64)>);

/// How long past its expected interval a tool may be before it is a gap.
fn allowance(every_ms: i64) -> i64 {
    (every_ms * 3).max(60_000)
}

/// The stretches of `[from, to]` in which the tool was not watching. Time
/// before its first report is not a gap: nothing was expected yet.
fn gaps(db: &Connection, tool: &str, from: i64, to: i64) -> AppResult<Watched> {
    let spans: Vec<(i64, i64, i64)> = db
        .prepare(
            "SELECT start, end, every FROM coverage
             WHERE tool_id = ?1 AND end >= ?2 AND start <= ?3 ORDER BY start",
        )?
        .query_map(params![tool, from, to], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<Result<_, _>>()?;
    // A span that ended before the window still says watching had begun.
    let earlier: Option<(i64, i64)> = db
        .query_row(
            "SELECT end, every FROM coverage WHERE tool_id = ?1 AND end < ?2
             ORDER BY end DESC LIMIT 1",
            params![tool, from],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let mut out = Vec::new();
    let mut covered_to = None;
    let mut every = 0;
    let mut since = None;

    if let Some((_, e)) = earlier {
        covered_to = Some(from);
        every = e;
        since = Some(from);
    }

    for (start, end, e) in spans {
        let start = start.max(from);
        since.get_or_insert(start);
        if let Some(prev) = covered_to
            && start - prev > allowance(every)
        {
            out.push((prev, start));
        }
        covered_to = Some(covered_to.unwrap_or(end).max(end.min(to)));
        every = e;
    }

    if let Some(prev) = covered_to
        && to - prev > allowance(every)
    {
        out.push((prev, to));
    }

    Ok((since, out))
}

fn coverage(db: &Connection, tool: &str, from: i64, to: i64) -> AppResult<Coverage> {
    let (since, found) = gaps(db, tool, from, to)?;

    Ok(Coverage {
        since: since.map(iso),
        gaps: found
            .into_iter()
            .map(|(a, b)| Gap {
                from: iso(a),
                to: iso(b),
            })
            .collect(),
    })
}

impl ToolStore<'_> {
    fn id(&self) -> &str {
        &self.declaration.id
    }

    /// Store one record, and queue it only if this data type may be sent.
    pub fn put(
        &self,
        data_type: &str,
        series: &str,
        time: Option<i64>,
        data: Value,
    ) -> AppResult<String> {
        if !self
            .declaration
            .data_types
            .iter()
            .any(|t| t.id == data_type)
        {
            return Err(AppError::invalid(
                "The tool did not declare that data type.",
            ));
        }
        if series.chars().count() > MAX_SERIES {
            return Err(AppError::invalid(
                "A series name is at most 120 characters.",
            ));
        }
        let text = data.to_string();
        if !data.is_object() || text.len() > MAX_RECORD_BYTES {
            return Err(AppError::invalid("A record is an object of at most 4 KiB."));
        }

        let now = self.hub.now();
        let time = time.unwrap_or(now);
        let id = uuid::Uuid::new_v4().to_string();
        let account = self.hub.api.account_id();
        let mut db = self.hub.db();
        let tx = db.transaction()?;

        tx.execute(
            "INSERT INTO records (tool_id, id, data_type, series, time, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![self.id(), id, data_type, series, time, text],
        )?;

        if let Some(account) = account
            && let Some(consent) = consent_of(&tx, &account, self.id())?
            && consent.allows(data_type, self.declaration.declaration_version)
            // Backfilled history is not what the member agreed to send.
            && consent
                .consented_at
                .is_some_and(|at| time >= at - CONSENT_SLACK_MS)
        {
            let payload = json!({ "id": id, "time": iso(time), "series": series, "data": data });
            enqueue(
                &tx,
                &account,
                self.id(),
                data_type,
                self.declaration.declaration_version,
                time,
                &payload,
            )?;
        }

        tx.commit()?;

        Ok(id)
    }

    /// Newest first.
    pub fn records(
        &self,
        data_type: &str,
        from: i64,
        to: i64,
        limit: u32,
    ) -> AppResult<Vec<Record>> {
        let db = self.hub.db();
        let mut statement = db.prepare(
            "SELECT id, series, time, data FROM records
             WHERE tool_id = ?1 AND data_type = ?2 AND time BETWEEN ?3 AND ?4
             ORDER BY time DESC LIMIT ?5",
        )?;
        let rows = statement.query_map(params![self.id(), data_type, from, to, limit], |r| {
            let data: String = r.get(3)?;
            Ok(Record {
                id: r.get(0)?,
                series: r.get(1)?,
                time: r.get(2)?,
                data: serde_json::from_str(&data).unwrap_or(Value::Null),
            })
        })?;

        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// "I am watching, and will say so again within `every_sec`." What lets a
    /// stretch with the app or machine off be told apart from a healthy one.
    pub fn alive(&self, every_sec: u32) -> AppResult<()> {
        let now = self.hub.now();
        let every = i64::from(every_sec.max(1)) * 1000;
        let db = self.hub.db();

        let extended = db.execute(
            "UPDATE coverage SET end = MAX(end, ?2), every = ?3 WHERE rowid = (
               SELECT rowid FROM coverage WHERE tool_id = ?1 ORDER BY end DESC LIMIT 1
             ) AND ?2 - end <= ?4",
            params![self.id(), now, every, allowance(every)],
        )?;

        if extended == 0 {
            db.execute(
                "INSERT INTO coverage (tool_id, start, end, every) VALUES (?1, ?2, ?2, ?3)",
                params![self.id(), now, every],
            )?;
        }

        Ok(())
    }

    /// Stretches of `[from, to]` (Unix ms) with nothing watching.
    pub fn gaps(&self, from: i64, to: i64) -> AppResult<Vec<(i64, i64)>> {
        Ok(gaps(&self.hub.db(), self.id(), from, to)?.1)
    }

    /// Raise an alert: listed, popped up unless muted, and queued for the
    /// website only if the member turned that on. The tool decides when.
    pub fn alert(&self, severity: Severity, title: &str, message: &str) -> AppResult<()> {
        self.raise(Alert {
            id: &uuid::Uuid::new_v4().to_string(),
            time: self.hub.now(),
            severity,
            title,
            message,
            desktop: true,
        })
    }

    /// An alert from the tool's engine, which names it: one sent again is
    /// listed once.
    pub fn engine_alert(&self, alert: Alert<'_>) -> AppResult<()> {
        let id = uuid::Uuid::try_parse(alert.id)
            .map_err(|_| AppError::invalid("An alert id is a UUID."))?
            .to_string();
        let now = self.hub.now();
        let time =
            if (now - NOTIFICATION_DAYS * DAY_MS..=now + CONSENT_SLACK_MS).contains(&alert.time) {
                alert.time
            } else {
                now
            };

        self.raise(Alert {
            id: &id,
            time,
            ..alert
        })
    }

    fn raise(&self, alert: Alert<'_>) -> AppResult<()> {
        let Alert {
            id,
            time,
            severity,
            title,
            message,
            desktop,
        } = alert;
        let title: String = title
            .trim()
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(120)
            .collect();
        let message: String = message.chars().take(500).collect();
        if title.is_empty() {
            return Err(AppError::invalid("An alert needs a title."));
        }

        let account = self.hub.api.account_id();
        let muted = {
            let mut db = self.hub.db();
            let tx = db.transaction()?;

            let added = tx.execute(
                "INSERT OR IGNORE INTO notifications
                   (source, account, id, created, category, severity, title, body, tool_id)
                 VALUES ('local', '', ?1, ?2, 'tool', ?3, ?4, ?5, ?6)",
                params![id, time, severity.as_str(), title, message, self.id()],
            )?;
            if added == 0 {
                return Ok(());
            }

            if let Some(account) = account
                && let Some(consent) = consent_of(&tx, &account, self.id())?
                && consent.allows(ALERTS, self.declaration.declaration_version)
                && consent
                    .consented_at
                    .is_some_and(|at| time >= at - CONSENT_SLACK_MS)
            {
                let payload = json!({
                    "id": id, "time": iso(time), "severity": severity.as_str(),
                    "title": title, "message": message,
                });
                enqueue(
                    &tx,
                    &account,
                    self.id(),
                    ALERTS,
                    self.declaration.declaration_version,
                    time,
                    &payload,
                )?;
            }

            let muted: bool =
                tx.query_row("SELECT muted FROM tools WHERE id = ?1", [self.id()], |r| {
                    r.get(0)
                })?;
            tx.commit()?;
            muted
        };

        if desktop && !muted && self.hub.popup_allowed(self.id()) {
            self.hub.emit(Event::Popup {
                title: format!("{}: {title}", self.declaration.name),
                body: message,
            });
        }
        self.hub.emit(Event::Notifications);

        Ok(())
    }

    /// The data types, other than alerts, the signed-in member sends to the
    /// website.
    pub fn consented_types(&self) -> AppResult<Vec<String>> {
        let Some(account) = self.hub.api.account_id() else {
            return Ok(Vec::new());
        };
        let consent = consent_of(&self.hub.db(), &account, self.id())?;

        Ok(consent.map_or_else(Vec::new, |consent| {
            self.declaration
                .data_types
                .iter()
                .filter(|t| t.syncable)
                .filter(|t| consent.allows(&t.id, self.declaration.declaration_version))
                .map(|t| t.id.clone())
                .collect()
        }))
    }

    /// Records an engine holds for the website. They go into the same queue as
    /// a tool's own, under the same consent, and nothing is stored here. A
    /// record that is not one is dropped, so it cannot block the rest.
    pub fn enqueue_records(&self, data_type: &str, records: &[Value]) -> AppResult<()> {
        let Some(account) = self.hub.api.account_id() else {
            return Ok(());
        };
        let version = self.declaration.declaration_version;
        let mut db = self.hub.db();
        let tx = db.transaction()?;
        let Some(consent) = consent_of(&tx, &account, self.id())? else {
            return Ok(());
        };
        let Some(since) = consent.consented_at.filter(|_| {
            consent.allows(data_type, version)
                && self
                    .declaration
                    .data_types
                    .iter()
                    .any(|t| t.id == data_type && t.syncable)
        }) else {
            return Ok(());
        };

        for record in records {
            let id = record["id"]
                .as_str()
                .and_then(|id| uuid::Uuid::try_parse(id).ok());
            let time = record["time"].as_str().and_then(parse_iso);
            let series = record["series"].as_str().unwrap_or("");
            let data = &record["data"];
            let (Some(id), Some(time)) = (id, time) else {
                continue;
            };
            if series.chars().count() > MAX_SERIES
                || !data.is_object()
                || data.to_string().len() > MAX_RECORD_BYTES
                || time < since - CONSENT_SLACK_MS
            {
                continue;
            }
            let payload = json!({
                "id": id.to_string(), "time": iso(time), "series": series, "data": data,
            });
            enqueue(&tx, &account, self.id(), data_type, version, time, &payload)?;
        }
        tx.commit()?;

        Ok(())
    }
}
