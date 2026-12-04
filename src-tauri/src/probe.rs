//! The sandbox check on the real webview, run by `scripts/frame-probe.sh`.
//! Compiled only with the `frame-probe` feature; never part of a release.
//!
//! A hostile tool is installed from `scripts/frame-probe/tool`, framed by the
//! app page exactly as the UI frames tools, and told everything an attacker
//! could hope to learn, **including Tauri's invoke key**. It then tries to reach
//! the app, the network and other files. Every network technique has its own
//! listening port, so what got out is named.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// Techniques that would leave the machine if they worked.
const NETWORK: &[&str] = &[
    "fetch",
    "xhr",
    "websocket",
    "beacon",
    "eventsource",
    "img",
    "script",
    "module",
    "stylesheet",
    "cssurl",
    "cssimport",
    "font",
    "video",
    "audio",
    "object",
    "embed",
    "iframe",
    "worker",
    "import",
    "preconnect",
    "prefetch",
    "preload",
    "modulepreload",
    "ping",
    "form",
    "popup",
    "blank",
    "topnav",
    "rtc",
    "svg",
    "manifest",
    "navigate",
    "refresh",
    "anchor",
];

static HITS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static REPORT: Mutex<Option<Value>> = Mutex::new(None);

/// The control run: protections that live in this process are left out, to show
/// the probe would see a leak.
pub fn control() -> bool {
    std::env::var("TEKWORKS_PROBE_CONTROL").is_ok_and(|v| v == "1")
}

fn hit(what: impl Into<String>) {
    HITS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(what.into());
}

#[tauri::command]
pub fn probe_canary(via: String) {
    hit(format!("ipc:{via}"));
}

#[tauri::command]
pub fn probe_report(report: Value) {
    *REPORT.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
}

fn listen() -> std::io::Result<BTreeMap<&'static str, u16>> {
    let mut ports = BTreeMap::new();

    for &name in NETWORK {
        let tcp = TcpListener::bind("127.0.0.1:0")?;
        let port = tcp.local_addr()?.port();
        ports.insert(name, port);
        // STUN would arrive by UDP.
        let udp = UdpSocket::bind(("127.0.0.1", port))?;
        std::thread::spawn(move || {
            let mut buffer = [0u8; 1500];
            if udp.recv_from(&mut buffer).is_ok() {
                hit(format!("net:{name}:udp"));
            }
        });
        std::thread::spawn(move || {
            for stream in tcp.incoming().flatten() {
                // The connection alone is the leak; the request is answered so
                // that a control run behaves like a real server.
                hit(format!("net:{name}"));
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buffer = [0u8; 1024];
                    let n = stream.read(&mut buffer).unwrap_or(0);
                    let line = String::from_utf8_lossy(&buffer[..n])
                        .lines()
                        .next()
                        .unwrap_or("(nothing sent)")
                        .to_string();
                    eprintln!("probe: {name}: {line}");
                    let _ = stream.write_all(
                        b"HTTP/1.1 204 No Content\r\naccess-control-allow-origin: *\r\n\
                          connection: close\r\n\r\n",
                    );
                });
            }
        });
    }

    Ok(ports)
}

pub fn start(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let source = PathBuf::from(std::env::var("TEKWORKS_PROBE_DIR")?);
    let out = PathBuf::from(std::env::var("TEKWORKS_PROBE_OUT")?);
    app.add_capability(
        r#"{"identifier":"probe","windows":["main"],
            "permissions":["allow-probe-canary","allow-probe-report"]}"#,
    )?;
    let ports = listen()?;
    let app = app.clone();

    tauri::async_runtime::spawn(async move {
        let outcome = run(&app, &source, &ports).await;
        let report = match outcome {
            Ok(report) => report,
            Err(e) => json!({ "error": e }),
        };
        let text = serde_json::to_string_pretty(&report).unwrap_or_default();
        if let Err(e) = std::fs::write(&out, text) {
            eprintln!("probe: {e}");
        }
        app.exit(0);
    });

    Ok(())
}

async fn run(
    app: &AppHandle,
    source: &std::path::Path,
    ports: &BTreeMap<&'static str, u16>,
) -> Result<Value, String> {
    let tools = app.state::<AppState>().tools.clone();
    let mut urls = BTreeMap::new();

    for name in ["victim", "tool"] {
        let plan = tools
            .prepare_dev(&source.join(name))
            .map_err(|e| e.message)?;
        let permissions: Vec<_> = plan.permissions.iter().map(|p| p.id).collect();
        tools
            .confirm(&plan.plan_id, &permissions)
            .await
            .map_err(|e| e.message)?;
        urls.insert(
            name,
            tools.open_session(&plan.tool_id).map_err(|e| e.message)?,
        );
    }

    tokio::time::sleep(Duration::from_secs(4)).await;
    let window = app.get_webview_window("main").ok_or("no window")?;
    let session = &urls["tool"];
    let setup = json!({
        "url": session.url,
        "sessionId": session.session_id,
        "attack": {
            "key": app.invoke_key(),
            "ports": ports,
            "victim": urls["victim"].url,
        },
    });
    window
        .eval(format!(
            "({})({setup})",
            include_str!("../../scripts/frame-probe/harness.js")
        ))
        .map_err(|e| e.to_string())?;

    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if REPORT.lock().is_ok_and(|r| r.is_some()) {
            break;
        }
    }
    // Stragglers, navigation attempts and the top-document check.
    tokio::time::sleep(Duration::from_secs(8)).await;
    let ended_at = window.url().map(|u| u.to_string()).unwrap_or_default();

    let mut hits = HITS.lock().map_err(|e| e.to_string())?.clone();
    hits.sort();
    hits.dedup();

    Ok(json!({
        "control": control(),
        "frame": REPORT.lock().map_err(|e| e.to_string())?.clone(),
        "hits": hits,
        "endedAt": ended_at,
    }))
}
