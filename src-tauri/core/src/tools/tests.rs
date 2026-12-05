//! Hostile packages, signatures and downgrades, approval, permissions, the
//! address checks, monitors and the frame protocol, against a loopback
//! stand-in for the catalogue.

use std::io::{Cursor, Write};
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zip::write::SimpleFileOptions;

use super::engine::fake_system::FakeSystem;
use super::manifest::{MONITOR_TYPE, Manifest, Permission};
use super::net::{self, Class, Lookup, Resolver, SystemResolver};
use super::package::{self, ToolsKey};

#[cfg(unix)]
mod engines;
use super::*;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

// ------------------------------------------------------------------ Packages

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn manifest(id: &str, version: &str, permissions: &[&str]) -> Value {
    json!({
        "manifestVersion": 1, "id": id, "name": format!("Name of {id}"), "version": version,
        "summary": "A test tool.", "author": "Tests", "minAppVersion": "0.1.0",
        "entry": "ui/index.html", "category": null, "permissions": permissions,
        "data": { "declarationVersion": 1, "web": true,
                  "types": [{ "id": "reading", "name": "Readings", "description": "Numbers." }] },
        "extensionPoints": [{ "id": "summary-rows", "description": "Rows under the summary." }],
        "addon": null
    })
}

fn addon_manifest(id: &str, target: &str, permissions: &[&str]) -> Value {
    json!({
        "manifestVersion": 1, "id": id, "name": format!("Name of {id}"), "version": "1.0.0",
        "summary": "A test add-on.", "author": "Tests", "minAppVersion": "0.1.0",
        "permissions": permissions,
        "data": { "declarationVersion": 1, "types": [], "web": false },
        "addon": { "target": target, "targetVersions": { "min": "1.0.0", "below": "2.0.0" },
                   "entry": "ui/addon.js", "uses": ["summary-rows"] }
    })
}

fn pack(manifest: &Value) -> Vec<u8> {
    let text = manifest.to_string();
    let page: &[u8] = b"<!doctype html><head></head><body>hello</body>";
    let mut files: Vec<(&str, &[u8])> = vec![("tool.json", text.as_bytes())];
    if manifest["addon"].is_null() {
        files.push(("ui/index.html", page));
        files.push(("ui/app.js", b"1;"));
    } else {
        files.push(("ui/addon.js", b"2;"));
    }
    zip_of(&files)
}

fn refused(bytes: &[u8]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let into = dir.path().join("a/staged");
    std::fs::create_dir(dir.path().join("a")).unwrap();
    let error = package::unpack(bytes, &into).expect_err("should be refused");
    assert!(!into.exists(), "staging left behind");
    // Nothing was written anywhere else either.
    assert_eq!(std::fs::read_dir(dir.path().join("a")).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    error.message
}

fn with_extra(name: &str) -> Vec<u8> {
    let m = manifest("probe", "1.0.0", &[]).to_string();
    zip_of(&[
        ("tool.json", m.as_bytes()),
        ("ui/index.html", b"x"),
        (name, b"evil"),
    ])
}

#[test]
fn a_good_package_unpacks() {
    let dir = tempfile::tempdir().unwrap();
    let into = dir.path().join("staged");
    let (m, size) =
        package::unpack(&pack(&manifest("probe", "1.0.0", &["net.dns"])), &into).unwrap();

    assert_eq!(m.id, "probe");
    assert!(size > 0 && into.join("ui/index.html").is_file());
}

#[test]
fn hostile_paths_are_refused() {
    for name in [
        "../evil",
        "ui/../../evil",
        "ui/./x",
        "/etc/passwd",
        "//server/share",
        "C:/evil",
        "ui\\..\\evil",
        "ui/a\\b",
        "ui/file:stream",
        "ui/NUL",
        "ui/com1.txt",
        "ui/trailing.",
        "ui/trailing ",
        "ui//double",
        "ui/%2e%2e",
        "ui/bad\nname",
        "ui/caf\u{e9}",
        "outside-ui.sh",
        "UI/index2.html",
        "Tool.json",
        "ui/INDEX.html",
    ] {
        refused(&with_extra(name));
    }
}

#[test]
fn colliding_entries_are_refused() {
    let m = manifest("probe", "1.0.0", &[]).to_string();
    for pair in [
        ["ui/a.js", "ui/A.js"],
        ["ui/Dir/x", "ui/dir/y"],
        ["ui/a", "ui/a/b"],
        ["ui/a/b", "ui/A"],
    ] {
        refused(&zip_of(&[
            ("tool.json", m.as_bytes()),
            ("ui/index.html", b"x"),
            (pair[0], b"1"),
            (pair[1], b"2"),
        ]));
    }

    // The same name twice: written as two names, then patched to one, since
    // the writer will not do it.
    let mut bytes = zip_of(&[
        ("tool.json", m.as_bytes()),
        ("ui/index.html", b"x"),
        ("ui/aaaa", b"1"),
        ("ui/bbbb", b"2"),
    ]);
    while let Some(at) = bytes.windows(7).position(|w| w == b"ui/bbbb") {
        bytes[at..at + 7].copy_from_slice(b"ui/aaaa");
    }
    refused(&bytes);
}

#[test]
fn links_are_refused() {
    let m = manifest("probe", "1.0.0", &[]).to_string();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    zip.start_file("tool.json", options).unwrap();
    zip.write_all(m.as_bytes()).unwrap();
    zip.start_file("ui/index.html", options).unwrap();
    zip.add_symlink("ui/link", "/etc/passwd", options).unwrap();
    assert!(refused(&zip.finish().unwrap().into_inner()).contains("link"));
}

#[test]
fn oversized_packages_are_refused() {
    // A few KiB packed, past 60 MiB unpacked.
    let zeros = vec![0u8; 31 * 1024 * 1024];
    let m = manifest("probe", "1.0.0", &[]).to_string();
    let bomb = zip_of(&[
        ("tool.json", m.as_bytes()),
        ("ui/index.html", b"x"),
        ("ui/a.bin", &zeros),
        ("ui/b.bin", &zeros),
    ]);
    assert!(bomb.len() < 1024 * 1024);
    assert!(refused(&bomb).contains("60 MiB"));

    let names: Vec<String> = (0..2001).map(|i| format!("ui/{i}")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert!(refused(&zip_of(&files)).contains("2000"));

    let big = vec![b' '; 70 * 1024];
    refused(&zip_of(&[("tool.json", &big), ("ui/index.html", b"x")]));
    refused(&vec![0u8; package::MAX_PACKED as usize + 1]);
    refused(b"not a zip");
    refused(&zip_of(&[("ui/index.html", b"x")]));
    // The entry it names is not there.
    refused(&zip_of(&[("tool.json", m.as_bytes())]));
}

#[test]
fn manifests_are_checked() {
    let parse = |v: &Value| Manifest::parse(v.to_string().as_bytes());
    let good = manifest("probe", "1.0.0", &["net.http"]);
    assert!(parse(&good).is_ok());
    assert!(parse(&addon_manifest("extra", "probe", &[])).is_ok());

    for (pointer, value) in [
        ("/id", json!("heartbeat")),
        ("/id", json!("../x")),
        ("/version", json!("1.0")),
        ("/version", json!("1.0.0-beta")),
        ("/name", json!("a\u{202e}b")),
        ("/entry", json!("ui/../x.html")),
        ("/entry", json!("index.html")),
        ("/category", json!("")),
        ("/category", json!("Network")),
        ("/category", json!("network/")),
        ("/category", json!("a/b/c")),
        ("/category", json!("-network")),
        ("/category", json!("a".repeat(33))),
        ("/permissions", json!(["net.raw"])),
        ("/permissions", json!(["net.dns", "net.dns"])),
        ("/data/types/0/id", json!("alerts")),
        ("/data/types/0/id", json!(MONITOR_TYPE)),
        ("/data/declarationVersion", json!(0)),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(pointer).unwrap() = value.clone();
        assert!(parse(&bad).is_err(), "{pointer} = {value}");
    }
    let mut filed = good.clone();
    filed["category"] = json!("network/diagnostics");
    assert_eq!(
        parse(&filed).unwrap().category.as_deref(),
        Some("network/diagnostics")
    );
    assert_eq!(parse(&good).unwrap().category, None);
    let mut unknown = good.clone();
    unknown["postInstall"] = json!("sh");
    assert!(parse(&unknown).is_err());

    let mut with_data = addon_manifest("extra", "probe", &[]);
    with_data["data"]["web"] = json!(true);
    assert!(parse(&with_data).is_err());

    let m = parse(&manifest("probe", "1.0.0", &["monitors"])).unwrap();
    let declared = m.declaration().unwrap();
    assert!(declared.data_types.iter().any(|t| t.id == MONITOR_TYPE));
    assert_eq!(declared.heartbeat_sec, Some(300));
    declared.validate().unwrap();
}

// ------------------------------------------------------------------ Signatures

fn quick() -> Timing {
    Timing {
        delay: Duration::from_millis(20),
        max_delay: Duration::from_millis(80),
        attempts: 3,
        steady: Duration::from_secs(30),
        connect: Duration::from_secs(5),
        stop: Duration::from_secs(2),
    }
}

struct Signer {
    keys: minisign::KeyPair,
}

impl Signer {
    fn new() -> Self {
        Self {
            keys: minisign::KeyPair::generate_unencrypted_keypair().unwrap(),
        }
    }

    /// The forms `tauri signer` writes: base64 of the minisign files.
    fn public(&self) -> String {
        B64.encode(self.keys.pk.to_box().unwrap().to_string())
    }

    fn sign(&self, bytes: &[u8]) -> String {
        let signature =
            minisign::sign(None, &self.keys.sk, Cursor::new(bytes), None, None).unwrap();
        B64.encode(signature.to_string())
    }
}

#[test]
fn a_tauri_signature_verifies_and_nothing_else_does() {
    let key = ToolsKey::parse(include_str!("fixtures/throwaway.pub")).unwrap();
    let payload = include_bytes!("fixtures/payload.bin");
    let signature = include_str!("fixtures/payload.bin.sig");
    key.verify(payload, signature).unwrap();

    let mut tampered = payload.to_vec();
    tampered[0] ^= 1;
    assert_eq!(
        key.verify(&tampered, signature).unwrap_err().code,
        "bad_signature"
    );
    assert!(key.verify(payload, "").is_err());
    assert!(key.verify(payload, "bm90IGEgc2lnbmF0dXJl").is_err());

    let other = Signer::new();
    assert!(key.verify(payload, &other.sign(payload)).is_err());
    let theirs = ToolsKey::parse(&other.public()).unwrap();
    theirs.verify(payload, &other.sign(payload)).unwrap();
    assert!(theirs.verify(payload, signature).is_err());
}

#[test]
fn the_committed_tools_key_is_usable_and_is_not_the_updaters() {
    let tools = include_str!("../../../tools.pub");
    assert!(ToolsKey::parse(tools).is_some());
    assert_ne!(tools.trim(), include_str!("../../../updater.pub").trim());
}

// ------------------------------------------------------------------ Stand-in catalogue

#[derive(Clone)]
struct Release {
    version: String,
    min_app: String,
    bytes: Vec<u8>,
    signature: String,
}

#[derive(Default)]
struct Store {
    /// Newest last.
    tools: std::collections::BTreeMap<String, Vec<Release>>,
    premium: bool,
    entitled: bool,
    downloads: usize,
    /// The catalogue cannot be reached.
    down: bool,
    /// `withdrawnVersions` of every tool; left out while empty.
    withdrawn: Vec<String>,
}

type Shared = Arc<Mutex<Store>>;

fn version_json(r: &Release) -> Value {
    json!({ "version": r.version, "minAppVersion": r.min_app, "permissions": [],
            "size": r.bytes.len(), "sha256": Sha256::digest(&r.bytes).iter()
                .map(|b| format!("{b:02x}")).collect::<String>(),
            "signature": r.signature, "releasedAt": "2026-01-01T00:00:00Z", "notes": "" })
}

fn route(store: &mut Store, path: &str) -> (u16, Vec<u8>) {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let missing = (
        404,
        json!({ "error": { "code": "not_found", "message": "m" } })
            .to_string()
            .into_bytes(),
    );
    if store.down {
        return (503, Vec::new());
    }
    match parts.as_slice() {
        ["tools", id] => match store.tools.get(*id) {
            Some(releases) => {
                let versions: Vec<Value> = releases.iter().rev().map(version_json).collect();
                let mut body = json!({ "id": id, "name": id, "summary": "s", "author": "a",
                    "access": if store.premium { "premium" } else { "free" },
                    "entitled": store.entitled || !store.premium, "addonFor": null,
                    "iconUrl": "javascript:alert(1)", "repoUrl": "http://plain.example",
                    "latest": versions[0], "versions": versions, "description": "d" });
                if !store.withdrawn.is_empty() {
                    body["withdrawnVersions"] = json!(store.withdrawn);
                }
                (200, body.to_string().into_bytes())
            }
            None => missing,
        },
        ["tools", id, "versions", version, "download"] => {
            store.downloads += 1;
            store
                .tools
                .get(*id)
                .and_then(|r| r.iter().find(|r| r.version == *version))
                .map_or(missing, |r| (200, r.bytes.clone()))
        }
        _ => missing,
    }
}

/// A one-request-per-connection server. `answer` gets the request path.
async fn listen(
    answer: impl Fn(&str) -> (u16, String, Vec<u8>) + Send + Sync + 'static,
) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut data = Vec::new();
                let mut chunk = [0u8; 4096];
                while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => data.extend_from_slice(&chunk[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&data).into_owned();
                let target = text.split(' ').nth(1).unwrap_or("/").to_string();
                let (status, extra, body) = answer(&target);
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n{extra}\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });
    (port, hits)
}

struct Rig {
    tools: Arc<Tools>,
    hub: Arc<Hub>,
    store: Shared,
    signer: Signer,
    events: Arc<Mutex<Vec<ToolEvent>>>,
    base: String,
    dir: tempfile::TempDir,
    system: Arc<FakeSystem>,
    /// What the stand-in GitHub serves, by path.
    #[cfg_attr(not(unix), allow(dead_code))]
    api_releases: Files,
}

/// Path to `(status, extra headers, body)`.
type Files = Arc<Mutex<std::collections::BTreeMap<String, (u16, String, Vec<u8>)>>>;

fn open_tools(
    dir: &std::path::Path,
    base: &str,
    public_key: String,
    events: Arc<Mutex<Vec<ToolEvent>>>,
    system: Arc<FakeSystem>,
) -> (Arc<Tools>, Arc<Hub>) {
    let api = Arc::new(ApiClient::new(base, "0.5.0", dir).unwrap());
    let hub = Arc::new(Hub::open(&dir.join("data.db"), api.clone(), |_| {}).unwrap());
    let tools = Tools::open(
        Config {
            root: dir.join("tools"),
            public_key,
            app_version: "0.5.0".to_string(),
            frame_origin: "twtool://localhost".to_string(),
            releases: releases::Source::at(base),
            system,
            timing: quick(),
        },
        api,
        hub.clone(),
        Arc::new(SystemResolver),
        move |e| events.lock().unwrap().push(e),
    )
    .unwrap();
    (Arc::new(tools), hub)
}

async fn rig() -> Rig {
    let store: Shared = Default::default();
    let served = store.clone();
    let releases: Files = Default::default();
    let github = releases.clone();
    let (port, _) = listen(move |target| {
        if target.starts_with("/gh") {
            return github.lock().unwrap().get(target).cloned().unwrap_or((
                404,
                String::new(),
                Vec::new(),
            ));
        }
        let path = target
            .split('?')
            .next()
            .unwrap()
            .trim_start_matches("/api/app/v1");
        let (status, body) = route(&mut served.lock().unwrap(), path);
        (status, String::new(), body)
    })
    .await;
    let base = format!("http://127.0.0.1:{port}");
    let dir = tempfile::tempdir().unwrap();
    let signer = Signer::new();
    let events: Arc<Mutex<Vec<ToolEvent>>> = Default::default();
    let system: Arc<FakeSystem> = Default::default();
    let (tools, hub) = open_tools(
        dir.path(),
        &base,
        signer.public(),
        events.clone(),
        system.clone(),
    );

    Rig {
        tools,
        hub,
        store,
        signer,
        events,
        base,
        dir,
        system,
        api_releases: releases,
    }
}

impl Rig {
    fn publish_bytes(&self, id: &str, version: &str, bytes: Vec<u8>) {
        let signature = self.signer.sign(&bytes);
        self.store
            .lock()
            .unwrap()
            .tools
            .entry(id.to_string())
            .or_default()
            .push(Release {
                version: version.to_string(),
                min_app: "0.1.0".to_string(),
                bytes,
                signature,
            });
    }

    fn publish(&self, manifest: &Value) {
        let id = manifest["id"].as_str().unwrap();
        let version = manifest["version"].as_str().unwrap();
        self.publish_bytes(id, version, pack(manifest));
    }

    async fn install(&self, id: &str) -> InstallPlan {
        let plan = self.tools.prepare(id, None).await.unwrap();
        let ids: Vec<Permission> = plan.permissions.iter().map(|p| p.id).collect();
        self.tools.confirm(&plan.plan_id, &ids).await.unwrap();
        plan
    }

    fn installed(&self, id: &str) -> Option<InstalledTool> {
        self.tools.list().into_iter().find(|t| t.id == id)
    }

    fn staged(&self) -> usize {
        std::fs::read_dir(self.dir.path().join("tools/staging"))
            .unwrap()
            .count()
    }

    fn packages(&self) -> usize {
        std::fs::read_dir(self.dir.path().join("tools/pkg"))
            .unwrap()
            .count()
    }

    async fn call(&self, session: &str, method: &str, params: Value) -> AppResult<Value> {
        match self.tools.call(session, method, params).await? {
            Outcome::Value(v) => Ok(v),
            Outcome::SaveFile { name, .. } => Ok(json!({ "save": name })),
        }
    }
}

// ------------------------------------------------------------------ Install

#[tokio::test]
async fn approval_must_repeat_what_was_shown() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &["net.dns", "notifications"]));
    let plan = r.tools.prepare("probe", None).await.unwrap();

    assert!(plan.needs_approval);
    assert_eq!(plan.new_permissions.len(), 2);
    assert!(r.installed("probe").is_none(), "prepare installs nothing");
    for wrong in [
        vec![],
        vec![Permission::NetDns],
        vec![Permission::NetDns, Permission::NetTcp],
        vec![
            Permission::NetDns,
            Permission::Notifications,
            Permission::NetPrivate,
        ],
        vec![Permission::NetDns, Permission::NetDns],
    ] {
        let e = r.tools.confirm(&plan.plan_id, &wrong).await.unwrap_err();
        assert_eq!(e.code, "permission_denied", "{wrong:?}");
    }
    assert_eq!(r.packages(), 0);

    r.tools
        .confirm(
            &plan.plan_id,
            &[Permission::Notifications, Permission::NetDns],
        )
        .await
        .unwrap();
    assert!(r.installed("probe").unwrap().enabled);
    // A plan is used once.
    assert!(r.tools.confirm(&plan.plan_id, &[]).await.is_err());
    assert_eq!((r.packages(), r.staged()), (1, 0));
    // And the data layer knows the tool.
    assert!(r.hub.tool("probe").is_ok());
}

#[tokio::test]
async fn updates_ask_again_only_for_more_and_never_go_down() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &["net.dns"]));
    r.install("probe").await;

    r.publish(&manifest("probe", "1.1.0", &[]));
    let plan = r.tools.prepare("probe", None).await.unwrap();
    assert!(!plan.needs_approval);
    assert_eq!(plan.from_version.as_deref(), Some("1.0.0"));
    r.tools.confirm(&plan.plan_id, &[]).await.unwrap();
    assert!(r.installed("probe").unwrap().permissions.is_empty());

    // What was dropped is asked for again.
    r.publish(&manifest("probe", "1.2.0", &["net.dns"]));
    let plan = r.tools.prepare("probe", None).await.unwrap();
    assert!(plan.needs_approval);
    assert_eq!(plan.new_permissions, [Permission::NetDns]);
    r.tools.cancel(&plan.plan_id);
    assert_eq!(r.staged(), 0);
    assert_eq!(r.installed("probe").unwrap().version, "1.1.0");

    let e = r.tools.prepare("probe", Some("1.0.0")).await.unwrap_err();
    assert_eq!(e.code, "incompatible");
    // A catalogue offering only older versions cannot roll it back.
    r.store
        .lock()
        .unwrap()
        .tools
        .get_mut("probe")
        .unwrap()
        .truncate(1);
    assert!(r.tools.prepare("probe", None).await.is_err());
    assert_eq!(r.installed("probe").unwrap().version, "1.1.0");
}

#[tokio::test]
async fn what_the_server_sends_is_checked_against_what_was_asked() {
    let r = rig().await;
    // An older, genuinely signed release served as a newer one.
    r.publish_bytes("probe", "2.0.0", pack(&manifest("probe", "1.0.0", &[])));
    let e = r.tools.prepare("probe", None).await.unwrap_err();
    assert_eq!(e.code, "bad_package");
    // Another tool served under this id.
    r.publish_bytes("probe", "3.0.0", pack(&manifest("other", "3.0.0", &[])));
    assert_eq!(
        r.tools.prepare("probe", None).await.unwrap_err().code,
        "bad_package"
    );
    // Not signed by the tools key: the zip is never opened.
    r.publish(&manifest("probe", "4.0.0", &[]));
    r.store
        .lock()
        .unwrap()
        .tools
        .get_mut("probe")
        .unwrap()
        .last_mut()
        .unwrap()
        .signature = Signer::new().sign(&pack(&manifest("probe", "4.0.0", &[])));
    assert_eq!(
        r.tools.prepare("probe", None).await.unwrap_err().code,
        "bad_signature"
    );
    // Changed after signing, and not even a zip: still the signature that
    // refuses it.
    r.publish(&manifest("probe", "5.0.0", &[]));
    r.store
        .lock()
        .unwrap()
        .tools
        .get_mut("probe")
        .unwrap()
        .last_mut()
        .unwrap()
        .bytes = b"garbage".to_vec();
    assert_eq!(
        r.tools.prepare("probe", None).await.unwrap_err().code,
        "bad_signature"
    );
    assert_eq!((r.packages(), r.staged()), (0, 0));
}

#[tokio::test]
async fn a_failed_update_leaves_the_installed_version() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &[]));
    r.install("probe").await;
    r.publish_bytes("probe", "2.0.0", with_extra("../escape"));
    assert!(r.tools.prepare("probe", None).await.is_err());
    assert_eq!(r.installed("probe").unwrap().version, "1.0.0");
    assert_eq!((r.packages(), r.staged()), (1, 0));

    // And it is still there after a restart, which also sweeps strays.
    std::fs::create_dir(r.dir.path().join("tools/pkg/stray")).unwrap();
    let (again, _) = open_tools(
        r.dir.path(),
        &r.base,
        r.signer.public(),
        Default::default(),
        r.system.clone(),
    );
    assert_eq!(again.list()[0].version, "1.0.0");
    assert_eq!(r.packages(), 1);
}

#[tokio::test]
async fn premium_and_app_version_are_respected() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &[]));
    r.store.lock().unwrap().premium = true;
    assert_eq!(
        r.tools.prepare("probe", None).await.unwrap_err().code,
        "forbidden"
    );
    assert_eq!(r.store.lock().unwrap().downloads, 0);
    r.store.lock().unwrap().entitled = true;
    r.install("probe").await;

    // Signed out, a "not entitled" answer says nothing about anyone.
    r.store.lock().unwrap().entitled = false;
    assert!(r.tools.check_updates(true).await.unwrap()[0].enabled);

    let mut newer = manifest("probe", "2.0.0", &[]);
    newer["minAppVersion"] = json!("9.0.0");
    r.publish(&newer);
    r.store.lock().unwrap().premium = false;
    assert_eq!(
        r.tools.prepare("probe", None).await.unwrap_err().code,
        "incompatible"
    );

    let listed = r.tools.discover_tool("probe").await.unwrap();
    assert_eq!(listed.tool.icon_url, None);
    assert!(!listed.tool.has_repo);
    assert_eq!(listed.tool.installed_version.as_deref(), Some("1.0.0"));
}

// ------------------------------------------------------------------ Add-ons

#[tokio::test]
async fn addons_follow_their_target() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &["net.dns"]));
    r.publish(&addon_manifest("extra", "probe", &["net.tcp"]));
    assert_eq!(
        r.tools.prepare("extra", None).await.unwrap_err().code,
        "incompatible"
    );
    r.install("probe").await;

    let alone = r.tools.open_session("probe").unwrap();
    let tcp = json!({ "host": "127.0.0.1", "port": 9 });
    let e = r
        .call(&alone.session_id, "net.tcpConnect", tcp.clone())
        .await
        .unwrap_err();
    assert_eq!(e.code, "permission_denied");

    let plan = r.install("extra").await;
    let combined = plan.addon.unwrap().combined_permissions;
    assert_eq!(
        combined.iter().map(|p| p.id).collect::<Vec<_>>(),
        [Permission::NetDns, Permission::NetTcp]
    );
    // The old frame never loaded the add-on and was dropped.
    assert!(
        r.call(&alone.session_id, "app.info", Value::Null)
            .await
            .is_err()
    );
    assert!(r.tools.open_session("extra").is_err());

    let with = r.tools.open_session("probe").unwrap();
    let info = r
        .call(&with.session_id, "app.info", Value::Null)
        .await
        .unwrap();
    assert_eq!(info["addons"][0]["id"], "extra");
    // Allowed to try now; the address is still local, so refused for that.
    let e = r
        .call(&with.session_id, "net.tcpConnect", tcp.clone())
        .await
        .unwrap_err();
    assert_eq!(e.code, "blocked_address");

    let page = r
        .tools
        .serve(&format!("/{}/ui/index.html", with.session_id));
    let html = String::from_utf8(page.body).unwrap();
    let addon = format!("/{}/~addon/extra/ui/addon.js", with.session_id);
    assert!(html.contains(&format!("<script defer src=\"{addon}\"></script></body>")));
    assert_eq!(r.tools.serve(&addon).body, b"2;");

    // Turning it off takes its permission with it, in the open frame too.
    r.tools.set_enabled("extra", false).await.unwrap();
    assert!(
        r.call(&with.session_id, "net.tcpConnect", tcp)
            .await
            .is_err()
    );
    assert_eq!(r.tools.serve(&addon).status, 404);
    r.tools.set_enabled("extra", true).await.unwrap();

    r.publish(&manifest("probe", "2.0.0", &["net.dns"]));
    let update = r.install("probe").await;
    assert_eq!(update.addons_affected[0].id, "extra");
    assert_eq!(
        r.installed("extra").unwrap().disabled_reason,
        Some(DisabledReason::TargetVersion)
    );

    r.tools
        .uninstall("probe", false, false, false)
        .await
        .unwrap();
    assert_eq!(
        r.installed("extra").unwrap().disabled_reason,
        Some(DisabledReason::TargetMissing)
    );
}

// ------------------------------------------------------------------ Permissions and storage

#[tokio::test]
async fn every_function_is_checked_and_stays_in_its_own_namespace() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &[]));
    r.publish(&manifest("other", "1.0.0", &[]));
    r.install("probe").await;
    r.install("other").await;
    let a = r.tools.open_session("probe").unwrap().session_id;
    let b = r.tools.open_session("other").unwrap().session_id;

    for (method, params) in [
        ("net.resolve", json!({ "host": "example.net" })),
        (
            "net.tcpConnect",
            json!({ "host": "example.net", "port": 80 }),
        ),
        ("net.http", json!({ "url": "http://example.net" })),
        ("alerts.raise", json!({ "severity": "info", "title": "t" })),
        ("monitors.list", Value::Null),
        ("monitors.remove", json!({ "id": "x" })),
        ("files.save", json!({ "name": "x", "text": "y" })),
    ] {
        let e = r.call(&a, method, params).await.unwrap_err();
        assert_eq!(e.code, "permission_denied", "{method}");
    }
    assert_eq!(
        r.call(&a, "storage.dump", Value::Null)
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    assert!(r.call("nope", "app.info", Value::Null).await.is_err());

    for i in 0..3 {
        r.call(
            &a,
            "storage.put",
            json!({ "dataType": "reading", "series": "s", "data": { "n": i } }),
        )
        .await
        .unwrap();
    }
    r.call(&a, "storage.kv.set", json!({ "key": "k", "value": [1] }))
        .await
        .unwrap();
    // No way to name another tool: unknown fields are refused outright.
    let e = r
        .call(
            &b,
            "storage.query",
            json!({ "dataType": "reading", "toolId": "probe" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, "invalid_request");
    let theirs = r
        .call(&b, "storage.query", json!({ "dataType": "reading" }))
        .await
        .unwrap();
    assert_eq!(theirs["items"], json!([]));
    let kv = r
        .call(&b, "storage.kv.get", json!({ "key": "k" }))
        .await
        .unwrap();
    assert_eq!(kv["value"], Value::Null);

    let first = r
        .call(
            &a,
            "storage.query",
            json!({ "dataType": "reading", "limit": 2 }),
        )
        .await
        .unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let rest = r
        .call(
            &a,
            "storage.query",
            json!({ "dataType": "reading", "limit": 2, "cursor": first["nextCursor"] }),
        )
        .await
        .unwrap();
    assert_eq!(rest["items"].as_array().unwrap().len(), 1);
    assert_eq!(rest["nextCursor"], Value::Null);
    let gone = r
        .call(
            &a,
            "storage.delete",
            json!({ "dataType": "reading", "series": "s" }),
        )
        .await
        .unwrap();
    assert_eq!(gone["deleted"], 3);

    assert!(
        r.call(
            &a,
            "storage.put",
            json!({ "dataType": MONITOR_TYPE, "data": {} })
        )
        .await
        .is_err()
    );
    let sync = r.call(&a, "sync.request", Value::Null).await.unwrap();
    assert_eq!(sync["requested"], true);
    assert!(r.events.lock().unwrap().contains(&ToolEvent::SyncRequest {
        tool_id: "probe".to_string()
    }));
    let status = r.call(&a, "sync.status", Value::Null).await.unwrap();
    assert_eq!(status["status"], "off");

    r.tools.set_enabled("probe", false).await.unwrap();
    assert!(r.call(&a, "app.info", Value::Null).await.is_err());
    assert!(r.tools.open_session("probe").is_err());
}

#[tokio::test]
async fn uninstall_keeps_data_unless_asked() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &[]));
    r.install("probe").await;
    r.hub
        .tool("probe")
        .unwrap()
        .put("reading", "s", None, json!({}))
        .unwrap();

    r.tools
        .uninstall("probe", false, false, false)
        .await
        .unwrap();
    assert!(r.installed("probe").is_none());
    assert_eq!(r.packages(), 0);
    let kept = &r.hub.overview().unwrap().tools[0];
    assert!(!kept.installed);
    assert_eq!(kept.record_count, 1);

    r.install("probe").await;
    assert_eq!(r.hub.overview().unwrap().tools[0].record_count, 1);
    r.tools
        .uninstall("probe", true, false, false)
        .await
        .unwrap();
    assert!(r.hub.overview().unwrap().tools.is_empty());

    // Deleting the web copy needs a session; without one nothing is removed.
    r.install("probe").await;
    assert!(r.tools.uninstall("probe", true, true, false).await.is_err());
    assert!(r.installed("probe").is_some());
}

#[tokio::test]
async fn the_frame_protocol_serves_only_its_own_tool() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &[]));
    r.publish(&manifest("other", "1.0.0", &[]));
    r.install("probe").await;
    r.install("other").await;
    let a = r.tools.open_session("probe").unwrap();
    let s = &a.session_id;
    assert_eq!(a.url, format!("twtool://localhost/{s}/ui/index.html"));

    let page = r.tools.serve(&format!("/{s}/ui/index.html"));
    assert_eq!(page.status, 200);
    let header = |name: &str| {
        page.headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    let csp = header("Content-Security-Policy");
    for part in [
        "default-src 'none'",
        "connect-src 'none'",
        "frame-src 'none'",
        "form-action 'none'",
        "webrtc 'block'",
        "sandbox allow-scripts",
        &format!("script-src twtool://localhost/{s}/ 'wasm-unsafe-eval';"),
    ] {
        assert!(csp.contains(part), "{part} in {csp}");
    }
    // WebAssembly may be compiled; JavaScript from strings may not.
    assert!(!csp.contains("'unsafe-eval'") && !csp.contains("allow-same-origin"));
    assert!(
        String::from_utf8(page.body.clone())
            .unwrap()
            .contains(&format!("<head><script src=\"/{s}/~sdk/tekworks.js\">"))
    );
    assert_eq!(r.tools.serve(&format!("/{s}/~sdk/tekworks.js")).status, 200);

    for path in [
        "tool.json",
        "../installed.json",
        "ui/../tool.json",
        "ui/%2e%2e/tool.json",
        "ui/..%2f..%2finstalled.json",
        "ui//etc/passwd",
        "/etc/passwd",
        "ui",
        "ui/missing.js",
        "~addon/other/ui/index.html",
    ] {
        let found = r.tools.serve(&format!("/{s}/{path}"));
        assert_eq!(found.status, 404, "{path}");
    }
    assert_eq!(r.tools.serve("/probe/ui/index.html").status, 404);
    assert_eq!(
        r.tools
            .serve(&format!("/{}/ui/app.js", "0".repeat(32)))
            .status,
        404
    );
    r.tools.close_session(s);
    assert_eq!(r.tools.serve(&format!("/{s}/ui/app.js")).status, 404);
}

#[tokio::test]
async fn wasm_is_served_as_bytes_and_as_a_module_and_nothing_else_is() {
    let r = rig().await;
    let m = manifest("probe", "1.0.0", &[]).to_string();
    let wasm: &[u8] = b"\0asm\x01\0\0\0";
    r.publish_bytes(
        "probe",
        "1.0.0",
        zip_of(&[
            ("tool.json", m.as_bytes()),
            ("ui/index.html", b"x"),
            ("ui/logic.wasm", wasm),
            ("ui/secret.txt", b"s"),
        ]),
    );
    r.install("probe").await;
    let s = r.tools.open_session("probe").unwrap().session_id;
    let kind = |f: &FrameResponse| {
        f.headers
            .iter()
            .find(|(n, _)| *n == "Content-Type")
            .map(|(_, v)| v.clone())
            .unwrap()
    };

    let raw = r.tools.serve(&format!("/{s}/ui/logic.wasm"));
    assert_eq!((raw.status, raw.body.as_slice()), (200, wasm));
    assert_eq!(kind(&raw), "application/wasm");

    let module = r.tools.serve(&format!("/{s}/~wasm/ui/logic.wasm"));
    assert_eq!(module.status, 200);
    assert_eq!(kind(&module), "text/javascript; charset=utf-8");
    let text = String::from_utf8(module.body).unwrap();
    assert!(text.contains(&B64.encode(wasm)) && text.contains("export default"));

    for path in [
        "~wasm/ui/secret.txt",
        "~wasm/ui/index.html",
        "~wasm/tool.json",
        "~wasm/ui/missing.wasm",
        "~wasm/../probe.wasm",
        "~wasm/~addon/other/ui/logic.wasm",
        "~wasm/~wasm/ui/logic.wasm",
    ] {
        assert_eq!(r.tools.serve(&format!("/{s}/{path}")).status, 404, "{path}");
    }
}

// ------------------------------------------------------------------ Scans

const SCAN: &[&str] = &["net.tcp", "net.scan", "net.private"];

async fn scanner(permissions: &[&str]) -> (Rig, String) {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", permissions));
    r.install("probe").await;
    let s = r.tools.open_session("probe").unwrap().session_id;
    (r, s)
}

/// A port on this computer that refuses.
async fn closed_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    l.local_addr().unwrap().port()
}

fn scan_of(id: &str, ports: impl Into<Vec<u16>>) -> Value {
    json!({ "scanId": id, "host": "127.0.0.1", "ports": ports.into() })
}

fn progress(r: &Rig, session: &str) -> Vec<Value> {
    r.events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            ToolEvent::ScanProgress {
                session_id, data, ..
            } if session_id == session => Some(data.clone()),
            _ => None,
        })
        .collect()
}

async fn until(what: impl Fn() -> bool) {
    for _ in 0..500 {
        if what() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("it never happened");
}

fn spawn_call(r: &Rig, session: &str, params: Value) -> tokio::task::JoinHandle<AppResult<Value>> {
    let tools = r.tools.clone();
    let session = session.to_string();
    tokio::spawn(async move {
        match tools.call(&session, "net.tcpScan", params).await? {
            Outcome::Value(v) => Ok(v),
            Outcome::SaveFile { .. } => unreachable!(),
        }
    })
}

#[tokio::test]
async fn a_scan_says_what_each_port_did() {
    let (r, s) = scanner(SCAN).await;
    let (open, _) = listen(|_| (200, String::new(), Vec::new())).await;
    let shut = closed_port().await;

    let got = r
        .call(&s, "net.tcpScan", scan_of("a", [open, shut, open]))
        .await
        .unwrap();
    assert_eq!(got["address"], "127.0.0.1");
    assert_eq!((&got["total"], &got["done"]), (&json!(2), &json!(2)));
    assert_eq!(
        (&got["cancelled"], &got["error"]),
        (&json!(false), &Value::Null)
    );
    let results = got["results"].as_array().unwrap();
    assert!(results[0][0].as_u64() < results[1][0].as_u64(), "ascending");
    for (port, reason) in [(open, "open"), (shut, "refused")] {
        let hit = results.iter().find(|h| h[0] == port).unwrap();
        assert_eq!(hit[1], reason);
        assert!(hit[2].is_u64(), "latency of {reason}");
    }
    let sent: usize = progress(&r, &s)
        .iter()
        .map(|p| p["results"].as_array().unwrap().len())
        .sum();
    assert_eq!(sent, 2);

    let one = r
        .call(
            &s,
            "net.tcpConnect",
            json!({ "host": "127.0.0.1", "port": shut }),
        )
        .await
        .unwrap();
    assert_eq!(
        (&one["open"], &one["reason"], &one["address"]),
        (&json!(false), &json!("refused"), &json!("127.0.0.1"))
    );
    assert!(one["latencyMs"].is_u64() && one["error"].is_string());
}

#[tokio::test]
async fn a_scan_needs_both_permissions_and_keeps_the_address_rules() {
    for (permissions, host, code) in [
        (
            &["net.tcp", "net.private"][..],
            "127.0.0.1",
            "permission_denied",
        ),
        (
            &["net.scan", "net.private"],
            "127.0.0.1",
            "permission_denied",
        ),
        (&["net.tcp", "net.scan"], "127.0.0.1", "blocked_address"),
        (&["net.tcp", "net.scan"], "localhost", "blocked_address"),
        (SCAN, "224.0.0.1", "blocked_address"),
        (SCAN, "255.255.255.255", "blocked_address"),
    ] {
        let (r, s) = scanner(permissions).await;
        let e = r
            .call(
                &s,
                "net.tcpScan",
                json!({ "scanId": "a", "host": host, "ports": [80] }),
            )
            .await
            .unwrap_err();
        assert_eq!(e.code, code, "{host} {permissions:?}");
    }

    let (r, s) = scanner(SCAN).await;
    for bad in [
        scan_of("a", []),
        scan_of("a", [0]),
        scan_of("", [80]),
        scan_of("a b", [80]),
        scan_of("a", vec![80; 65_536]),
        json!({ "scanId": "a", "host": "127.0.0.1", "ports": [65_536] }),
    ] {
        let e = r.call(&s, "net.tcpScan", bad).await.unwrap_err();
        assert_eq!(e.code, "invalid_request");
    }
    // A name that does not resolve is an answer, not a failed call.
    let got = r
        .call(
            &s,
            "net.tcpScan",
            json!({ "scanId": "a", "host": "nowhere.invalid", "ports": [80] }),
        )
        .await
        .unwrap();
    assert_eq!((&got["address"], &got["done"]), (&Value::Null, &json!(0)));
    assert!(got["error"].is_string());
}

#[tokio::test]
async fn one_scan_at_a_time_held_to_the_rate_and_cancellable() {
    let (r, s) = scanner(SCAN).await;
    // 100 at once, then 200 a second: 500 ports take 2 s.
    let started = std::time::Instant::now();
    let got = r
        .call(
            &s,
            "net.tcpScan",
            scan_of("a", (1..=500).collect::<Vec<_>>()),
        )
        .await
        .unwrap();
    assert_eq!(got["done"], 500);
    assert!(started.elapsed().as_secs_f64() >= 1.9);

    let long = spawn_call(&r, &s, scan_of("b", (1..=5000).collect::<Vec<_>>()));
    until(|| progress(&r, &s).iter().any(|p| p["scanId"] == "b")).await;
    let e = r
        .call(&s, "net.tcpScan", scan_of("c", [80]))
        .await
        .unwrap_err();
    assert_eq!(e.code, "limit");

    // Neither another id nor another page can stop it.
    let other = r.tools.open_session("probe").unwrap().session_id;
    for (session, id) in [(&s, "c"), (&other, "b")] {
        let no = r
            .call(session, "net.tcpScanCancel", json!({ "scanId": id }))
            .await
            .unwrap();
        assert_eq!(no["cancelled"], false);
    }
    let yes = r
        .call(&s, "net.tcpScanCancel", json!({ "scanId": "b" }))
        .await
        .unwrap();
    assert_eq!(yes["cancelled"], true);
    let got = long.await.unwrap().unwrap();
    assert_eq!(got["cancelled"], true);
    let done = got["done"].as_u64().unwrap();
    assert!(done > 0 && done < 5000, "{done}");
    assert_eq!(got["results"].as_array().unwrap().len() as u64, done);

    // The place is free again.
    r.call(&s, "net.tcpScan", scan_of("d", [80])).await.unwrap();
}

#[tokio::test]
async fn closing_the_page_ends_its_scan() {
    let (r, s) = scanner(SCAN).await;
    let long = spawn_call(&r, &s, scan_of("a", (1..=5000).collect::<Vec<_>>()));
    until(|| !progress(&r, &s).is_empty()).await;
    r.tools.close_session(&s);

    let started = std::time::Instant::now();
    let e = long.await.unwrap().unwrap_err();
    assert_eq!(e.code, "not_found");
    assert!(started.elapsed().as_secs_f64() < 1.0);
    // Nothing more is said, and another page may scan.
    let heard = progress(&r, &s).len();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(progress(&r, &s).len(), heard);
    let again = r.tools.open_session("probe").unwrap().session_id;
    r.call(&again, "net.tcpScan", scan_of("b", [80]))
        .await
        .unwrap();
}

/// A name server that never answers.
struct Silent;

impl Resolver for Silent {
    fn lookup<'a>(&'a self, _: &'a str) -> Lookup<'a> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn closing_the_page_abandons_every_network_call() {
    let mut r = rig().await;
    Arc::get_mut(&mut r.tools).unwrap().resolver = Arc::new(Silent);
    r.publish(&manifest(
        "probe",
        "1.0.0",
        &["net.dns", "net.tcp", "net.http", "net.scan"],
    ));
    r.install("probe").await;

    for (method, params) in [
        ("net.resolve", json!({ "host": "a.invalid" })),
        ("net.tcpConnect", json!({ "host": "a.invalid", "port": 1 })),
        ("net.http", json!({ "url": "http://a.invalid/" })),
        (
            "net.tcpScan",
            json!({ "scanId": "a", "host": "a.invalid", "ports": [1] }),
        ),
    ] {
        let s = r.tools.open_session("probe").unwrap().session_id;
        let tools = r.tools.clone();
        let session = s.clone();
        let waiting = tokio::spawn(async move { tools.call(&session, method, params).await });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "{method}");
        r.tools.close_session(&s);
        let done = tokio::time::timeout(std::time::Duration::from_secs(1), waiting)
            .await
            .unwrap_or_else(|_| panic!("{method} went on"));
        assert_eq!(done.unwrap().unwrap_err().code, "not_found", "{method}");
    }
}

/// The real rate on this computer:
/// `cargo test --release -p tekworks-core scan_speed -- --ignored --nocapture`
/// (`TEKWORKS_SCAN_PORTS` sets how many; all of them by default.)
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, minutes long"]
async fn scan_speed() {
    let last: u16 = std::env::var("TEKWORKS_SCAN_PORTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(u16::MAX);
    let ports: Vec<u16> = (1..=last).collect();

    // The engine alone, without the rate limit.
    let job = super::scan::Job {
        address: "127.0.0.1".parse().unwrap(),
        ports: ports.clone(),
        timeout: net::timeout_of(Some(1000)),
        places: Arc::new(tokio::sync::Semaphore::new(super::scan::AT_ONCE)),
        pace: Arc::new(Mutex::new(super::scan::Pace::new(1e9, 1e9))),
    };
    let (_stop, stopped) = tokio::sync::watch::channel(false);
    let started = std::time::Instant::now();
    let (hits, _) = super::scan::run(job, stopped, |_, _| {}).await;
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "unpaced: {} ports in {seconds:.2} s, {:.0} a second",
        hits.len(),
        hits.len() as f64 / seconds
    );

    let (r, s) = scanner(SCAN).await;
    let started = std::time::Instant::now();
    let got = r
        .call(&s, "net.tcpScan", scan_of("a", ports))
        .await
        .unwrap();
    let seconds = started.elapsed().as_secs_f64();
    let count = |reason: &str| {
        got["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|h| h[1] == reason)
            .count()
    };
    println!(
        "net.tcpScan: {last} ports in {seconds:.2} s, {:.0} a second; {} open, {} refused; \
         {} progress events; reply {} bytes",
        f64::from(last) / seconds,
        count("open"),
        count("refused"),
        progress(&r, &s).len(),
        got.to_string().len(),
    );
}

#[tokio::test]
async fn monitors_are_announced_only_when_their_number_changes() {
    let r = rig().await;
    r.publish(&manifest(
        "probe",
        "1.0.0",
        &["monitors", "net.tcp", "net.private"],
    ));
    r.install("probe").await;
    let s = r.tools.open_session("probe").unwrap().session_id;
    r.events.lock().unwrap().clear();
    let heard = || std::mem::take(&mut *r.events.lock().unwrap());

    r.call(&s, "monitors.set", monitor(9)).await.unwrap();
    assert_eq!(heard(), [ToolEvent::MonitorsChanged]);
    r.call(&s, "monitors.set", monitor(10)).await.unwrap();
    assert_eq!(heard(), []);
    let id = monitor(9)["id"].clone();
    r.call(&s, "monitors.remove", json!({ "id": "absent" }))
        .await
        .unwrap();
    assert_eq!(heard(), []);
    r.call(&s, "monitors.remove", json!({ "id": id }))
        .await
        .unwrap();
    assert_eq!(heard(), [ToolEvent::MonitorsChanged]);
}

#[tokio::test]
async fn developer_mode_reloads_but_does_not_widen() {
    let r = rig().await;
    let source = tempfile::tempdir().unwrap();
    std::fs::create_dir(source.path().join("ui")).unwrap();
    std::fs::write(source.path().join("ui/index.html"), "v1").unwrap();
    let write = |permissions: &[&str]| {
        let m = manifest("local", "0.0.1", permissions).to_string();
        std::fs::write(source.path().join("tool.json"), m).unwrap();
    };
    write(&["net.dns"]);
    let plan = r.tools.prepare_dev(source.path()).unwrap();
    assert!(plan.dev && plan.needs_approval);
    r.tools
        .confirm(&plan.plan_id, &[Permission::NetDns])
        .await
        .unwrap();

    std::fs::write(source.path().join("ui/index.html"), "v2").unwrap();
    r.tools.reload_dev("local").await.unwrap();
    let s = r.tools.open_session("local").unwrap().session_id;
    let page = r.tools.serve(&format!("/{s}/ui/index.html"));
    assert!(String::from_utf8(page.body).unwrap().ends_with("v2"));

    write(&["net.dns", "net.tcp"]);
    assert_eq!(
        r.tools.reload_dev("local").await.unwrap_err().code,
        "permission_denied"
    );
    assert_eq!(r.installed("local").unwrap().permissions.len(), 1);

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/passwd", source.path().join("ui/link")).unwrap();
        assert!(r.tools.prepare_dev(source.path()).is_err());
    }
}

// ------------------------------------------------------------------ Network addresses

#[test]
fn addresses_are_classified() {
    let class = |s: &str| net::classify(s.parse::<IpAddr>().expect(s));
    for local in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.4.4",
        "192.168.0.5",
        "169.254.169.254",
        "100.64.1.1",
        "198.18.0.1",
        "::1",
        "fe80::1",
        "fec0::1",
        "fd00::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::127.0.0.1",
        "64:ff9b::127.0.0.1",
        "64:ff9b::a00:1",
        "2002:7f00:1::",
        "2002:c0a8:1::1",
        "2001::1",
        "2001:db8::1",
        "100::1",
        "64:ff9b:1::1",
    ] {
        assert_eq!(class(local), Class::Local, "{local}");
    }
    for never in [
        "0.0.0.0",
        "0.1.2.3",
        "224.0.0.1",
        "239.255.255.250",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "ff02::1",
        "::ffff:224.0.0.1",
        "::ffff:0.0.0.0",
    ] {
        assert_eq!(class(never), Class::Never, "{never}");
    }
    for public in [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.216.34",
        "172.32.0.1",
        "100.128.0.1",
        "2606:4700::1111",
        "64:ff9b::808:808",
        "::ffff:8.8.8.8",
    ] {
        assert_eq!(class(public), Class::Public, "{public}");
    }
}

/// Answers a fixed list, a different one each time.
struct Scripted {
    answers: Vec<Vec<IpAddr>>,
    asked: AtomicUsize,
}

impl Scripted {
    fn new(answers: &[&[&str]]) -> Self {
        Self {
            answers: answers
                .iter()
                .map(|a| a.iter().map(|ip| ip.parse().unwrap()).collect())
                .collect(),
            asked: AtomicUsize::new(0),
        }
    }
}

impl Resolver for Scripted {
    fn lookup<'a>(&'a self, _: &'a str) -> Lookup<'a> {
        let n = self.asked.fetch_add(1, Ordering::SeqCst);
        let answer = self.answers[n.min(self.answers.len() - 1)].clone();
        Box::pin(async move { Ok(answer) })
    }
}

fn get(url: String) -> net::HttpRequest {
    net::HttpRequest {
        url,
        head: false,
        headers: Vec::new(),
        timeout: net::timeout_of(Some(3000)),
    }
}

#[tokio::test]
async fn local_addresses_need_the_permission_however_they_are_written() {
    let (port, hits) = listen(|_| (200, String::new(), b"secret".to_vec())).await;
    let system = SystemResolver;

    for host in [
        "127.0.0.1",
        "localhost",
        "2130706433",
        "0x7f.0.0.1",
        "127.1",
        "[::ffff:127.0.0.1]",
        "0.0.0.0",
    ] {
        let url = format!("http://{host}:{port}/");
        let e = net::http(&system, &get(url), "0.1.0", false)
            .await
            .expect_err(host);
        assert_eq!(e.code, "blocked_address", "{host}");
        let e = net::tcp(&system, host, port, false, net::timeout_of(None))
            .await
            .expect_err(host);
        assert_eq!(e.code, "blocked_address", "{host}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Never reachable, permission or not.
    for host in ["0.0.0.0", "224.0.0.1", "255.255.255.255"] {
        let e = net::tcp(&system, host, port, true, net::timeout_of(None))
            .await
            .expect_err(host);
        assert_eq!(e.code, "blocked_address", "{host}");
    }
    for bad in ["", "a b", "x%00", "user@host", "fe80::1%eth0", "a:b"] {
        assert!(
            net::resolve(&system, bad, true, net::timeout_of(None))
                .await
                .is_err(),
            "{bad:?}"
        );
    }
    for url in [
        "file:///etc/passwd",
        "ftp://x/",
        "http://u:p@example.net/",
        "tauri://localhost",
    ] {
        assert!(net::parse_url(url).is_err(), "{url}");
    }
}

#[tokio::test]
async fn a_rebinding_name_cannot_move_the_connection() {
    let (port, hits) = listen(|_| (200, "x-a: 1\r\n".to_string(), b"inside".to_vec())).await;
    let url = format!("http://rebind.invalid:{port}/");

    // One public and one local answer: refused whole.
    let mixed = Scripted::new(&[&["93.184.216.34", "127.0.0.1"]]);
    let e = net::http(&mixed, &get(url.clone()), "0.1.0", false)
        .await
        .unwrap_err();
    assert_eq!(e.code, "blocked_address");

    // The name is asked once, and the connection goes to that answer: it does
    // not exist in the system's DNS, so reaching the server proves the pin.
    let flips = Scripted::new(&[&["127.0.0.1"], &["93.184.216.34"]]);
    let got = net::http(&flips, &get(url.clone()), "0.1.0", true)
        .await
        .unwrap();
    assert_eq!((got.status, got.body.as_str()), (200, "inside"));
    assert_eq!(got.headers["x-a"], "1");
    assert_eq!(flips.asked.load(Ordering::SeqCst), 1);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // The second answer is judged afresh on the next call.
    let flips = Scripted::new(&[&["127.0.0.1"]]);
    assert!(net::http(&flips, &get(url), "0.1.0", false).await.is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn redirects_are_not_followed_and_bodies_are_capped() {
    let (target, reached) = listen(|_| (200, String::new(), Vec::new())).await;
    let (port, _) = listen(move |path| match path {
        "/big" => (200, String::new(), vec![b'a'; net::MAX_BODY * 2]),
        _ => (
            302,
            format!("location: http://127.0.0.1:{target}/\r\n"),
            Vec::new(),
        ),
    })
    .await;
    let system = SystemResolver;
    let moved = net::http(
        &system,
        &get(format!("http://127.0.0.1:{port}/")),
        "0.1.0",
        true,
    )
    .await
    .unwrap();
    assert_eq!(moved.status, 302);
    assert_eq!(reached.load(Ordering::SeqCst), 0);
    let big = net::http(
        &system,
        &get(format!("http://127.0.0.1:{port}/big")),
        "0.1.0",
        true,
    )
    .await
    .unwrap();
    assert!(big.truncated);
    assert_eq!(big.body.len(), net::MAX_BODY);

    let mut request = get(format!("http://127.0.0.1:{port}/"));
    request.headers = vec![("Host".to_string(), "other".to_string())];
    assert!(net::http(&system, &request, "0.1.0", true).await.is_err());
}

// ------------------------------------------------------------------ Monitors

fn monitor(port: u16) -> Value {
    json!({ "id": "web", "name": "Web", "kind": "tcp", "target": format!("127.0.0.1:{port}"),
            "intervalSec": 30, "failuresBeforeAlert": 2, "enabled": true })
}

/// Make every monitor due.
fn rewind(hub: &Hub) {
    for mut row in hub.monitor_rows(None).unwrap() {
        row.next_run = 0;
        hub.monitor_state(&row).unwrap();
    }
}

#[tokio::test]
async fn monitors_record_alert_and_stop_with_the_tool() {
    let r = rig().await;
    r.publish(&manifest(
        "probe",
        "1.0.0",
        &["monitors", "net.tcp", "net.private"],
    ));
    r.install("probe").await;
    let s = r.tools.open_session("probe").unwrap().session_id;
    // A port nothing listens on.
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut dns = monitor(port);
    dns["kind"] = json!("dns");
    dns["target"] = json!("example.net");
    let e = r.call(&s, "monitors.set", dns).await.unwrap_err();
    assert_eq!(e.code, "permission_denied");
    let mut fast = monitor(port);
    fast["intervalSec"] = json!(1);
    assert!(r.call(&s, "monitors.set", fast).await.is_err());
    r.call(&s, "monitors.set", monitor(port)).await.unwrap();
    assert_eq!(r.installed("probe").unwrap().monitors, 1);

    let alerts = |r: &Rig| {
        r.hub
            .notifications()
            .unwrap()
            .items
            .iter()
            .map(|n| n.title.clone())
            .collect::<Vec<_>>()
    };
    r.tools.run_monitors().await.unwrap();
    assert!(alerts(&r).is_empty(), "one failure of two");
    rewind(&r.hub);
    r.tools.run_monitors().await.unwrap();
    assert_eq!(alerts(&r), ["Web is not answering"]);
    rewind(&r.hub);
    r.tools.run_monitors().await.unwrap();
    assert_eq!(alerts(&r).len(), 1, "told once");

    let _back = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    rewind(&r.hub);
    r.tools.run_monitors().await.unwrap();
    assert_eq!(alerts(&r)[0], "Web is answering again");
    let records = r
        .call(&s, "storage.query", json!({ "dataType": MONITOR_TYPE }))
        .await
        .unwrap();
    assert_eq!(records["items"].as_array().unwrap().len(), 4);
    assert_eq!(records["items"][0]["data"]["ok"], true);
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(
        e,
        ToolEvent::MonitorResult { tool_id, data } if tool_id == "probe" && data["down"] == false
    )));
    // Not due: nothing more.
    r.tools.run_monitors().await.unwrap();
    assert_eq!(
        r.hub
            .tool("probe")
            .unwrap()
            .records(MONITOR_TYPE, 0, i64::MAX, 100)
            .unwrap()
            .len(),
        4
    );

    r.tools.set_enabled("probe", false).await.unwrap();
    rewind(&r.hub);
    r.tools.run_monitors().await.unwrap();
    assert_eq!(
        r.hub
            .tool("probe")
            .unwrap()
            .records(MONITOR_TYPE, 0, i64::MAX, 100)
            .unwrap()
            .len(),
        4
    );

    r.tools
        .uninstall("probe", false, false, false)
        .await
        .unwrap();
    assert!(r.hub.monitor_rows(None).unwrap().is_empty());
}

#[tokio::test]
async fn a_monitor_cannot_reach_what_the_tool_cannot() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &["monitors", "net.tcp"]));
    r.install("probe").await;
    let s = r.tools.open_session("probe").unwrap().session_id;
    let (port, hits) = listen(|_| (200, String::new(), Vec::new())).await;

    let e = r.call(&s, "monitors.set", monitor(port)).await.unwrap_err();
    assert_eq!(e.code, "blocked_address");
    // By name it is stored, and refused at the check itself.
    let mut named = monitor(port);
    named["target"] = json!(format!("localhost:{port}"));
    named["failuresBeforeAlert"] = json!(1);
    r.call(&s, "monitors.set", named).await.unwrap();
    r.tools.run_monitors().await.unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let row = &r.hub.monitor_rows(None).unwrap()[0];
    assert_eq!(row.down, Some(true));
}

// ------------------------------------------------------------------ Examples

#[tokio::test]
async fn the_examples_install_together() {
    let r = rig().await;
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for name in ["sample-tool", "sample-addon", "sample-wasm"] {
        let plan = r.tools.prepare_dev(&examples.join(name)).unwrap();
        let ids: Vec<Permission> = plan.permissions.iter().map(|p| p.id).collect();
        r.tools.confirm(&plan.plan_id, &ids).await.unwrap();
    }
    assert!(r.tools.list().iter().all(|t| t.enabled));
}

/// What `scripts/pack-tool.mjs` writes must pass the app's own checks:
/// `TEKWORKS_PACKED=<dir> cargo test -p tekworks-core packed -- --ignored`
#[test]
#[ignore = "needs packages signed with the tools key"]
fn packed_files_are_accepted() {
    let dir = std::env::var("TEKWORKS_PACKED").expect("TEKWORKS_PACKED");
    let key = ToolsKey::parse(include_str!("../../../tools.pub")).unwrap();
    let mut checked = 0;
    for found in std::fs::read_dir(dir).unwrap() {
        let path = found.unwrap().path();
        if path.extension().is_none_or(|e| e != "twtool") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let signature = std::fs::read_to_string(path.with_extension("twtool.sig")).unwrap();
        key.verify(&bytes, &signature).unwrap();
        let into = tempfile::tempdir().unwrap();
        package::unpack(&bytes, &into.path().join("x")).unwrap();
        checked += 1;
    }
    assert!(checked > 0);
}
