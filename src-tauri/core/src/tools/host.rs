//! The functions a tool may call. Every call names a session; which tool that
//! is and what it may do is looked up here, every time.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use super::engine::client;
use super::manifest::{MONITOR_TYPE, Permission};
use super::monitors::Monitor;
use super::{ToolEvent, Tools, hosted, net, scan};
use crate::data::{Query, Severity, SyncStatus, iso, parse_iso};
use crate::error::{AppError, AppResult};

const MAX_SAVE: usize = 10 * 1024 * 1024;
const NET_AT_ONCE_PER_TOOL: usize = 8;
const NET_AT_ONCE: usize = 32;
const MAX_SCAN_PORTS: usize = 65_535;
const SCAN_TIMEOUT_MS: u64 = 1000;

/// Calls to engines in flight, per tool.
const ENGINE_AT_ONCE: usize = 32;
const MAX_ENGINE_PARAMS: usize = 1024 * 1024;
/// How long a call waits for an engine that is starting, then for its answer.
const ENGINE_START: Duration = Duration::from_secs(10);
const ENGINE_ANSWER: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineCall {
    method: String,
    #[serde(default)]
    params: Value,
}

/// What a page may ask of its engine: the reserved methods are the app's.
fn check_engine_call(call: &EngineCall) -> AppResult<()> {
    if !client::valid_name(&call.method)
        || matches!(call.method.as_str(), "hello" | "shutdown")
        || call.method == "sync"
        || call.method.starts_with("sync.")
    {
        return Err(AppError::invalid("That engine method cannot be called."));
    }
    if call.params.to_string().len() > MAX_ENGINE_PARAMS {
        return Err(AppError::new("limit", "The parameters are over 1 MiB."));
    }

    Ok(())
}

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
    engine: Mutex<HashMap<String, Arc<Semaphore>>>,
    puts: Mutex<HashMap<String, u32>>,
    saving: Mutex<HashSet<String>>,
    /// The one scan each tool may be running.
    scans: Mutex<HashMap<String, Scanning>>,
    /// Outlives a scan, so starting again does not earn another burst.
    paces: Mutex<HashMap<String, Arc<Mutex<scan::Pace>>>>,
    places: Places,
}

/// The connects of all scans together.
struct Places(Arc<Semaphore>);

impl Default for Places {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(scan::AT_ONCE)))
    }
}

struct Scanning {
    session: String,
    id: String,
    stop: watch::Sender<bool>,
}

/// A running scan's entry, removed when dropped.
struct ScanSlot<'a> {
    limits: &'a Limits,
    tool: String,
}

impl Drop for ScanSlot<'_> {
    fn drop(&mut self) {
        self.limits
            .scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.tool);
    }
}

fn slow_down() -> AppError {
    AppError::new("limit", "The tool is doing that too often. Slow down.")
}

impl Limits {
    /// Take one from a bucket of `burst` that refills at `per_second`.
    pub(super) fn take(
        &self,
        tool: &str,
        what: &'static str,
        burst: f64,
        per_second: f64,
    ) -> AppResult<()> {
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

    fn engine_place(&self, tool: &str) -> AppResult<OwnedSemaphorePermit> {
        self.engine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(tool.to_string())
            .or_insert_with(|| Arc::new(Semaphore::new(ENGINE_AT_ONCE)))
            .clone()
            .try_acquire_owned()
            .map_err(|_| AppError::new("limit", "Too many engine calls at once."))
    }

    /// A network operation in flight, released when dropped.
    fn network(&self, tool: &str) -> AppResult<Running<'_>> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let total: usize = running.values().sum();
        let mine = running.entry(tool.to_string()).or_default();
        if *mine >= NET_AT_ONCE_PER_TOOL || total >= NET_AT_ONCE {
            return Err(AppError::new(
                "limit",
                "Too many network operations at once.",
            ));
        }
        // Last, so a call refused above costs nothing.
        self.take(tool, "net", 60.0, 10.0)?;
        *mine += 1;

        Ok(Running {
            limits: self,
            tool: tool.to_string(),
        })
    }

    /// Claim the tool's one scan.
    fn start_scan(
        &self,
        tool: &str,
        session: &str,
        id: &str,
    ) -> AppResult<(ScanSlot<'_>, watch::Receiver<bool>)> {
        let mut scans = self.scans.lock().unwrap_or_else(|e| e.into_inner());
        if scans.contains_key(tool) {
            return Err(AppError::new("limit", "A scan is already running."));
        }
        let (stop, stopped) = watch::channel(false);
        scans.insert(
            tool.to_string(),
            Scanning {
                session: session.to_string(),
                id: id.to_string(),
                stop,
            },
        );

        Ok((
            ScanSlot {
                limits: self,
                tool: tool.to_string(),
            },
            stopped,
        ))
    }

    /// Only the page that started a scan can stop it.
    fn cancel_scan(&self, tool: &str, session: &str, id: &str) -> bool {
        self.scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(tool)
            .filter(|s| s.session == session && s.id == id)
            .is_some_and(|s| s.stop.send(true).is_ok())
    }

    fn pace(&self, tool: &str) -> Arc<Mutex<scan::Pace>> {
        self.paces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(tool.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(scan::Pace::new(scan::BURST, scan::PER_SECOND))))
            .clone()
    }

    /// Whether to trim the tool's records on this put.
    pub(super) fn due_trim(&self, tool: &str) -> bool {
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
struct Scan {
    scan_id: String,
    host: String,
    ports: Vec<u16>,
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScanId {
    scan_id: String,
}

fn check_scan_id(id: &str) -> AppResult<()> {
    let ok = (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');

    ok.then_some(())
        .ok_or_else(|| AppError::invalid("A scanId is 1 to 64 letters, digits, - or _."))
}

/// The ports to try, in the order given, each once.
fn ports_to_scan(asked: &[u16]) -> AppResult<Vec<u16>> {
    if asked.is_empty() || asked.len() > MAX_SCAN_PORTS || asked.contains(&0) {
        return Err(AppError::invalid(
            "ports is 1 to 65535 ports, each 1 to 65535.",
        ));
    }
    let mut seen = vec![false; usize::from(u16::MAX) + 1];

    Ok(asked
        .iter()
        .copied()
        .filter(|p| !std::mem::replace(&mut seen[usize::from(*p)], true))
        .collect())
}

/// Do `work` unless the session ends first, which drops it and with it every
/// connection it has open.
async fn while_open<T>(
    mut closed: watch::Receiver<()>,
    work: impl Future<Output = AppResult<T>>,
) -> AppResult<T> {
    tokio::select! {
        biased;
        // Nothing is ever sent: this ends when the session is dropped.
        _ = closed.changed() => Err(AppError::new("not_found", "This tool page was closed.")),
        done = work => done,
    }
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

/// The permissions a method needs. `Err`: no such method.
fn needs(method: &str) -> AppResult<&'static [Permission]> {
    Ok(match method {
        "app.info" | "storage.put" | "storage.query" | "storage.delete" | "storage.kv.get"
        | "storage.kv.set" | "storage.kv.delete" | "sync.status" | "sync.request" => &[],
        "net.resolve" => &[Permission::NetDns],
        "net.tcpConnect" => &[Permission::NetTcp],
        "net.tcpScan" | "net.tcpScanCancel" => &[Permission::NetTcp, Permission::NetScan],
        "net.http" => &[Permission::NetHttp],
        "alerts.raise" => &[Permission::Notifications],
        "monitors.set" | "monitors.list" | "monitors.remove" => &[Permission::Monitors],
        "files.save" => &[Permission::FilesSave],
        "engine.status" | "engine.call" | "engine.restart" | "engine.captureSetup" => {
            &[Permission::Engine]
        }
        "hosted.list" | "hosted.put" | "hosted.delete" | "hosted.results" => {
            &[Permission::HostedMonitors]
        }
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

    /// `net.tcpScan`: resolve and check once, then every port to that address.
    async fn tcp_scan(
        &self,
        tool: &str,
        session: &str,
        p: Scan,
        private: bool,
    ) -> AppResult<Value> {
        check_scan_id(&p.scan_id)?;
        let ports = ports_to_scan(&p.ports)?;
        let (_slot, mut stop) = self.limits.start_scan(tool, session, &p.scan_id)?;
        let started = Instant::now();
        let total = ports.len();
        let answer = |address: Option<String>, hits: &[scan::Hit], cancelled, error| {
            json!({
                "scanId": p.scan_id,
                "address": address,
                "total": total,
                "done": hits.len(),
                "cancelled": cancelled,
                "error": error,
                "durationMs": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "results": hits,
            })
        };
        let lookup = net::resolve(
            self.resolver.as_ref(),
            &p.host,
            private,
            net::timeout_of(None),
        );
        let found = tokio::select! {
            biased;
            _ = stop.changed() => return Ok(answer(None, &[], true, None)),
            found = lookup => found,
        };
        let addresses = match found {
            Ok(found) => found,
            // A name that does not resolve is an answer about the target.
            Err(e) if e.code == "network" => {
                return Ok(answer(None, &[], false, Some(e.message)));
            }
            Err(e) => return Err(e),
        };
        let address = addresses
            .iter()
            .find(|a| a.is_ipv4())
            .or(addresses.first())
            .copied()
            .ok_or_else(|| AppError::network("Could not resolve that name."))?;
        let job = scan::Job {
            address,
            ports,
            timeout: net::timeout_of(Some(p.timeout_ms.unwrap_or(SCAN_TIMEOUT_MS))),
            places: self.limits.places.0.clone(),
            pace: self.limits.pace(tool),
        };
        let (hits, cancelled) = scan::run(job, stop, |new, done| {
            self.emit(ToolEvent::ScanProgress {
                tool_id: tool.to_string(),
                session_id: session.to_string(),
                data: json!({
                    "scanId": p.scan_id,
                    "done": done,
                    "total": total,
                    "results": new,
                }),
            });
        })
        .await;

        Ok(answer(Some(address.to_string()), &hits, cancelled, None))
    }

    /// One call from the frame of `session_id`.
    pub async fn call(&self, session_id: &str, method: &str, input: Value) -> AppResult<Outcome> {
        let (tool, addons) = self.session(session_id)?;
        let closed = self.session_closed(session_id)?;
        let id = tool.manifest.id.clone();
        self.limits.take(&id, "call", 300.0, 100.0)?;

        let allowed = Self::effective(&tool, &addons);
        if let Some(permission) = needs(method)?.iter().find(|p| !allowed.contains(p)) {
            return Err(denied(*permission));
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
                let work = net::dns(
                    self.resolver.as_ref(),
                    &p.host,
                    private,
                    net::timeout_of(p.timeout_ms),
                );
                let result = while_open(closed, work).await?;
                value(serde_json::to_value(result)?)
            }
            "net.tcpConnect" => {
                let p: Connect = params(input)?;
                let _running = self.limits.network(&id)?;
                let work = net::tcp(
                    self.resolver.as_ref(),
                    &p.host,
                    p.port,
                    private,
                    net::timeout_of(p.timeout_ms),
                );
                let result = while_open(closed, work).await?;
                value(serde_json::to_value(result)?)
            }
            "net.tcpScan" => {
                let p: Scan = params(input)?;
                value(while_open(closed, self.tcp_scan(&id, session_id, p, private)).await?)
            }
            "net.tcpScanCancel" => {
                let p: ScanId = params(input)?;
                check_scan_id(&p.scan_id)?;
                let cancelled = self.limits.cancel_scan(&id, session_id, &p.scan_id);
                value(json!({ "cancelled": cancelled }))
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
                let request = net::HttpRequest {
                    url: p.url,
                    head,
                    headers,
                    timeout: net::timeout_of(p.timeout_ms),
                };
                let app = self.app_version.to_string();
                let work = net::http(self.resolver.as_ref(), &request, &app, private);
                let result = while_open(closed, work).await?;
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
            "engine.status" => value(self.engine_status(&id, &tool).await?),
            "engine.call" => {
                let p: EngineCall = params(input)?;
                check_engine_call(&p)?;
                let _place = self.limits.engine_place(&id)?;
                let work = async {
                    let engine = self.engines.client(&id, ENGINE_START).await?;
                    engine.call(&p.method, p.params, ENGINE_ANSWER).await
                };
                value(while_open(closed, work).await?)
            }
            "engine.restart" => {
                self.limits.take(&id, "engine-restart", 3.0, 0.1)?;
                self.restart_engine(&id)?;
                done()
            }
            "engine.captureSetup" => {
                self.limits.take(&id, "capture", 1.0, 0.1)?;
                if !tool.manifest.engine.as_ref().is_some_and(|e| e.capture) {
                    return Err(AppError::invalid("This tool does not capture packets."));
                }
                self.emit(ToolEvent::CaptureRequest { tool_id: id });
                value(json!({ "requested": true }))
            }
            "hosted.list" | "hosted.put" | "hosted.delete" | "hosted.results" => {
                self.limits.take(&id, "hosted", 30.0, 2.0)?;
                let work = hosted::call(&self.api, method, input);
                value(while_open(closed, work).await?)
            }
            "monitors.remove" => {
                let p: MonitorId = params(input)?;
                self.remove_monitor(&id, &p.id)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_refused_for_concurrency_costs_no_rate() {
        let limits = Limits::default();
        let held: Vec<_> = (0..NET_AT_ONCE_PER_TOOL)
            .map(|_| limits.network("t").unwrap())
            .collect();
        for _ in 0..500 {
            assert!(limits.network("t").is_err());
        }
        drop(held);
        // Of the burst of 60, only the 8 that ran are gone.
        for _ in 0..60 - NET_AT_ONCE_PER_TOOL {
            drop(limits.network("t").unwrap());
        }
    }

    #[test]
    fn ports_are_tried_once_in_the_order_given() {
        assert_eq!(ports_to_scan(&[443, 22, 443, 80]).unwrap(), [443, 22, 80]);
        assert_eq!(ports_to_scan(&[u16::MAX]).unwrap(), [u16::MAX]);
        assert!(ports_to_scan(&[]).is_err());
        assert!(ports_to_scan(&[1, 0]).is_err());
    }
}
