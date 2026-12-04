//! Scheduled checks, run by the app while it runs, whether or not the tool's
//! page is open. Declarative: a tool describes the check; its code never runs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::manifest::{MONITOR_TYPE, Permission};
use super::{ToolEvent, Tools, net};
use crate::data::{MonitorRow, Severity, iso};
use crate::error::{AppError, AppResult};

const MAX_MONITORS: usize = 50;
const CHECK_TIMEOUT_MS: u64 = 10_000;
const AT_ONCE: usize = 16;
/// How often the shell calls [`Tools::run_monitors`] at least, for coverage.
const ALIVE_SEC: u32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Tcp,
    Dns,
    Http,
}

impl Kind {
    fn permission(self) -> Permission {
        match self {
            Self::Tcp => Permission::NetTcp,
            Self::Dns => Permission::NetDns,
            Self::Http => Permission::NetHttp,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Dns => "dns",
            Self::Http => "http",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Monitor {
    id: String,
    name: String,
    kind: Kind,
    /// `host:port`, a host name, or an http(s) address.
    target: String,
    interval_sec: u32,
    failures_before_alert: u32,
    enabled: bool,
}

/// `host:port`, with IPv6 addresses in brackets.
fn host_port(target: &str) -> Option<(String, u16)> {
    let (host, port) = target.rsplit_once(':')?;
    let host = match host.strip_prefix('[') {
        Some(inner) => inner.strip_suffix(']')?,
        None if host.contains(':') => return None,
        None => host,
    };
    let port: u16 = port.parse().ok()?;

    (!host.is_empty() && port != 0).then(|| (host.to_string(), port))
}

impl Monitor {
    /// The host the check goes to.
    fn host(&self) -> AppResult<String> {
        let bad = || AppError::invalid("The monitor's target is not valid for its kind.");
        match self.kind {
            Kind::Tcp => host_port(&self.target).map(|(h, _)| h).ok_or_else(bad),
            Kind::Dns => Ok(self.target.clone()),
            Kind::Http => net::parse_url(&self.target)?
                .host_str()
                .map(str::to_string)
                .ok_or_else(bad),
        }
    }

    fn validate(&self) -> AppResult<()> {
        let id = (1..=48).contains(&self.id.len())
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !id {
            return Err(AppError::invalid(
                "A monitor id is 1 to 48 letters or digits.",
            ));
        }
        if self.name.trim().is_empty()
            || self.name.chars().count() > 60
            || self.name.chars().any(char::is_control)
        {
            return Err(AppError::invalid("A monitor name is 1 to 60 characters."));
        }
        if !(30..=86_400).contains(&self.interval_sec) {
            return Err(AppError::invalid("intervalSec is 30 to 86400."));
        }
        if !(1..=10).contains(&self.failures_before_alert) {
            return Err(AppError::invalid("failuresBeforeAlert is 1 to 10."));
        }
        if self.target.len() > 2048 || self.target.chars().any(|c| c.is_control() || c == ' ') {
            return Err(AppError::invalid("The monitor's target is not valid."));
        }
        self.host().map(drop)
    }
}

/// Whether a stored row is an enabled monitor.
pub(super) fn enabled(row: &MonitorRow) -> bool {
    serde_json::from_str::<Monitor>(&row.config).is_ok_and(|m| m.enabled)
}

struct Verdict {
    ok: bool,
    latency_ms: Option<u64>,
    error: Option<String>,
}

async fn check(
    resolver: &dyn net::Resolver,
    monitor: &Monitor,
    private: bool,
    app_version: &str,
) -> AppResult<Verdict> {
    let timeout = net::timeout_of(Some(CHECK_TIMEOUT_MS));

    Ok(match monitor.kind {
        Kind::Tcp => {
            let (host, port) =
                host_port(&monitor.target).ok_or_else(|| AppError::invalid("Bad target."))?;
            let r = net::tcp(resolver, &host, port, private, timeout).await?;
            Verdict {
                ok: r.open,
                latency_ms: r.latency_ms,
                error: r.error,
            }
        }
        Kind::Dns => {
            let r = net::dns(resolver, &monitor.target, private, timeout).await?;
            Verdict {
                ok: r.error.is_none(),
                latency_ms: Some(r.latency_ms),
                error: r.error,
            }
        }
        Kind::Http => {
            let request = net::HttpRequest {
                url: monitor.target.clone(),
                head: false,
                headers: Vec::new(),
                timeout,
            };
            let r = net::http(resolver, &request, app_version, private).await?;
            let ok = r.error.is_none() && (200..400).contains(&r.status);
            Verdict {
                ok,
                latency_ms: (r.status != 0).then_some(r.latency_ms),
                error: r
                    .error
                    .or_else(|| (!ok).then(|| format!("status {}", r.status))),
            }
        }
    })
}

impl Tools {
    pub(super) async fn set_monitor(
        &self,
        tool: &str,
        allowed: &BTreeSet<Permission>,
        monitor: Monitor,
    ) -> AppResult<()> {
        monitor.validate()?;
        if !allowed.contains(&monitor.kind.permission()) {
            return Err(AppError::new(
                "permission_denied",
                "The tool does not have the permission that kind of check needs.",
            ));
        }
        // A literal local address is refused now; names are checked every run.
        let host = monitor.host()?;
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        if bare.parse::<std::net::IpAddr>().is_ok() {
            net::resolve(
                self.resolver.as_ref(),
                bare,
                allowed.contains(&Permission::NetPrivate),
                net::timeout_of(None),
            )
            .await?;
        }
        let rows = self.hub.monitor_rows(Some(tool))?;
        if rows.len() >= MAX_MONITORS && !rows.iter().any(|r| r.id == monitor.id) {
            return Err(AppError::new("limit", "A tool has at most 50 monitors."));
        }
        let before = rows.iter().filter(|r| enabled(r)).count();
        self.hub
            .monitor_put(tool, &monitor.id, &serde_json::to_string(&monitor)?)?;
        self.monitors_changed(tool, before)
    }

    pub(super) fn remove_monitor(&self, tool: &str, id: &str) -> AppResult<()> {
        let before = self.enabled_monitors(tool)?;
        self.hub.monitor_delete(tool, Some(id))?;
        self.monitors_changed(tool, before)
    }

    pub(super) fn enabled_monitors(&self, tool: &str) -> AppResult<usize> {
        let rows = self.hub.monitor_rows(Some(tool))?;

        Ok(rows.iter().filter(|r| enabled(r)).count())
    }

    /// The count is all the app's screens show of monitors, so nothing is said
    /// when it stays: a tool may rewrite its monitors as often as it likes.
    fn monitors_changed(&self, tool: &str, before: usize) -> AppResult<()> {
        if self.enabled_monitors(tool)? != before {
            self.emit(ToolEvent::MonitorsChanged);
        }

        Ok(())
    }

    /// The definitions, each with whether it is down (`null`: not known yet).
    pub(super) fn list_monitors(&self, tool: &str) -> AppResult<Value> {
        let rows = self.hub.monitor_rows(Some(tool))?;

        Ok(rows
            .iter()
            .filter_map(|row| {
                let mut value: Value = serde_json::from_str(&row.config).ok()?;
                value["down"] = json!(row.down);
                Some(value)
            })
            .collect())
    }

    /// What a tool's monitors may do now; `None`: they do not run.
    fn monitor_rights(&self, tool: &str) -> Option<BTreeSet<Permission>> {
        let installed = self.installed();
        let entry = self.runnable(&installed, tool).ok()?;
        let allowed = Self::effective(&entry, &self.active_addons(&installed, tool));

        allowed.contains(&Permission::Monitors).then_some(allowed)
    }

    /// Run what is due. Call every few seconds, one call at a time.
    pub async fn run_monitors(self: &Arc<Self>) -> AppResult<()> {
        let now = self.hub.now();
        let mut rights: BTreeMap<String, Option<BTreeSet<Permission>>> = BTreeMap::new();
        let mut watching = BTreeSet::new();
        let mut due = Vec::new();

        for row in self.hub.monitor_rows(None)? {
            let Ok(monitor) = serde_json::from_str::<Monitor>(&row.config) else {
                continue;
            };
            let allowed = rights
                .entry(row.tool_id.clone())
                .or_insert_with(|| self.monitor_rights(&row.tool_id));
            let Some(allowed) = allowed else { continue };
            if !monitor.enabled || !allowed.contains(&monitor.kind.permission()) {
                continue;
            }
            watching.insert(row.tool_id.clone());
            // A next run far ahead means the clock went back.
            let later = now + i64::from(monitor.interval_sec) * 1000;
            if (row.next_run <= now || row.next_run > later) && due.len() < AT_ONCE {
                let private = allowed.contains(&Permission::NetPrivate);
                due.push((row, monitor, private));
            }
        }

        // "Still watching": what a stretch with the app off is told apart by.
        for tool in &watching {
            if let Ok(store) = self.hub.tool(tool) {
                store.alive(ALIVE_SEC)?;
            }
        }

        let mut checks = JoinSet::new();
        for (row, monitor, private) in due {
            let tools = self.clone();
            checks.spawn(async move {
                let verdict = check(
                    tools.resolver.as_ref(),
                    &monitor,
                    private,
                    &tools.app_version.to_string(),
                )
                .await
                // A target that now leads somewhere forbidden is a failure.
                .unwrap_or_else(|e| Verdict {
                    ok: false,
                    latency_ms: None,
                    error: Some(e.message),
                });
                tools.settle(row, &monitor, verdict).await
            });
        }
        while let Some(done) = checks.join_next().await {
            if let Ok(Err(e)) = done {
                tracing::warn!("monitor: {e}");
            }
        }

        Ok(())
    }

    async fn settle(
        &self,
        mut row: MonitorRow,
        monitor: &Monitor,
        verdict: Verdict,
    ) -> AppResult<()> {
        let _change = self.changes.lock().await;
        // Removed, changed or turned off while the check ran: say nothing.
        let current = self
            .hub
            .monitor_rows(Some(&row.tool_id))?
            .into_iter()
            .any(|r| r.id == row.id && r.config == row.config);
        if !current || self.monitor_rights(&row.tool_id).is_none() {
            return Ok(());
        }
        let store = self.hub.tool(&row.tool_id)?;
        let now = self.hub.now();
        let mut alert = None;

        if verdict.ok {
            if row.down == Some(true) {
                alert = Some((
                    Severity::Info,
                    format!("{} is answering again", monitor.name),
                    format!("{} {} recovered.", monitor.kind.as_str(), monitor.target),
                ));
            }
            row.down = Some(false);
            row.failures = 0;
        } else {
            row.failures = row.failures.saturating_add(1);
            if row.failures >= monitor.failures_before_alert && row.down != Some(true) {
                row.down = Some(true);
                alert = Some((
                    Severity::Warning,
                    format!("{} is not answering", monitor.name),
                    format!(
                        "{} {}: {}",
                        monitor.kind.as_str(),
                        monitor.target,
                        verdict.error.as_deref().unwrap_or("no reply")
                    ),
                ));
            }
        }
        row.next_run = now + i64::from(monitor.interval_sec) * 1000;
        self.hub.monitor_state(&row)?;

        let data = json!({
            "name": monitor.name,
            "kind": monitor.kind,
            "target": monitor.target.chars().take(500).collect::<String>(),
            "ok": verdict.ok,
            "latencyMs": verdict.latency_ms,
            "error": verdict.error,
        });
        // Absent if only an add-on may run monitors for this tool.
        if let Err(e) = store.put(MONITOR_TYPE, &monitor.id, Some(now), data.clone()) {
            tracing::debug!("monitor result not stored: {e}");
        }
        // Sorting the namespace after every result would be most of the work.
        if self.limits.due_trim(&row.tool_id) {
            store.trim()?;
        }
        if let Some((severity, title, message)) = alert {
            store.alert(severity, &title, &message)?;
        }

        let mut event = data;
        event["monitorId"] = json!(monitor.id);
        event["time"] = json!(iso(now));
        event["down"] = json!(row.down);
        self.emit(ToolEvent::MonitorResult {
            tool_id: row.tool_id,
            data: event,
        });

        Ok(())
    }
}
