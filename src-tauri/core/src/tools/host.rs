//! The functions a tool may call. Every call names a session; which tool that
//! is and what it may do is looked up here, every time.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

use base64::Engine as _;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::manifest::{MONITOR_TYPE, Permission};
use super::monitors::Monitor;
use super::{ToolEvent, Tools, net};
use crate::data::{Query, Severity, SyncStatus, iso, parse_iso};
use crate::error::{AppError, AppResult};

const MAX_SAVE: usize = 10 * 1024 * 1024;
const NET_AT_ONCE_PER_TOOL: usize = 8;
const NET_AT_ONCE: usize = 32;

/// What the shell has to do to answer a call.
#[derive(Debug)]
pub enum Outcome {
    Value(Value),
    /// Offer these bytes in a save dialog; the answer is `{ saved }`.
    SaveFile {
        tool_id: String,
        name: String,
        bytes: Vec<u8>,
    },
}

// ------------------------------------------------------------------ Limits

struct Bucket {
    tokens: f64,
    at: Instant,
}

/// Per tool, so one cannot starve the app or the others.
#[derive(Default)]
pub(super) struct Limits {
    buckets: Mutex<HashMap<(String, &'static str), Bucket>>,
    running: Mutex<HashMap<String, usize>>,
    puts: Mutex<HashMap<String, u32>>,
    saving: Mutex<HashSet<String>>,
}

fn slow_down() -> AppError {
    AppError::new("limit", "The tool is doing that too often. Slow down.")
}

impl Limits {
    /// Take one from a bucket of `burst` that refills at `per_second`.
    fn take(&self, tool: &str, what: &'static str, burst: f64, per_second: f64) -> AppResult<()> {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let bucket = buckets.entry((tool.to_string(), what)).or_insert(Bucket {
            tokens: burst,
            at: Instant::now(),
        });
        bucket.tokens = (bucket.tokens + bucket.at.elapsed().as_secs_f64() * per_second).min(burst);
        bucket.at = Instant::now();
        if bucket.tokens < 1.0 {
            return Err(slow_down());
        }
        bucket.tokens -= 1.0;

        Ok(())
    }

    /// A network operation in flight, released when dropped.
    fn network(&self, tool: &str) -> AppResult<Running<'_>> {
        self.take(tool, "net", 60.0, 10.0)?;
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let total: usize = running.values().sum();
        let mine = running.entry(tool.to_string()).or_default();
        if *mine >= NET_AT_ONCE_PER_TOOL || total >= NET_AT_ONCE {
            return Err(AppError::new(
                "limit",
                "Too many network operations at once.",
            ));
        }
        *mine += 1;

        Ok(Running {
            limits: self,
            tool: tool.to_string(),
        })
    }

    /// Whether to trim the tool's records on this put.
    fn due_trim(&self, tool: &str) -> bool {
        let mut puts = self.puts.lock().unwrap_or_else(|e| e.into_inner());
        let n = puts.entry(tool.to_string()).or_default();
        *n = n.wrapping_add(1);
        *n % 500 == 1
    }

    /// One save dialog per tool at a time. `false`: one is already open.
    pub(super) fn start_save(&self, tool: &str) -> bool {
        self.saving
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tool.to_string())
    }

    pub(super) fn end_save(&self, tool: &str) {
        self.saving
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(tool);
    }
}

struct Running<'a> {
    limits: &'a Limits,
    tool: String,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut running = self
            .limits
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(n) = running.get_mut(&self.tool) {
            *n = n.saturating_sub(1);
        }
    }
}

// ------------------------------------------------------------------ Parameters

fn params<T: DeserializeOwned>(value: Value) -> AppResult<T> {
    serde_json::from_value(value).map_err(|e| AppError::invalid(format!("Bad parameters: {e}.")))
}

fn time(text: Option<&str>) -> AppResult<Option<i64>> {
    text.map(|t| parse_iso(t).ok_or_else(|| AppError::invalid("Times are ISO-8601.")))
        .transpose()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Put {
    data_type: String,
    #[serde(default)]
    series: String,
    time: Option<String>,
    data: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Select {
    data_type: String,
    series: Option<String>,
    from: Option<String>,
    to: Option<String>,
    limit: Option<u32>,
    cursor: Option<String>,
}

impl Select {
    fn query(&self) -> AppResult<Query> {
        Ok(Query {
            series: self.series.clone(),
            from: time(self.from.as_deref())?,
            to: time(self.to.as_deref())?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyValue {
    key: String,
    value: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Resolve {
    host: String,
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Connect {
    host: String,
    port: u16,
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Http {
    url: String,
    method: Option<String>,
    #[serde(default)]
    headers: Map<String, Value>,
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Alert {
    severity: Severity,
    title: String,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MonitorId {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    name: String,
    text: Option<String>,
    base64: Option<String>,
}

/// A file name to suggest, never a path.
pub(super) fn file_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') => '_',
            c => c,
        })
        .take(100)
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']);

    if cleaned.is_empty() {
        "export".to_string()
    } else {
        cleaned.to_string()
    }
}

/// The permission a method needs, if any. `Err`: no such method.
fn needs(method: &str) -> AppResult<Option<Permission>> {
    Ok(match method {
        "app.info" | "storage.put" | "storage.query" | "storage.delete" | "storage.kv.get"
        | "storage.kv.set" | "storage.kv.delete" | "sync.status" | "sync.request" => None,
        "net.resolve" => Some(Permission::NetDns),
        "net.tcpConnect" => Some(Permission::NetTcp),
        "net.http" => Some(Permission::NetHttp),
        "alerts.raise" => Some(Permission::Notifications),
        "monitors.set" | "monitors.list" | "monitors.remove" => Some(Permission::Monitors),
        "files.save" => Some(Permission::FilesSave),
        _ => return Err(AppError::new("not_found", "There is no such function.")),
    })
}

fn denied(permission: Permission) -> AppError {
    let name = serde_json::to_value(permission)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    AppError::new(
        "permission_denied",
        format!("The tool does not have the {name} permission."),
    )
}

impl Tools {
    pub fn finish_save(&self, tool_id: &str) {
        self.limits.end_save(tool_id);
    }

    /// One call from the frame of `session_id`.
    pub async fn call(&self, session_id: &str, method: &str, input: Value) -> AppResult<Outcome> {
        let (tool, addons) = self.session(session_id)?;
        let id = tool.manifest.id.clone();
        self.limits.take(&id, "call", 300.0, 100.0)?;

        let allowed = Self::effective(&tool, &addons);
        if let Some(permission) = needs(method)?
            && !allowed.contains(&permission)
        {
            return Err(denied(permission));
        }
        let private = allowed.contains(&Permission::NetPrivate);
        let input = if input.is_null() { json!({}) } else { input };
        let store = || self.hub.tool(&id);
        let value = |v: Value| Ok(Outcome::Value(v));
        let done = || Ok(Outcome::Value(Value::Null));

        match method {
            "app.info" => value(json!({
                "appVersion": self.app_version.to_string(),
                "toolId": id,
                "toolVersion": tool.manifest.version.to_string(),
                "platform": crate::auth::platform(),
                "permissions": allowed,
                "extensionPoints": tool.manifest.extension_points,
                "addons": addons.iter().map(|(addon, e)| json!({
                    "id": addon,
                    "version": e.manifest.version.to_string(),
                    "uses": e.manifest.addon.as_ref().map(|a| a.uses.clone()).unwrap_or_default(),
                })).collect::<Vec<_>>(),
            })),
            "storage.put" => {
                let p: Put = params(input)?;
                if p.data_type == MONITOR_TYPE {
                    return Err(AppError::invalid(
                        "Monitor results are written by TekWorks.",
                    ));
                }
                let at = time(p.time.as_deref())?;
                let record = store()?.put(&p.data_type, &p.series, at, p.data)?;
                if self.limits.due_trim(&id) {
                    store()?.trim()?;
                }
                value(json!({ "id": record }))
            }
            "storage.query" => {
                let p: Select = params(input)?;
                let page = store()?.query(
                    &p.data_type,
                    &p.query()?,
                    p.limit.unwrap_or(100),
                    p.cursor.as_deref(),
                )?;
                value(json!({
                    "items": page.items.iter().map(|r| json!({
                        "id": r.id, "series": r.series, "time": iso(r.time), "data": r.data,
                    })).collect::<Vec<_>>(),
                    "nextCursor": page.next_cursor,
                }))
            }
            "storage.delete" => {
                let p: Select = params(input)?;
                let deleted = store()?.delete(&p.data_type, &p.query()?)?;
                value(json!({ "deleted": deleted }))
            }
            "storage.kv.get" => {
                let p: Key = params(input)?;
                value(json!({ "value": store()?.kv_get(&p.key)? }))
            }
            "storage.kv.set" => {
                let p: KeyValue = params(input)?;
                store()?.kv_set(&p.key, &p.value)?;
                done()
            }
            "storage.kv.delete" => {
                let p: Key = params(input)?;
                store()?.kv_delete(&p.key)?;
                done()
            }
            "net.resolve" => {
                let p: Resolve = params(input)?;
                let _running = self.limits.network(&id)?;
                let result = net::dns(
                    self.resolver.as_ref(),
                    &p.host,
                    private,
                    net::timeout_of(p.timeout_ms),
                )
                .await?;
                value(serde_json::to_value(result)?)
            }
            "net.tcpConnect" => {
                let p: Connect = params(input)?;
                let _running = self.limits.network(&id)?;
                let result = net::tcp(
                    self.resolver.as_ref(),
                    &p.host,
                    p.port,
                    private,
                    net::timeout_of(p.timeout_ms),
                )
                .await?;
                value(serde_json::to_value(result)?)
            }
            "net.http" => {
                let p: Http = params(input)?;
                let head = match p.method.as_deref().unwrap_or("GET") {
                    "GET" => false,
                    "HEAD" => true,
                    _ => return Err(AppError::invalid("Only GET and HEAD.")),
                };
                let headers = p
                    .headers
                    .iter()
                    .map(|(k, v)| {
                        v.as_str()
                            .map(|v| (k.clone(), v.to_string()))
                            .ok_or_else(|| AppError::invalid("Header values are text."))
                    })
                    .collect::<AppResult<Vec<_>>>()?;
                let _running = self.limits.network(&id)?;
                let result = net::http(
                    self.resolver.as_ref(),
                    &net::HttpRequest {
                        url: p.url,
                        head,
                        headers,
                        timeout: net::timeout_of(p.timeout_ms),
                    },
                    &self.app_version.to_string(),
                    private,
                )
                .await?;
                value(serde_json::to_value(result)?)
            }
            "alerts.raise" => {
                let p: Alert = params(input)?;
                self.limits.take(&id, "alert", 10.0, 1.0 / 6.0)?;
                store()?.alert(p.severity, &p.title, &p.message)?;
                done()
            }
            "monitors.set" => {
                let monitor: Monitor = params(input)?;
                self.set_monitor(&id, &allowed, monitor).await?;
                value(self.list_monitors(&id)?)
            }
            "monitors.list" => value(self.list_monitors(&id)?),
            "monitors.remove" => {
                let p: MonitorId = params(input)?;
                self.hub.monitor_delete(&id, Some(&p.id))?;
                self.emit(ToolEvent::Changed);
                value(self.list_monitors(&id)?)
            }
            "files.save" => {
                let p: Save = params(input)?;
                let bytes = match (p.text, p.base64) {
                    (Some(text), None) => text.into_bytes(),
                    (None, Some(data)) => base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|_| AppError::invalid("That is not base64."))?,
                    _ => return Err(AppError::invalid("Give either text or base64.")),
                };
                if bytes.len() > MAX_SAVE {
                    return Err(AppError::new("limit", "A saved file is at most 10 MiB."));
                }
                self.limits.take(&id, "save", 5.0, 0.2)?;
                if !self.limits.start_save(&id) {
                    return Err(AppError::new("limit", "A save dialog is already open."));
                }
                Ok(Outcome::SaveFile {
                    tool_id: id.clone(),
                    name: file_name(&p.name),
                    bytes,
                })
            }
            "sync.status" => {
                let overview = self.hub.overview()?;
                let sync = overview.tools.iter().find(|t| t.id == id).map(|t| &t.sync);
                value(json!({
                    "status": sync.map_or(SyncStatus::Unsupported, |s| s.status),
                    "enabled": sync.map(|s| s.enabled.clone()).unwrap_or_default(),
                }))
            }
            "sync.request" => {
                self.limits.take(&id, "sync", 1.0, 0.1)?;
                let web = tool
                    .manifest
                    .declaration()
                    .is_some_and(|d| !d.web_types().is_empty());
                if !web {
                    return Err(AppError::invalid("This tool does not support web sync."));
                }
                // Only asks: consent is the member's, in the app's own prompt.
                self.emit(ToolEvent::SyncRequest {
                    tool_id: id.clone(),
                });
                value(json!({ "requested": true }))
            }
            _ => Err(AppError::new("not_found", "There is no such function.")),
        }
    }
}
