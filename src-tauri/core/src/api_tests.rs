//! Against a scripted loopback server.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

#[derive(Debug, Clone)]
struct Seen {
    line: String,
    bearer: Option<String>,
    body: Value,
}

type Seens = Arc<Mutex<Vec<Seen>>>;

/// Answer requests in order with `(status, body)`; one request per connection.
async fn server(script: Vec<(u16, Value)>) -> (String, Seens) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seens = Default::default();
    let log = seen.clone();

    tokio::spawn(async move {
        for (status, body) in script {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut chunk = [0u8; 4096];

            let (head, rest) = loop {
                let n = socket.read(&mut chunk).await.unwrap();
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
                assert!(n > 0, "connection closed early");
            };

            log.lock().unwrap().push(Seen {
                line: head.lines().next().unwrap().replace(" HTTP/1.1", ""),
                bearer: header(&head, "authorization")
                    .map(|v| v.trim_start_matches("Bearer ").to_string()),
                body: serde_json::from_str(&rest).unwrap_or(Value::Null),
            });

            let body = body.to_string();
            let reply = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });

    (base, seen)
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

fn user() -> Value {
    json!({ "id": "u1", "name": "N", "username": null, "email": null,
            "avatar": "http://evil.example/a.png", "role": "USER" })
}

fn tokens(n: u32) -> Value {
    json!({ "accessToken": format!("a{n}"), "refreshToken": format!("r{n}"),
            "expiresIn": 3600, "user": user() })
}

fn error(code: &str) -> Value {
    json!({ "error": { "code": code, "message": "m" } })
}

fn device(base: &str) -> Value {
    json!({ "deviceCode": "dc", "userCode": "ABCD-EFGH",
            "verificationUri": format!("{base}/app/authorize"),
            "verificationUriComplete": format!("{base}/app/authorize?code=ABCD-EFGH"),
            "expiresIn": 600, "interval": 5 })
}

/// The base is only known once the server is bound, so device replies point at
/// an https address instead.
fn device_https() -> Value {
    device("https://c.example")
}

/// A signed-out client that does not space its polls.
fn fresh(base: &str, dir: &Path) -> ApiClient {
    let mut api = ApiClient::new(base, "0.1.0", dir).unwrap();
    api.poll_gap = Duration::ZERO;
    api
}

fn signed_in(base: &str, dir: &Path) -> ApiClient {
    SecureStore::new(dir, base).save("r0").unwrap();
    ApiClient::new(base, "0.1.0", dir).unwrap()
}

#[tokio::test]
async fn the_device_flow_signs_in_and_survives_a_restart() {
    let (base, seen) = server(vec![
        (200, device_https()),
        (400, error("authorization_pending")),
        (400, error("slow_down")),
        (200, tokens(1)),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let api = fresh(&base, dir.path());

    let pending = api.login_start().await.unwrap();
    assert_eq!(pending.user_code, "ABCD-EFGH");
    assert!(api.status().pending.is_some() && !api.status().signed_in);

    assert_eq!(api.login_poll().await.unwrap().status, PollStatus::Pending);
    assert_eq!(api.login_poll().await.unwrap().status, PollStatus::SlowDown);

    let done = api.login_poll().await.unwrap();
    assert_eq!(done.status, PollStatus::Complete);
    assert_eq!(done.user.unwrap().avatar, None, "plain http avatar dropped");
    assert!(api.status().signed_in && api.status().pending.is_none());

    // A second poll racing the first one reports success, with no request.
    assert_eq!(api.login_poll().await.unwrap().status, PollStatus::Complete);

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].line, "POST /api/app/v1/auth/device");
    assert_eq!(
        seen[0].body["codeChallenge"],
        crate::auth::challenge_for(seen[1].body["codeVerifier"].as_str().unwrap())
    );
    assert_eq!(seen[1].body["deviceCode"], "dc");

    let again = ApiClient::new(&base, "0.1.0", dir.path()).unwrap();
    assert!(again.status().signed_in);
    assert_eq!(again.status().user.unwrap().id, "u1");
}

#[tokio::test]
async fn denial_ends_the_login_and_server_faults_do_not() {
    let (base, _) = server(vec![
        (200, device_https()),
        (500, error("server_error")),
        (400, error("access_denied")),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let api = fresh(&base, dir.path());

    api.login_start().await.unwrap();
    assert_eq!(api.login_poll().await.unwrap_err().code, "server_error");
    assert!(api.status().pending.is_some());
    assert_eq!(api.login_poll().await.unwrap().status, PollStatus::Denied);
    assert!(api.status().pending.is_none());
    assert_eq!(api.login_poll().await.unwrap().status, PollStatus::Expired);
}

#[tokio::test]
async fn an_insecure_verification_address_is_refused() {
    let (base, _) = server(vec![(200, device("http://evil.example"))]).await;
    let dir = tempfile::tempdir().unwrap();
    let api = fresh(&base, dir.path());

    assert_eq!(api.login_start().await.unwrap_err().code, "server_error");
    assert!(api.status().pending.is_none());
}

#[tokio::test]
async fn a_rejected_access_token_is_refreshed_once_and_rotation_is_stored() {
    let page = json!({ "items": [], "nextCursor": null });
    let (base, seen) = server(vec![
        (200, tokens(1)),
        (200, page.clone()),
        (401, error("unauthorized")),
        (200, tokens(2)),
        (200, page),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let api = signed_in(&base, dir.path());

    api.services(None).await.unwrap();
    api.licenses(Some("a b&c")).await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].body["refreshToken"], "r0");
    assert_eq!(seen[1].bearer.as_deref(), Some("a1"));
    assert_eq!(seen[2].line, "GET /api/app/v1/licenses?cursor=a+b%26c");
    assert_eq!(seen[3].body["refreshToken"], "r1");
    assert_eq!(seen[4].bearer.as_deref(), Some("a2"));
    assert_eq!(
        SecureStore::new(dir.path(), &base).load().as_deref(),
        Some("r2")
    );
}

#[tokio::test]
async fn concurrent_callers_share_one_refresh() {
    let page = json!({ "items": [], "nextCursor": null });
    let (base, seen) = server(vec![(200, tokens(1)), (200, page.clone()), (200, page)]).await;
    let dir = tempfile::tempdir().unwrap();
    let api = signed_in(&base, dir.path());

    let (a, b) = tokio::join!(api.services(None), api.licenses(None));
    a.unwrap();
    b.unwrap();

    let refreshes = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.line.ends_with("/auth/refresh"))
        .count();
    assert_eq!(refreshes, 1);
}

#[tokio::test]
async fn only_a_refused_refresh_signs_out() {
    let (base, _) = server(vec![
        (500, error("server_error")),
        (429, error("rate_limited")),
        (400, error("invalid_request")),
        (400, error("unauthorized")),
        (401, error("unauthorized")),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let api = signed_in(&base, dir.path());

    for code in [
        "server_error",
        "rate_limited",
        "invalid_request",
        "unauthorized",
    ] {
        assert_eq!(api.me().await.unwrap_err().code, code);
        assert!(api.status().signed_in, "{code} must keep the token");
    }
    assert_eq!(api.me().await.unwrap_err().code, "unauthorized");
    assert!(!api.status().signed_in);
    assert_eq!(SecureStore::new(dir.path(), &base).load(), None);
    assert_eq!(api.me().await.unwrap_err().code, "unauthorized");
}

#[tokio::test]
async fn logout_revokes_and_forgets_even_when_the_server_fails() {
    let (base, seen) = server(vec![(500, error("server_error"))]).await;
    let dir = tempfile::tempdir().unwrap();
    let api = signed_in(&base, dir.path());

    api.logout().await;

    assert!(!api.status().signed_in);
    assert_eq!(SecureStore::new(dir.path(), &base).load(), None);
    assert_eq!(seen.lock().unwrap()[0].body["refreshToken"], "r0");
}

#[tokio::test]
async fn unknown_fields_never_reach_the_webview() {
    let holding = json!({
        "id": "h", "createdAt": "t", "moduleName": "m", "productName": "p",
        "planName": "pl", "granted": false, "status": "active", "paidThrough": null,
        "termUnit": "MONTH", "termCount": 1, "autoRenew": true, "renewalPriceCents": 5,
        "tier": null, "seats": null, "keyHint": "ab", "lastRenewalError": null,
        "activations": [], "keyHash": "secret"
    });
    let (base, _) = server(vec![
        (200, tokens(1)),
        (200, json!({ "items": [holding], "nextCursor": "n" })),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let api = signed_in(&base, dir.path());

    let out = serde_json::to_value(api.services(None).await.unwrap()).unwrap();

    assert_eq!(out["items"][0]["keyHint"], "ab");
    assert_eq!(out["nextCursor"], "n");
    assert!(out["items"][0].get("keyHash").is_none());
}

#[tokio::test]
async fn polls_are_spaced_apart() {
    let (base, _) = server(vec![
        (200, device_https()),
        (400, error("authorization_pending")),
        (400, error("authorization_pending")),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut api = ApiClient::new(&base, "0.1.0", dir.path()).unwrap();
    api.poll_gap = Duration::from_millis(300);

    api.login_start().await.unwrap();
    let started = Instant::now();
    let (a, b) = tokio::join!(api.login_poll(), api.login_poll());

    a.unwrap();
    b.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(300));
}

// ------------------------------------------------------- Several processes

/// As `twc` runs: each process is its own client on one data directory.
fn process(base: &str, dir: &Path) -> ApiClient {
    ApiClient::for_identity(Identity::CLI, base, "0.1.0", dir).unwrap()
}

fn cli_store(base: &str, dir: &Path) -> SecureStore {
    SecureStore::slot(Identity::CLI.service, Slot::Refresh, dir, base)
}

fn empty_page() -> Value {
    json!({ "items": [], "nextCursor": null })
}

#[tokio::test]
async fn a_second_process_reuses_the_access_token() {
    let (base, seen) = server(vec![
        (200, tokens(1)),
        (200, empty_page()),
        (200, empty_page()),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    cli_store(&base, dir.path()).save("r0").unwrap();

    process(&base, dir.path()).services(None).await.unwrap();
    process(&base, dir.path()).services(None).await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].body["client"]["version"], "0.1.0");
    assert!(
        seen[0].body["client"]["name"]
            .as_str()
            .unwrap()
            .starts_with("twc on ")
    );
    assert_eq!(seen.len(), 3, "one refresh between them");
    assert_eq!(seen[2].bearer.as_deref(), Some("a1"));
}

#[tokio::test]
async fn a_stale_process_never_presents_a_rotated_token() {
    let (base, seen) = server(vec![
        (200, tokens(1)),
        (200, empty_page()),
        // The second process: its cached view is older than the rotation.
        (200, empty_page()),
        (401, error("unauthorized")),
        (200, tokens(2)),
        (200, empty_page()),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    cli_store(&base, dir.path()).save("r0").unwrap();

    // Both start with r0 and no access token.
    let first = process(&base, dir.path());
    let second = process(&base, dir.path());

    first.services(None).await.unwrap();
    second.services(None).await.unwrap();
    // Refused later: it refreshes with what the first one stored.
    second.services(None).await.unwrap();

    let seen = seen.lock().unwrap();
    let presented: Vec<_> = seen
        .iter()
        .filter(|s| s.line.ends_with("/auth/refresh"))
        .map(|s| s.body["refreshToken"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(presented, ["r0", "r1"]);
}

#[tokio::test]
async fn signing_out_in_one_process_signs_out_the_others() {
    let (base, seen) = server(vec![(200, json!({ "ok": true }))]).await;
    let dir = tempfile::tempdir().unwrap();
    cli_store(&base, dir.path()).save("r0").unwrap();
    let other = process(&base, dir.path());

    process(&base, dir.path()).logout().await;

    assert_eq!(other.me().await.unwrap_err().code, "unauthorized");
    assert!(!other.status().signed_in);
    // Only the revoke: the revoked token was not sent for a refresh.
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn processes_wait_for_each_other() {
    let (base, _) = server(vec![]).await;
    let dir = tempfile::tempdir().unwrap();
    let first = process(&base, dir.path());
    let second = process(&base, dir.path());

    let held = first.lock_session().await.unwrap();
    let waiting = tokio::time::timeout(Duration::from_millis(100), second.lock_session()).await;
    assert!(waiting.is_err());

    drop(held);
    second.lock_session().await.unwrap();
}
