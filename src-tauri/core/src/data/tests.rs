//! Against a loopback stand-in that behaves like docs/sync-contract.md.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    /// Without the prefix and query.
    path: String,
    /// The account the bearer token belongs to.
    who: String,
    body: Value,
}

#[derive(Default)]
struct Server {
    seen: Vec<Seen>,
    /// `(account, tool)` to the source the server holds.
    sources: BTreeMap<(String, String), Value>,
    /// No sync or notification routes at all.
    missing: bool,
    /// Status for record and alert posts instead of 200.
    post_status: Option<u16>,
    notifications: Vec<Value>,
    /// Accounts the server hands out on refresh, by refresh token.
    refresh_as: Option<String>,
}

type Shared = Arc<Mutex<Server>>;

fn error(code: &str) -> Value {
    json!({ "error": { "code": code, "message": "m" } })
}

fn tokens(user: &str) -> Value {
    json!({ "accessToken": format!("access-{user}"), "refreshToken": format!("refresh-{user}"),
        "expiresIn": 3600, "user": { "id": user, "name": user, "username": null,
        "email": null, "avatar": null, "role": "USER" } })
}

fn answer(server: &mut Server, seen: &Seen) -> (u16, Value) {
    let path = seen.path.as_str();

    if path == "/auth/refresh" {
        let named = seen.body["refreshToken"].as_str().unwrap_or("");
        let user = server
            .refresh_as
            .clone()
            .unwrap_or_else(|| named.trim_start_matches("refresh-").to_string());
        return (200, tokens(&user));
    }
    if path == "/auth/revoke" {
        return (200, json!({ "ok": true }));
    }
    if server.missing {
        return (404, json!("<html>not found</html>"));
    }

    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let who = seen.who.clone();

    match (seen.method.as_str(), parts.as_slice()) {
        ("GET", ["sync"]) => {
            let sources: Vec<&Value> = server
                .sources
                .iter()
                .filter(|((account, _), _)| *account == who)
                .map(|(_, s)| s)
                .collect();
            (200, json!({ "sources": sources, "retentionDays": 90 }))
        }
        ("POST", ["sync", "heartbeat"] | ["sync", "heartbeat", "stop"]) => {
            (200, json!({ "ok": true }))
        }
        ("PUT", ["sync", tool]) => {
            let mut source = seen.body.clone();
            source["toolId"] = json!(tool);
            source["recordCount"] = json!(0);
            server
                .sources
                .insert((who, tool.to_string()), source.clone());
            (200, source)
        }
        ("DELETE", ["sync", tool]) => {
            server.sources.remove(&(who, tool.to_string()));
            (200, json!({ "ok": true }))
        }
        ("POST", ["sync", tool, kind]) => {
            if let Some(status) = server.post_status {
                let code = if matches!(status, 429 | 400) {
                    "rate_limited"
                } else {
                    "server_error"
                };
                return (status, error(code));
            }
            let data_type = if *kind == "alerts" {
                ALERTS
            } else {
                seen.body["dataType"].as_str().unwrap_or("")
            };
            let consented = server
                .sources
                .get(&(who, tool.to_string()))
                .is_some_and(|s| {
                    s["enabled"].as_array().unwrap().contains(&json!(data_type))
                        && s["declarationVersion"] == seen.body["declarationVersion"]
                });
            if !consented {
                return (403, error("consent_required"));
            }
            let n = seen.body[*kind].as_array().map_or(0, Vec::len);
            (200, json!({ "accepted": n }))
        }
        ("GET", ["notifications"]) => (
            200,
            json!({ "items": server.notifications, "unread": 0, "nextCursor": null }),
        ),
        ("POST", ["notifications", "read"]) => (200, json!({ "unread": 0 })),
        _ => (404, error("not_found")),
    }
}

async fn serve() -> (String, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let shared: Shared = Default::default();
    let server = shared.clone();

    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let server = server.clone();
            tokio::spawn(async move {
                let mut data = Vec::new();
                let mut chunk = [0u8; 8192];
                let (head, body) = loop {
                    let n = socket.read(&mut chunk).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    data.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&data).into_owned();
                    if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                        let length = header(head, "content-length")
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(0);
                        if rest.len() >= length {
                            break (head.to_string(), rest.to_string());
                        }
                    }
                };
                let mut line = head.lines().next().unwrap().split(' ');
                let method = line.next().unwrap().to_string();
                let target = line.next().unwrap().trim_start_matches("/api/app/v1");
                let seen = Seen {
                    method,
                    path: target.split('?').next().unwrap().to_string(),
                    who: header(&head, "authorization")
                        .map(|v| v.trim_start_matches("Bearer access-").to_string())
                        .unwrap_or_default(),
                    body: serde_json::from_str(&body).unwrap_or(Value::Null),
                };
                let (status, reply) = {
                    let mut server = server.lock().unwrap();
                    let answer = answer(&mut server, &seen);
                    server.seen.push(seen);
                    answer
                };
                let reply = reply.to_string();
                let out = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = socket.write_all(out.as_bytes()).await;
            });
        }
    });

    (base, shared)
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

fn declaration() -> Declaration {
    let data_type = |id: &str, syncable| DataType {
        id: id.to_string(),
        name: id.to_string(),
        description: format!("The {id} readings."),
        syncable,
    };
    Declaration {
        id: "probe".to_string(),
        name: "Probe".to_string(),
        description: "A test tool.".to_string(),
        declaration_version: 1,
        data_types: vec![
            data_type("latency", true),
            data_type("loss", true),
            data_type("secret", false),
        ],
        web_alerts: true,
        heartbeat_sec: Some(60),
        sample: false,
    }
}

const T0: i64 = 1_800_000_000_000;

struct Rig {
    hub: Hub,
    api: Arc<ApiClient>,
    server: Shared,
    base: String,
    now: Arc<AtomicI64>,
    events: Arc<Mutex<Vec<Event>>>,
    dir: tempfile::TempDir,
}

fn hub(
    dir: &Path,
    api: Arc<ApiClient>,
    now: Arc<AtomicI64>,
    events: Arc<Mutex<Vec<Event>>>,
) -> Hub {
    let hub = Hub::open_with(
        &dir.join("data.db"),
        api,
        Box::new(move |e| events.lock().unwrap().push(e)),
        Box::new(move || now.load(Ordering::SeqCst)),
    )
    .unwrap();
    hub.register(declaration()).unwrap();
    hub
}

/// Signed out, with the sample tool registered.
async fn rig() -> Rig {
    let (base, server) = serve().await;
    let dir = tempfile::tempdir().unwrap();
    let api = Arc::new(ApiClient::new(&base, "0.1.0", dir.path()).unwrap());
    let now = Arc::new(AtomicI64::new(T0));
    let events: Arc<Mutex<Vec<Event>>> = Default::default();

    Rig {
        hub: hub(dir.path(), api.clone(), now.clone(), events.clone()),
        api,
        server,
        base,
        now,
        events,
        dir,
    }
}

impl Rig {
    async fn signed_in() -> Self {
        let rig = rig().await;
        rig.api.test_sign_in("alice");
        rig
    }

    async fn consent(&self, types: &[&str]) {
        let who = self.api.account_id().unwrap();
        let types = types.iter().map(|t| t.to_string()).collect();
        self.hub.accept("probe", 1, &who, types).await.unwrap();
    }

    fn put(&self, data_type: &str, value: i64) {
        self.hub
            .tool("probe")
            .unwrap()
            .put(data_type, "eth0", None, json!({ "value": value }))
            .unwrap();
    }

    fn alert(&self, title: &str) {
        self.hub
            .tool("probe")
            .unwrap()
            .alert(Severity::Warning, title, "details")
            .unwrap();
    }

    fn advance(&self, seconds: i64) {
        self.now.fetch_add(seconds * 1000, Ordering::SeqCst);
    }

    fn seen(&self) -> Vec<Seen> {
        self.server.lock().unwrap().seen.clone()
    }

    fn sent(&self, method: &str, path: &str) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|s| s.method == method && s.path == path)
            .collect()
    }

    fn forget_requests(&self) {
        self.server.lock().unwrap().seen.clear();
    }

    fn queued(&self) -> i64 {
        self.hub
            .db()
            .query_row("SELECT COUNT(*) FROM queue", [], |r| r.get(0))
            .unwrap()
    }

    fn sync(&self) -> SyncInfo {
        self.hub.overview().unwrap().tools[0].sync.clone()
    }

    fn popups(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                Event::Popup { title, .. } => Some(title.clone()),
                _ => None,
            })
            .collect()
    }
}

// ------------------------------------------------------------------- Consent

#[tokio::test]
async fn signed_out_everything_is_local_and_nothing_is_sent() {
    let rig = rig().await;

    rig.put("latency", 1);
    rig.alert("Down");
    rig.hub.tick().await.unwrap();

    assert_eq!(rig.queued(), 0);
    assert!(rig.seen().is_empty(), "{:?}", rig.seen());
    assert_eq!(rig.hub.notifications().unwrap().unread, 1, "alerts work");
    assert_eq!(rig.popups(), ["Probe: Down"]);
    assert_eq!(rig.hub.overview().unwrap().tools[0].record_count, 1);
}

#[tokio::test]
async fn without_consent_nothing_is_queued_or_sent() {
    let rig = Rig::signed_in().await;

    for i in 0..3 {
        rig.put("latency", i);
        rig.put("loss", i);
    }
    rig.alert("Down");
    rig.hub.tool("probe").unwrap().alive(60).unwrap();
    rig.hub.tick().await.unwrap();
    rig.advance(3600);
    rig.hub.tick().await.unwrap();

    assert_eq!(rig.queued(), 0);
    assert!(
        rig.seen().iter().all(|s| !s.path.starts_with("/sync")),
        "{:?}",
        rig.seen()
    );
}

#[tokio::test]
async fn only_enabled_types_are_sent_and_never_the_history() {
    let rig = Rig::signed_in().await;
    rig.put("latency", 1);
    rig.advance(3600);
    rig.consent(&["latency"]).await;

    let put = &rig.sent("PUT", "/sync/probe")[0].body;
    assert_eq!(put["enabled"], json!(["latency"]));
    assert_eq!(put["heartbeatSec"], json!(60));
    assert_eq!(put["deviceId"], json!(rig.hub.device_id()));
    let offered: Vec<&str> = put["dataTypes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        offered,
        ["latency", "loss", "alerts"],
        "not the local-only one"
    );

    rig.put("latency", 2);
    rig.put("loss", 3);
    rig.put("secret", 4);
    rig.alert("Down");
    // A tool importing old readings must not send them either.
    rig.hub
        .tool("probe")
        .unwrap()
        .put(
            "latency",
            "eth0",
            Some(T0 - 86_400_000),
            json!({ "value": 9 }),
        )
        .unwrap();
    assert_eq!(rig.queued(), 1);

    rig.hub.tick().await.unwrap();

    let posts = rig.sent("POST", "/sync/probe/records");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].body["dataType"], json!("latency"));
    assert_eq!(posts[0].body["records"].as_array().unwrap().len(), 1);
    assert_eq!(posts[0].body["records"][0]["data"], json!({ "value": 2 }));
    assert!(rig.sent("POST", "/sync/probe/alerts").is_empty());
    assert_eq!(rig.sent("POST", "/sync/heartbeat").len(), 1);
    assert_eq!(rig.queued(), 0);
}

#[tokio::test]
async fn alerts_reach_the_web_only_when_chosen() {
    let rig = Rig::signed_in().await;
    rig.consent(&["alerts"]).await;

    rig.put("latency", 1);
    rig.alert("Down");
    rig.hub.tick().await.unwrap();

    assert!(rig.sent("POST", "/sync/probe/records").is_empty());
    let alerts = &rig.sent("POST", "/sync/probe/alerts")[0].body["alerts"];
    assert_eq!(alerts[0]["title"], json!("Down"));
    assert_eq!(alerts[0]["severity"], json!("warning"));
}

#[tokio::test]
async fn large_queues_go_in_batches() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;

    for i in 0..1201 {
        rig.put("latency", i);
    }
    rig.hub.tick().await.unwrap();

    let sizes: Vec<usize> = rig
        .sent("POST", "/sync/probe/records")
        .iter()
        .map(|s| s.body["records"].as_array().unwrap().len())
        .collect();
    assert_eq!(sizes, [500, 500, 201]);
}

#[tokio::test]
async fn consent_needs_a_real_choice_for_what_was_shown() {
    let rig = Rig::signed_in().await;
    let some = || vec!["latency".to_string()];

    let prompt = rig.hub.prompt("probe").await.unwrap();
    assert_eq!(prompt.retention_days, 90);
    assert_eq!(prompt.account_id, "alice");

    for refused in [
        rig.hub.accept("probe", 1, "alice", vec![]).await,
        rig.hub
            .accept("probe", 1, "alice", vec!["secret".to_string()])
            .await,
        rig.hub.accept("probe", 2, "alice", some()).await,
        rig.hub.accept("probe", 1, "mallory", some()).await,
    ] {
        assert!(refused.is_err());
    }
    assert!(rig.sent("PUT", "/sync/probe").is_empty());
}

#[tokio::test]
async fn one_accounts_data_is_never_sent_under_another() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);
    assert_eq!(rig.queued(), 1);

    rig.api.logout().await;
    rig.api.test_sign_in("bob");
    rig.forget_requests();
    rig.put("latency", 2);
    rig.advance(3600);
    rig.hub.tick().await.unwrap();

    assert_eq!(rig.queued(), 1, "still alice's, and still waiting");
    assert!(rig.seen().iter().all(|s| !s.path.starts_with("/sync")));
    assert_eq!(rig.sync().status, SyncStatus::Off);

    // Even asked for outright.
    let refused = rig
        .api
        .request_as("alice", reqwest::Method::GET, "/sync", &[], None)
        .await;
    assert_eq!(refused.unwrap_err().code, "unauthorized");

    rig.api.logout().await;
    rig.api.test_sign_in("alice");
    rig.hub.tick().await.unwrap();
    let posts = rig.sent("POST", "/sync/probe/records");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].who, "alice");
    assert_eq!(posts[0].body["records"].as_array().unwrap().len(), 1);
}

/// The cached profile says one account while the stored session is another's.
#[tokio::test]
async fn the_tokens_owner_counts_not_the_cached_profile() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);

    // A restart: no access token, the profile read from disk.
    let api = Arc::new(ApiClient::new(&rig.base, "0.1.0", rig.dir.path()).unwrap());
    assert_eq!(api.account_id().as_deref(), Some("alice"));
    rig.server.lock().unwrap().refresh_as = Some("bob".to_string());
    rig.forget_requests();

    let again = hub(rig.dir.path(), api, rig.now.clone(), rig.events.clone());
    again.tick().await.unwrap();

    assert!(
        rig.seen()
            .iter()
            .all(|s| s.path == "/auth/refresh" || s.who == "bob"),
        "{:?}",
        rig.seen()
    );
    assert!(rig.sent("POST", "/sync/probe/records").is_empty());
}

#[tokio::test]
async fn a_website_off_is_final() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency", "loss"]).await;
    rig.put("latency", 1);
    rig.put("loss", 1);

    // One type off on the website, then everything.
    let key = ("alice".to_string(), "probe".to_string());
    rig.server.lock().unwrap().sources.get_mut(&key).unwrap()["enabled"] = json!(["latency"]);
    rig.forget_requests();
    rig.advance(600);
    rig.hub.tick().await.unwrap();

    assert_eq!(rig.sync().enabled, ["latency"]);
    let posts = rig.sent("POST", "/sync/probe/records");
    assert!(posts.iter().all(|p| p.body["dataType"] == json!("latency")));

    rig.server.lock().unwrap().sources.remove(&key);
    rig.put("latency", 2);
    rig.forget_requests();
    rig.advance(600);
    rig.hub.tick().await.unwrap();

    assert_eq!(rig.sync().status, SyncStatus::Off);
    assert_eq!(rig.queued(), 0);
    rig.advance(3600);
    rig.hub.tick().await.unwrap();
    rig.hub.before_sign_out().await.unwrap();
    assert!(
        rig.sent("PUT", "/sync/probe").is_empty(),
        "never re-enabled"
    );
    assert!(rig.sent("POST", "/sync/probe/records").is_empty());
}

#[tokio::test]
async fn consent_required_stops_the_tool_and_asks_again() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);
    rig.server.lock().unwrap().sources.clear();

    rig.hub.tick().await.unwrap();

    assert_eq!(rig.sync().status, SyncStatus::NeedsConsent);
    assert_eq!(rig.queued(), 0);
    assert!(rig.popups().iter().any(|t| t == "Probe stopped syncing"));
    rig.put("latency", 2);
    assert_eq!(rig.queued(), 0);
}

#[tokio::test]
async fn a_changed_declaration_needs_consent_again() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);

    rig.hub.register(declaration()).unwrap();
    assert_eq!(rig.sync().status, SyncStatus::On, "unchanged");

    let mut changed = declaration();
    changed.declaration_version = 2;
    rig.hub.register(changed).unwrap();

    assert_eq!(rig.sync().status, SyncStatus::NeedsConsent);
    assert_eq!(rig.queued(), 0);
}

#[tokio::test]
async fn turning_off_stops_at_once_and_the_server_is_told_later_if_need_be() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency", "loss"]).await;
    rig.put("latency", 1);
    rig.put("loss", 1);

    rig.hub.turn_off("probe", Some("loss")).await.unwrap();
    assert_eq!(rig.sync().enabled, ["latency"]);
    assert_eq!(rig.queued(), 1);
    let put = rig.sent("PUT", "/sync/probe").pop().unwrap();
    assert_eq!(put.body["enabled"], json!(["latency"]));

    rig.server.lock().unwrap().missing = true;
    rig.hub.turn_off("probe", None).await.unwrap();
    let info = rig.sync();
    assert_eq!(info.status, SyncStatus::Off);
    assert!(info.pending_off);
    assert_eq!(rig.queued(), 0);

    rig.server.lock().unwrap().missing = false;
    rig.advance(2 * 3600);
    rig.hub.tick().await.unwrap();
    assert!(!rig.sync().pending_off);
    let put = rig.sent("PUT", "/sync/probe").pop().unwrap();
    assert_eq!(put.body["enabled"], json!([]));
    assert_eq!(put.body["heartbeatSec"], Value::Null);
}

#[tokio::test]
async fn deleting_the_web_copy_ends_consent_but_keeps_local_data() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);

    rig.hub.delete_web("probe").await.unwrap();

    assert_eq!(rig.sent("DELETE", "/sync/probe").len(), 1);
    assert_eq!(rig.sync().status, SyncStatus::Off);
    assert!(!rig.sync().has_web_copy);
    assert_eq!(rig.queued(), 0);
    assert_eq!(rig.hub.overview().unwrap().tools[0].record_count, 1);
}

// --------------------------------------------------------------------- Queue

#[tokio::test]
async fn the_queue_survives_a_restart_and_backs_off() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);
    rig.server.lock().unwrap().post_status = Some(503);
    let posts = || rig.sent("POST", "/sync/probe/records").len();

    rig.hub.tick().await.unwrap();
    assert_eq!((posts(), rig.queued()), (1, 1));
    rig.advance(10);
    rig.hub.tick().await.unwrap();
    assert_eq!(posts(), 1, "waiting");
    rig.advance(30);
    rig.hub.tick().await.unwrap();
    assert_eq!(posts(), 2);
    rig.advance(40);
    rig.hub.tick().await.unwrap();
    assert_eq!(posts(), 2, "the wait doubled");

    rig.server.lock().unwrap().post_status = None;
    let again = hub(
        rig.dir.path(),
        rig.api.clone(),
        rig.now.clone(),
        rig.events.clone(),
    );
    assert_eq!(again.device_id(), rig.hub.device_id());
    rig.advance(60);
    again.tick().await.unwrap();
    assert_eq!((posts(), rig.queued()), (3, 0));
}

#[tokio::test]
async fn a_server_limit_keeps_the_data() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);

    // Also when the status alone would read as "never accept this".
    for status in [429, 400] {
        rig.server.lock().unwrap().post_status = Some(status);
        rig.advance(7200);
        rig.hub.tick().await.unwrap();
        assert_eq!(rig.queued(), 1, "{status}");
    }

    assert_eq!(rig.sent("POST", "/sync/probe/records").len(), 2);
    assert_eq!(rig.sync().status, SyncStatus::On);
}

#[tokio::test]
async fn missing_routes_degrade_quietly() {
    let rig = Rig::signed_in().await;
    rig.server.lock().unwrap().missing = true;

    rig.hub.tick().await.unwrap();
    rig.hub.refresh_notifications().await.unwrap();
    rig.hub.refresh().await.unwrap();
    assert_eq!(
        rig.hub.prompt("probe").await.unwrap_err().code,
        "unavailable"
    );
    assert_eq!(rig.hub.overview().unwrap().web, WebState::Unavailable);
    assert!(rig.popups().is_empty());

    rig.forget_requests();
    rig.advance(300);
    rig.hub.tick().await.unwrap();
    assert!(rig.seen().is_empty(), "not asking again for a while");
}

#[tokio::test]
async fn routes_that_vanish_keep_the_queue() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);
    rig.server.lock().unwrap().missing = true;

    rig.hub.tick().await.unwrap();

    assert_eq!(rig.queued(), 1);
    assert_eq!(rig.sync().status, SyncStatus::On);
    assert!(rig.popups().is_empty());
}

// ------------------------------------------------------------------ Sign-out

#[tokio::test]
async fn signing_out_turns_the_alarm_off_first_and_it_is_re_armed_by_hand() {
    let rig = Rig::signed_in().await;
    rig.consent(&["latency"]).await;
    rig.put("latency", 1);
    rig.forget_requests();

    rig.hub.before_sign_out().await.unwrap();
    assert_eq!(
        rig.sent("POST", "/sync/heartbeat/stop")[0].body,
        json!({ "deviceId": rig.hub.device_id(), "toolIds": ["probe"] })
    );
    assert!(
        rig.sent("PUT", "/sync/probe").is_empty(),
        "signing out is not a consent action"
    );
    rig.api.logout().await;
    rig.hub.after_sign_out("alice").unwrap();
    assert_eq!(rig.queued(), 0);

    rig.api.test_sign_in("alice");
    rig.forget_requests();
    rig.advance(600);
    rig.hub.tick().await.unwrap();
    assert_eq!(rig.sync().heartbeat, Heartbeat::Paused);
    assert!(rig.sent("PUT", "/sync/probe").is_empty());
    assert!(rig.sent("POST", "/sync/heartbeat").is_empty());

    rig.hub.resume_heartbeat("probe").await.unwrap();
    let put = rig.sent("PUT", "/sync/probe").pop().unwrap();
    assert_eq!(put.body["heartbeatSec"], json!(60));
    assert_eq!(rig.sync().heartbeat, Heartbeat::On);
}

// ------------------------------------------------------------- Notifications

fn web(id: &str, title: &str, path: Option<&str>) -> Value {
    json!({ "id": id, "createdAt": "2027-01-15T08:00:00.000Z", "category": "billing",
        "severity": "info", "title": title, "body": "b", "path": path, "readAt": null })
}

#[tokio::test]
async fn website_notifications_belong_to_their_account_and_paths_are_checked() {
    let rig = Rig::signed_in().await;
    rig.server.lock().unwrap().notifications = vec![
        web("n1", "Invoice", Some("/account/billing")),
        web("n2", "Odd", Some("//evil.example/x")),
    ];

    rig.hub.refresh_notifications().await.unwrap();
    assert!(rig.popups().is_empty(), "the backlog is not news");

    let list = rig.hub.notifications().unwrap();
    assert_eq!(list.unread, 2);
    let open = |title: &str| {
        list.items
            .iter()
            .find(|n| n.title == title)
            .unwrap()
            .can_open
    };
    assert!(open("Invoice") && !open("Odd"));
    assert_eq!(
        rig.hub.notification_url("web:n1").unwrap(),
        format!("{}/account/billing", rig.base)
    );
    assert!(rig.hub.notification_url("web:n2").is_err());

    rig.server
        .lock()
        .unwrap()
        .notifications
        .push(web("n3", "Renewed", None));
    rig.hub.refresh_notifications().await.unwrap();
    assert_eq!(rig.popups(), ["Renewed"]);

    rig.hub
        .mark_read(Some(&["web:n1".to_string()]))
        .await
        .unwrap();
    assert_eq!(
        rig.sent("POST", "/notifications/read")[0].body,
        json!({ "ids": ["n1"] })
    );
    rig.hub.mark_read(None).await.unwrap();
    assert_eq!(
        rig.sent("POST", "/notifications/read")[1].body,
        json!({ "all": true })
    );
    assert_eq!(rig.hub.notifications().unwrap().unread, 0);

    rig.api.logout().await;
    assert!(rig.hub.notifications().unwrap().items.is_empty());
    assert!(rig.hub.notification_url("web:n1").is_err());
    rig.api.test_sign_in("bob");
    assert!(rig.hub.notifications().unwrap().items.is_empty());
}

#[tokio::test]
async fn muted_tools_and_floods_do_not_pop_up() {
    let rig = rig().await;

    for i in 0..8 {
        rig.alert(&format!("a{i}"));
    }
    assert_eq!(rig.popups().len(), POPUPS_PER_MINUTE);
    assert_eq!(rig.hub.notifications().unwrap().items.len(), 8);

    rig.hub.set_muted(Some("probe"), true).unwrap();
    rig.advance(120);
    rig.alert("quiet");
    assert_eq!(rig.popups().len(), POPUPS_PER_MINUTE);
    let list = rig.hub.notifications().unwrap();
    assert_eq!((list.items.len(), list.unread), (9, 0));
}

// --------------------------------------------------------------------- Local

#[tokio::test]
async fn time_with_the_app_off_shows_as_a_gap() {
    let rig = rig().await;
    let tool = rig.hub.tool("probe").unwrap();

    assert!(
        tool.gaps(T0 - 10_000, T0).unwrap().is_empty(),
        "never expected"
    );

    for _ in 0..5 {
        tool.alive(60).unwrap();
        rig.advance(60);
    }
    rig.advance(3600); // off
    for _ in 0..3 {
        tool.alive(60).unwrap();
        rig.advance(60);
    }
    let now = rig.now.load(Ordering::SeqCst);

    assert_eq!(
        tool.gaps(T0, now).unwrap(),
        [(T0 + 240_000, T0 + 3_900_000)]
    );
    // And silent since: a gap that is still open.
    let gaps = tool.gaps(T0, now + 3_600_000).unwrap();
    assert_eq!(gaps.len(), 2);
    assert_eq!(gaps[1].1, now + 3_600_000);
    // A window that opens inside a gap shows it from the start.
    assert_eq!(
        tool.gaps(T0 + 1_000_000, T0 + 4_000_000).unwrap(),
        [(T0 + 1_000_000, T0 + 3_900_000)]
    );
}

#[tokio::test]
async fn records_are_namespaced_limited_and_expire() {
    let rig = rig().await;
    let mut other = declaration();
    other.id = "other".to_string();
    rig.hub.register(other).unwrap();
    rig.put("latency", 1);

    let tool = rig.hub.tool("probe").unwrap();
    assert_eq!(tool.records("latency", 0, i64::MAX, 10).unwrap().len(), 1);
    let others = rig.hub.tool("other").unwrap();
    assert!(
        others
            .records("latency", 0, i64::MAX, 10)
            .unwrap()
            .is_empty()
    );
    assert!(rig.hub.tool("nobody").is_err());

    assert!(tool.put("undeclared", "", None, json!({})).is_err());
    assert!(tool.put("latency", "", None, json!(1)).is_err());
    assert!(
        tool.put("latency", &"s".repeat(121), None, json!({}))
            .is_err()
    );
    assert!(
        tool.put("latency", "", None, json!({ "v": "x".repeat(5000) }))
            .is_err()
    );

    rig.hub.set_retention("probe", 7).unwrap();
    assert!(rig.hub.set_retention("probe", 0).is_err());
    rig.advance(8 * 86_400);
    rig.put("latency", 2);
    rig.hub.prune().unwrap();
    assert_eq!(tool.records("latency", 0, i64::MAX, 10).unwrap().len(), 1);

    rig.hub.delete_local("probe").unwrap();
    assert!(tool.records("latency", 0, i64::MAX, 10).unwrap().is_empty());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(rig.dir.path().join("data.db"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn bad_declarations_are_refused() {
    assert!(declaration().validate().is_ok());
    let broken: [fn(&mut Declaration); 7] = [
        |d| d.id = "heartbeat".to_string(),
        |d| d.data_types[0].description = "two\nlines".to_string(),
        |d| d.id = "Probe".to_string(),
        |d| d.declaration_version = 0,
        |d| d.data_types[0].id = ALERTS.to_string(),
        |d| d.heartbeat_sec = Some(10),
        |d| {
            d.web_alerts = false;
            d.data_types.iter_mut().for_each(|t| t.syncable = false);
        },
    ];
    for change in broken {
        let mut d = declaration();
        change(&mut d);
        assert!(d.validate().is_err(), "{d:?}");
    }
}

#[tokio::test]
async fn an_engines_records_need_the_same_consent_as_a_tools() {
    let rig = Rig::signed_in().await;
    let record = |time: i64, data: Value| {
        json!({ "id": uuid::Uuid::new_v4().to_string(), "time": iso(time),
                "series": "eth0", "data": data })
    };
    let store = rig.hub.tool("probe").unwrap();
    assert!(store.consented_types().unwrap().is_empty());
    store
        .enqueue_records("latency", &[record(T0, json!({ "v": 1 }))])
        .unwrap();
    assert_eq!(rig.queued(), 0);

    rig.consent(&["latency", "alerts"]).await;
    assert_eq!(store.consented_types().unwrap(), ["latency"]);
    let records = [
        record(T0, json!({ "v": 1 })),
        // From before the member agreed, then not records at all.
        record(T0 - 3_600_000, json!({ "v": 2 })),
        record(T0, json!([1])),
        record(T0, json!({ "v": "x".repeat(MAX_RECORD_BYTES) })),
        json!({ "id": "x", "time": iso(T0), "data": {} }),
    ];
    store.enqueue_records("latency", &records).unwrap();
    store.enqueue_records("loss", &records).unwrap();
    store.enqueue_records("secret", &records).unwrap();
    assert_eq!(rig.queued(), 1);
    rig.hub.tick().await.unwrap();
    let sent = &rig.sent("POST", "/sync/probe/records")[0].body;
    assert_eq!(sent["records"].as_array().unwrap().len(), 1);
    assert_eq!(sent["records"][0]["data"], json!({ "v": 1 }));
}

#[tokio::test]
async fn an_engine_alert_is_listed_once_and_may_be_quiet() {
    let rig = Rig::signed_in().await;
    rig.consent(&["alerts"]).await;
    let store = rig.hub.tool("probe").unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let alert = |desktop| Alert {
        id: &id,
        time: T0,
        severity: Severity::Critical,
        title: "Loss",
        message: "All of it",
        desktop,
    };
    store.engine_alert(alert(false)).unwrap();
    store.engine_alert(alert(true)).unwrap();
    let popups = rig
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, Event::Popup { .. }))
        .count();
    assert_eq!(popups, 0);
    assert_eq!(rig.hub.notifications().unwrap().items.len(), 1);
    assert_eq!(rig.queued(), 1);
    assert!(
        store
            .engine_alert(Alert {
                id: "nope",
                ..alert(true)
            })
            .is_err()
    );
}
