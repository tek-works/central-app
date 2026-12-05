//! Tools with engines, end to end: a stand-in GitHub serves the engine (a
//! small script speaking protocol 1) and releases, and the app installs,
//! runs, talks to, updates and removes it.

use std::time::{Duration, Instant};

use super::*;
use crate::tools::engine::{self, Phase, fake};

const REPO: &str = "someone/probe";

fn asset() -> &'static str {
    "probe-engine"
}

fn with_engine(version: &str, bytes: &[u8]) -> Value {
    let mut m = manifest("probe", version, &["engine", "notifications"]);
    m["repository"] = json!(REPO);
    let target = manifest::current_target().unwrap();
    m["engine"] = json!({ "protocol": 1, "capture": true, "targets": { target: {
        "asset": asset(), "sha256": engine::sha256_hex(bytes), "size": bytes.len() } } });
    m
}

impl Rig {
    fn serve(&self, path: &str, bytes: &[u8]) {
        self.api_releases
            .lock()
            .unwrap()
            .insert(path.to_string(), (200, String::new(), bytes.to_vec()));
    }

    fn serve_engine(&self, version: &str, bytes: &[u8]) {
        self.serve(
            &format!("/gh/{REPO}/releases/download/v{version}/{}", asset()),
            bytes,
        );
    }

    /// A GitHub release holding a package signed with `signer`.
    fn release(&self, signer: &Signer, manifest: &Value, etag: &str) {
        let version = manifest["version"].as_str().unwrap();
        let name = format!("probe-{version}.twtool");
        let bytes = pack(manifest);
        let base = format!("/gh/{REPO}/releases/download/v{version}");
        self.serve(&format!("{base}/{name}"), &bytes);
        self.serve(
            &format!("{base}/{name}.sig"),
            signer.sign(&bytes).as_bytes(),
        );
        let latest = json!({ "tag_name": format!("v{version}"), "assets": [
            { "name": name }, { "name": format!("{name}.sig") } ] });
        self.api_releases.lock().unwrap().insert(
            format!("/gh-api/repos/{REPO}/releases/latest"),
            (
                200,
                format!("etag: \"{etag}\"\r\n"),
                latest.to_string().into_bytes(),
            ),
        );
    }

    fn data(&self) -> std::path::PathBuf {
        self.dir.path().join("tools/data/probe")
    }

    fn written(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.data().join(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    async fn settled(&self, phase: Phase) -> ToolSettings {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let settings = self.tools.settings("probe").await.unwrap();
            let engine = settings.engine.as_ref().unwrap();
            if engine.state == phase {
                return settings;
            }
            assert!(
                Instant::now() < until,
                "still {:?}: {:?}",
                engine.state,
                engine.error
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    async fn until(&self, what: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !what() {
            assert!(Instant::now() < until, "did not happen");
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    /// Installed from the catalogue, engine running.
    async fn with_engine(mode: &str) -> (Rig, Vec<u8>) {
        let r = rig().await;
        let bytes = fake::bytes(mode);
        r.publish(&with_engine("1.0.0", &bytes));
        r.serve_engine("1.0.0", &bytes);
        r.install("probe").await;
        (r, bytes)
    }
}

macro_rules! need_python {
    () => {
        if !fake::python() {
            eprintln!("skipped: no python3");
            return;
        }
    };
}

#[tokio::test(flavor = "multi_thread")]
async fn install_run_talk_and_remove() {
    need_python!();
    let (r, bytes) = Rig::with_engine("ok").await;
    let view = r.installed("probe").unwrap();
    assert!(view.engine && !view.capture_setup);
    r.settled(Phase::Running).await;
    assert_eq!(r.written("starts"), ["--exit-with-stdin"]);

    let session = r.tools.open_session("probe").unwrap().session_id;
    let status = r.call(&session, "engine.status", json!({})).await.unwrap();
    assert_eq!(status["state"], "running");
    assert_eq!(status["version"], "9.9.9");
    assert_eq!(status["background"], false);
    assert_eq!(status["capture"]["detail"], "no rights");

    let said = r
        .call(
            &session,
            "engine.call",
            json!({ "method": "echo", "params": { "a": [1] } }),
        )
        .await
        .unwrap();
    assert_eq!(said, json!({ "a": [1] }));
    let refused = r
        .call(&session, "engine.call", json!({ "method": "nope.here" }))
        .await
        .unwrap_err();
    assert_eq!(refused.code, "invalid");
    for method in ["hello", "shutdown", "sync.take", "sync.ack", "Bad", "a b"] {
        let e = r
            .call(&session, "engine.call", json!({ "method": method }))
            .await
            .unwrap_err();
        assert_eq!(
            e.message, "That engine method cannot be called.",
            "{method}"
        );
    }
    let big = json!({ "method": "echo", "params": "x".repeat(1024 * 1024 + 1) });
    let e = r.call(&session, "engine.call", big).await.unwrap_err();
    assert_eq!(e.code, "limit");
    assert!(r.written("shutdowns").is_empty());

    // Events go to the page; alerts to the list.
    for (event, data) in [
        ("monitor.changed", json!({ "id": 7 })),
        (
            "alert",
            json!({ "id": "6f1f6a30-5b0a-4d1f-9d2f-0a1b2c3d4e5f", "time": "2026-01-01T00:00:00Z",
                    "severity": "critical", "title": "Down", "message": "", "desktop": false }),
        ),
    ] {
        r.call(
            &session,
            "engine.call",
            json!({ "method": "emit", "params": { "event": event, "data": data } }),
        )
        .await
        .unwrap();
    }
    r.until(|| !r.hub.notifications().unwrap().items.is_empty())
        .await;
    assert_eq!(r.hub.notifications().unwrap().items[0].title, "Down");
    let forwarded: Vec<Value> = r
        .events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            ToolEvent::EngineEvent { data, .. } => Some(data.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        forwarded,
        [json!({ "event": "monitor.changed", "data": { "id": 7 } })]
    );

    r.call(&session, "engine.captureSetup", json!({}))
        .await
        .unwrap();
    assert!(
        r.events
            .lock()
            .unwrap()
            .contains(&ToolEvent::CaptureRequest {
                tool_id: "probe".to_string()
            })
    );

    // Signed out: it is told that nothing may be queued.
    r.tools.drain_engines().await;
    assert_eq!(r.written("config"), [r#"{"enabled": []}"#]);
    r.tools.drain_engines().await;
    assert_eq!(r.written("config").len(), 1);

    // It dies and comes back.
    let _ = r
        .call(&session, "engine.call", json!({ "method": "die" }))
        .await;
    r.until(|| r.written("starts").len() == 2).await;
    r.settled(Phase::Running).await;
    r.call(&session, "engine.restart", json!({})).await.unwrap();
    r.until(|| r.written("starts").len() == 3).await;
    r.settled(Phase::Running).await;

    // Off: stopped cleanly; on: running again.
    r.tools.set_enabled("probe", false).await.unwrap();
    r.settled(Phase::Stopped).await;
    assert_eq!(r.written("shutdowns").len(), 2);
    r.tools.set_enabled("probe", true).await.unwrap();
    r.settled(Phase::Running).await;

    assert!(r.data().join("token").is_file());
    r.tools
        .uninstall("probe", true, false, false)
        .await
        .unwrap();
    assert!(!r.data().exists());
    assert_eq!(r.packages(), 0);
    drop(bytes);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_engine_no_install() {
    let r = rig().await;
    let bytes = fake::bytes("ok");
    r.publish(&with_engine("1.0.0", &bytes));
    let plan = r.tools.prepare("probe", None).await.unwrap();
    let engine = plan.engine.as_ref().unwrap();
    assert!(engine.is_new && engine.capture);
    assert_eq!(engine.size, bytes.len() as u64);
    let ids: Vec<Permission> = plan.permissions.iter().map(|p| p.id).collect();

    // Not there, not the same bytes, then longer than it says.
    let e = r.tools.confirm(&plan.plan_id, &ids).await.unwrap_err();
    assert_eq!(e.code, "not_found");
    let mut other = bytes.clone();
    other[0] ^= 1;
    for wrong in [other, [bytes.clone(), vec![0]].concat()] {
        r.serve_engine("1.0.0", &wrong);
        let e = r.tools.confirm(&plan.plan_id, &ids).await.unwrap_err();
        assert_eq!(e.code, "bad_package");
        assert!(r.installed("probe").is_none());
        assert_eq!(r.packages(), 0);
    }
    r.tools.cancel(&plan.plan_id);
    assert_eq!(r.staged(), 0);
}

#[test]
fn an_engine_for_another_computer_is_not_offered() {
    let mut m = with_engine("1.0.0", b"x");
    let other = if manifest::current_target() == Some("windows-x86_64") {
        "linux-x86_64"
    } else {
        "windows-x86_64"
    };
    m["engine"]["targets"] =
        json!({ other: { "asset": "e", "sha256": "0".repeat(64), "size": 1 } });
    let parsed = Manifest::parse(m.to_string().as_bytes()).unwrap();
    assert!(parsed.engine.unwrap().here().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_or_broken_engine_does_not_run() {
    need_python!();
    let (r, _) = Rig::with_engine("crash").await;
    let settings = r.settled(Phase::Failed).await;
    let error = settings.engine.unwrap().error.unwrap();
    assert!(error.contains("cannot open the database"), "{error}");
    assert_eq!(r.written("starts").len(), 3);

    // Changed on disk since it was installed.
    let folder = std::fs::read_dir(r.dir.path().join("tools/pkg"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fake::install(&folder.join("engine").join(asset()), "ok");
    r.tools.set_enabled("probe", false).await.unwrap();
    r.tools.set_enabled("probe", true).await.unwrap();
    let settings = r.settled(Phase::Failed).await;
    assert!(settings.engine.unwrap().error.unwrap().contains("changed"));
    assert_eq!(r.written("starts").len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn background_and_capture_setup() {
    need_python!();
    let (r, bytes) = Rig::with_engine("ok").await;
    r.settled(Phase::Running).await;

    // Refused by the system: nothing changes.
    *r.system.refuse_login.lock().unwrap() = true;
    let patch = |background| SettingsPatch {
        background: Some(background),
        ..Default::default()
    };
    assert!(r.tools.set_settings("probe", patch(true)).await.is_err());
    assert!(!r.tools.settings("probe").await.unwrap().background);
    *r.system.refuse_login.lock().unwrap() = false;
    r.settled(Phase::Running).await;

    let settings = r.tools.set_settings("probe", patch(true)).await.unwrap();
    assert!(settings.background);
    r.settled(Phase::Running).await;
    assert!(r.system.logins.lock().unwrap().contains_key("probe"));
    assert_eq!(r.written("starts").last().unwrap(), "");

    // The app comes back and attaches to what is running. It has a runtime of
    // its own, dropped afterwards as when it is closed: left alive beside the
    // first, it would start the engine again once the first one stops it.
    let starts = r.written("starts").len();
    let (path, base, key, system) = (
        r.dir.path().to_path_buf(),
        r.base.clone(),
        r.signer.public(),
        r.system.clone(),
    );
    tokio::task::spawn_blocking(move || {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let (again, _) = open_tools(&path, &base, key, Default::default(), system);
            again.start_engines().await;
            let until = Instant::now() + Duration::from_secs(10);
            while again.settings("probe").await.unwrap().engine.unwrap().state != Phase::Running {
                assert!(Instant::now() < until);
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        });
    })
    .await
    .unwrap();
    assert_eq!(r.system.logins.lock().unwrap().len(), 1);
    assert_eq!(r.written("starts").len(), starts);

    // Off again: the background engine is stopped and one of ours started.
    r.tools.set_settings("probe", patch(false)).await.unwrap();
    // `Running` may still describe the one being stopped, so wait for the start.
    r.until(|| {
        r.written("starts")
            .last()
            .is_some_and(|a| a == "--exit-with-stdin")
    })
    .await;
    r.settled(Phase::Running).await;
    assert!(r.system.logins.lock().unwrap().is_empty());

    // Capture: cancelled, then set up, then run from the copy.
    assert!(r.tools.capture_prompt("probe").unwrap().can_run);
    let e = r.tools.capture_apply("probe", true).await.unwrap_err();
    assert_eq!(e.code, "cancelled");
    let copies = r.dir.path().join("copies");
    std::fs::create_dir(&copies).unwrap();
    *r.system.capture_dir.lock().unwrap() = Some(copies.clone());
    r.tools.capture_apply("probe", true).await.unwrap();
    r.settled(Phase::Running).await;
    let setup = |s: ToolSettings| s.engine.unwrap().capture.setup;
    let current = r.tools.settings("probe").await.unwrap();
    assert_eq!(
        setup(current),
        crate::tools::engine::system::CaptureState::Current
    );
    assert!(r.installed("probe").unwrap().capture_setup);

    // An update leaves the copy behind, so it is asked for again.
    let next = [bytes.clone(), b"\n# 1.1.0\n".to_vec()].concat();
    r.publish(&with_engine("1.1.0", &next));
    r.serve_engine("1.1.0", &next);
    r.install("probe").await;
    r.settled(Phase::Running).await;
    assert_eq!(
        setup(r.tools.settings("probe").await.unwrap()),
        crate::tools::engine::system::CaptureState::Outdated
    );

    r.tools
        .uninstall("probe", false, false, true)
        .await
        .unwrap();
    assert!(std::fs::read_dir(&copies).unwrap().next().is_none());
    assert!(r.data().join("token").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_from_github_pass_the_same_checks() {
    need_python!();
    let (r, bytes) = Rig::with_engine("ok").await;
    let offered = || async {
        r.tools.check_updates(true).await.unwrap();
        r.installed("probe").unwrap().update_version
    };

    // Not signed by the tools key; another repository; too new for this app.
    r.release(&Signer::new(), &with_engine("1.1.0", &bytes), "a");
    assert_eq!(offered().await, None);
    let mut elsewhere = with_engine("1.2.0", &bytes);
    elsewhere["repository"] = json!("someone/else");
    r.release(&r.signer, &elsewhere, "b");
    assert_eq!(offered().await, None);
    let mut too_new = with_engine("1.3.0", &bytes);
    too_new["minAppVersion"] = json!("99.0.0");
    r.release(&r.signer, &too_new, "c");
    assert_eq!(offered().await, None);

    // A good one, newer than the catalogue's.
    let good = with_engine("2.0.0", &bytes);
    r.release(&r.signer, &good, "d");
    r.serve_engine("2.0.0", &bytes);
    assert_eq!(offered().await.as_deref(), Some("2.0.0"));
    let notes = r.hub.notifications().unwrap().items;
    assert_eq!(notes[0].title, "Name of probe 2.0.0 is available");
    // Unchanged: still offered, and announced once.
    r.api_releases.lock().unwrap().insert(
        format!("/gh-api/repos/{REPO}/releases/latest"),
        (304, String::new(), Vec::new()),
    );
    assert_eq!(offered().await.as_deref(), Some("2.0.0"));
    assert_eq!(r.hub.notifications().unwrap().items.len(), notes.len());

    let plan = r.tools.prepare("probe", None).await.unwrap();
    assert_eq!(plan.version, "2.0.0");
    assert_eq!(plan.from_version.as_deref(), Some("1.0.0"));
    assert!(!plan.needs_approval);
    let ids: Vec<Permission> = plan.permissions.iter().map(|p| p.id).collect();
    r.tools.confirm(&plan.plan_id, &ids).await.unwrap();
    assert_eq!(r.installed("probe").unwrap().version, "2.0.0");
    assert_eq!(r.installed("probe").unwrap().update_version, None);
    r.settled(Phase::Running).await;
    // Never an older one over it.
    let e = r.tools.prepare("probe", Some("1.0.0")).await.unwrap_err();
    assert_eq!(e.code, "incompatible");

    // Installs by itself when nothing new is asked, and not otherwise.
    r.tools
        .set_settings("probe", updating(UpdateMode::Install))
        .await
        .unwrap();
    r.release(&r.signer, &with_engine("2.1.0", &bytes), "e");
    r.serve_engine("2.1.0", &bytes);
    r.tools.check_updates(true).await.unwrap();
    assert_eq!(r.installed("probe").unwrap().version, "2.1.0");
    assert_eq!(
        r.tools.settings("probe").await.unwrap().updates,
        UpdateMode::Install
    );
    let mut asks_more = with_engine("2.2.0", &bytes);
    asks_more["permissions"] = json!(["engine", "notifications", "net.dns"]);
    r.release(&r.signer, &asks_more, "f");
    assert_eq!(offered().await.as_deref(), Some("2.2.0"));
    assert_eq!(r.installed("probe").unwrap().version, "2.1.0");
    r.settled(Phase::Running).await;
    r.tools.set_enabled("probe", false).await.unwrap();
}

fn updating(mode: UpdateMode) -> SettingsPatch {
    SettingsPatch {
        updates: Some(mode),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_catalogue_can_take_a_release_back() {
    need_python!();
    let (r, bytes) = Rig::with_engine("ok").await;
    let release = |version: &str| {
        r.release(&r.signer, &with_engine(version, &bytes), version);
        r.serve_engine(version, &bytes);
    };
    let check = || async {
        let _ = r.tools.check_updates(true).await;
        let tool = r.installed("probe").unwrap();
        (tool.version, tool.update_version)
    };
    let at = |version: &str| (version.to_string(), None);
    let catalogue = |change: &dyn Fn(&mut Store)| change(&mut r.store.lock().unwrap());

    // Offered and prepared, then withdrawn before it was confirmed.
    release("2.0.0");
    assert_eq!(check().await.1.as_deref(), Some("2.0.0"));
    let plan = r.tools.prepare("probe", None).await.unwrap();
    assert_eq!(plan.version, "2.0.0");
    catalogue(&|s| s.withdrawn = vec!["2.0.0".to_string()]);
    assert_eq!(check().await, at("1.0.0"));
    let ids: Vec<Permission> = plan.permissions.iter().map(|p| p.id).collect();
    assert!(r.tools.confirm(&plan.plan_id, &ids).await.is_err());
    assert!(r.tools.prepare("probe", Some("2.0.0")).await.is_err());
    assert_eq!(r.installed("probe").unwrap().version, "1.0.0");

    // Remembered while the catalogue cannot be reached, restarts included.
    r.tools
        .set_settings("probe", updating(UpdateMode::Install))
        .await
        .unwrap();
    catalogue(&|s| s.down = true);
    assert_eq!(check().await, at("1.0.0"));
    assert!(r.tools.prepare("probe", Some("2.0.0")).await.is_err());
    let (again, _) = open_tools(
        r.dir.path(),
        &r.base,
        r.signer.public(),
        Default::default(),
        r.system.clone(),
    );
    assert_eq!(again.list()[0].update_version, None);
    // Another release is not held back by that, nor by the outage.
    release("2.1.0");
    assert_eq!(check().await, at("2.1.0"));

    // The tool is gone from the catalogue: nothing from anywhere, and that is
    // remembered too.
    let listed = r.store.lock().unwrap().tools.remove("probe").unwrap();
    catalogue(&|s| s.down = false);
    release("2.2.0");
    assert_eq!(check().await, at("2.1.0"));
    assert!(r.tools.prepare("probe", None).await.is_err());
    assert!(r.tools.prepare("probe", Some("2.2.0")).await.is_err());
    catalogue(&|s| s.down = true);
    assert_eq!(check().await, at("2.1.0"));
    assert!(r.tools.prepare("probe", Some("2.2.0")).await.is_err());
    // A 404 carries no list, so the one from before stays.
    assert!(
        r.tools.installed().tools["probe"]
            .withdrawn
            .contains("2.0.0")
    );

    // A premium tool, signed out: not from GitHub, outage or not.
    r.store
        .lock()
        .unwrap()
        .tools
        .insert("probe".to_string(), listed);
    catalogue(&|s| (s.down, s.premium) = (false, true));
    assert_eq!(check().await, at("2.1.0"));
    catalogue(&|s| s.down = true);
    assert_eq!(check().await, at("2.1.0"));
    assert!(r.tools.prepare("probe", Some("2.2.0")).await.is_err());

    // Listed again and free: updates by itself once more.
    catalogue(&|s| (s.down, s.premium) = (false, false));
    assert_eq!(check().await, at("2.2.0"));
    r.tools.set_enabled("probe", false).await.unwrap();
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("/bin/sh")
        .args(["-c", r#"kill -0 "$1" 2>/dev/null"#, "sh", pid])
        .status()
        .unwrap()
        .success()
}

fn in_background() -> SettingsPatch {
    SettingsPatch {
        background: Some(true),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_will_not_stop_is_ended() {
    need_python!();
    let (r, _) = Rig::with_engine("stubborn").await;
    r.settled(Phase::Running).await;
    r.tools
        .set_settings("probe", in_background())
        .await
        .unwrap();
    r.until(|| r.written("starts").last().is_some_and(String::is_empty))
        .await;
    r.settled(Phase::Running).await;
    let socket = engine::endpoint(&r.data(), "probe").unwrap();
    assert!(std::os::unix::net::UnixStream::connect(&socket).is_ok());

    r.tools.set_enabled("probe", false).await.unwrap();
    r.until(|| std::os::unix::net::UnixStream::connect(&socket).is_err())
        .await;
    assert!(r.system.stopped.lock().unwrap().contains(&"probe".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unanswered_start_leaves_nothing_running() {
    need_python!();
    let (r, _) = Rig::with_engine("deaf").await;
    r.tools
        .set_settings("probe", in_background())
        .await
        .unwrap();
    // The foreground one was stopped for the change; wait for the next.
    r.until(|| r.written("starts").iter().any(String::is_empty))
        .await;
    r.until(|| r.written("pid").len() >= 2).await;
    let pid = r.written("pid")[1].clone();
    r.until(|| !alive(&pid)).await;
    r.tools.set_enabled("probe", false).await.unwrap();
    for pid in r.written("pid") {
        r.until(|| !alive(&pid)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_launch_file_only_points_at_what_is_installed() {
    need_python!();
    let (r, bytes) = Rig::with_engine("ok").await;
    r.settled(Phase::Running).await;
    let folder = std::fs::read_dir(r.dir.path().join("tools/pkg"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let program = folder.join("engine").join(asset());
    let file = r.data().join("launch.json");
    let write = |program: &std::path::Path, sha256: String| {
        let launch = engine::LaunchFile {
            tool_id: "probe".to_string(),
            program: program.to_path_buf(),
            sha256,
        };
        std::fs::write(&file, serde_json::to_vec(&launch).unwrap()).unwrap();
    };
    let start = || crate::tools::start_from_launch_file(&file, r.dir.path());
    let good = engine::sha256_hex(&bytes);

    // Not set to run in the background.
    write(&program, good.clone());
    assert!(start().is_err());
    r.tools
        .set_settings("probe", in_background())
        .await
        .unwrap();
    r.until(|| r.written("starts").last().is_some_and(String::is_empty))
        .await;
    r.settled(Phase::Running).await;

    // Another program, with its own hash, even inside the app's folder.
    let other = r.dir.path().join("other");
    std::fs::write(&other, b"other").unwrap();
    write(&other, engine::sha256_hex(b"other"));
    assert!(start().is_err());
    write(&program, engine::sha256_hex(b"other"));
    assert!(start().is_err());
    // Outside the app's folder.
    write(&program, good.clone());
    let elsewhere = tempfile::tempdir().unwrap();
    assert!(crate::tools::start_from_launch_file(&file, elsewhere.path()).is_err());

    let starts = r.written("starts").len();
    start().unwrap();
    r.until(|| r.written("starts").len() > starts).await;
    r.tools.set_enabled("probe", false).await.unwrap();
    assert!(start().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_developer_folder_brings_its_own_engine() {
    need_python!();
    let r = rig().await;
    let source = tempfile::tempdir().unwrap();
    let mut m = with_engine("1.0.0", b"placeholder");
    m["engine"]["targets"][manifest::current_target().unwrap()]["sha256"] = json!("0".repeat(64));
    std::fs::create_dir_all(source.path().join("ui")).unwrap();
    std::fs::write(source.path().join("ui/index.html"), "<p>").unwrap();
    std::fs::write(source.path().join("tool.json"), m.to_string()).unwrap();
    assert!(r.tools.prepare_dev(source.path()).is_err());
    assert_eq!(r.staged(), 0);

    fake::install(&source.path().join("engine-dev").join(asset()), "ok");
    let plan = r.tools.prepare_dev(source.path()).unwrap();
    let ids: Vec<Permission> = plan.permissions.iter().map(|p| p.id).collect();
    r.tools.confirm(&plan.plan_id, &ids).await.unwrap();
    r.settled(Phase::Running).await;
    r.tools.set_enabled("probe", false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn hosted_monitors_need_the_permission_and_a_sign_in() {
    let r = rig().await;
    r.publish(&manifest("probe", "1.0.0", &["hosted.monitors"]));
    r.install("probe").await;
    let session = r.tools.open_session("probe").unwrap().session_id;
    let e = r
        .call(&session, "hosted.list", json!({}))
        .await
        .unwrap_err();
    assert_eq!(e.code, "signed_out");
    let e = r
        .call(&session, "engine.status", json!({}))
        .await
        .unwrap_err();
    assert_eq!(e.code, "permission_denied");

    r.tools.api.test_sign_in("alice");
    for (method, input) in [
        ("hosted.delete", json!({ "id": "../me" })),
        ("hosted.put", json!({ "monitor": { "id": "1/2" } })),
        ("hosted.results", json!({ "id": "x", "from": "now" })),
    ] {
        let e = r.call(&session, method, input).await.unwrap_err();
        assert_eq!(e.code, "invalid_request", "{method}");
    }
}

/// A real engine, from an unpacked tool folder with `engine-dev/<asset>`:
/// `TEKWORKS_TEST_TOOL=<folder> cargo test -p tekworks-core real_engine -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs TEKWORKS_TEST_TOOL"]
async fn real_engine() {
    let folder = std::env::var_os("TEKWORKS_TEST_TOOL").expect("TEKWORKS_TEST_TOOL");
    let r = rig().await;
    let plan = r.tools.prepare_dev(folder.as_ref()).unwrap();
    let id = plan.tool_id.clone();
    let ids: Vec<Permission> = plan.permissions.iter().map(|p| p.id).collect();
    r.tools.confirm(&plan.plan_id, &ids).await.unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    let settings = loop {
        let settings = r.tools.settings(&id).await.unwrap();
        let engine = settings.engine.as_ref().unwrap();
        if engine.state == Phase::Running {
            break settings;
        }
        assert!(
            Instant::now() < until,
            "{:?} {:?}",
            engine.state,
            engine.error
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    println!("{}", serde_json::to_string_pretty(&settings).unwrap());
    let session = r.tools.open_session(&id).unwrap().session_id;
    let status = r.call(&session, "engine.status", json!({})).await.unwrap();
    println!("status: {status}");
    let refused = r
        .call(&session, "engine.call", json!({ "method": "no.such" }))
        .await
        .unwrap_err();
    println!("unknown method: {} {}", refused.code, refused.message);
    if let Ok(method) = std::env::var("TEKWORKS_TEST_CALL") {
        let reply = r
            .call(&session, "engine.call", json!({ "method": method }))
            .await;
        println!("{method}: {reply:?}");
    }
    r.tools.drain_engines().await;
    r.tools
        .set_settings(
            &id,
            SettingsPatch {
                background: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    println!(
        "background: {:?}",
        r.tools.settings(&id).await.unwrap().engine.unwrap().state
    );
    r.tools.set_enabled(&id, false).await.unwrap();
    let data = r.dir.path().join("tools/data").join(&id);
    for entry in std::fs::read_dir(&data).unwrap().flatten() {
        use std::os::unix::fs::PermissionsExt;
        let mode = entry.metadata().unwrap().permissions().mode() & 0o777;
        println!("{mode:o} {}", entry.file_name().to_string_lossy());
    }
}
