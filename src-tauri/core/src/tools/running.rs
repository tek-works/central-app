//! Installed tools and their engines: what runs, with which settings, and
//! what comes back from them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::engine::system::{CapturePrompt, CaptureState, System};
use super::engine::{self, Client, EngineEvent, Phase, Sink, Spec};
use super::host::Limits;
use super::manifest::Permission;
use super::{Entry, Events, Installed, InstalledTool, ToolEvent, Tools, not_installed};
use crate::data::{Alert, Hub, Severity, parse_iso};
use crate::error::{AppError, AppResult};

/// How often queued records are taken from engines.
const TAKE_EVERY: Duration = Duration::from_secs(30);
const TAKE: usize = 500;
/// Batches per data type and round; the rest waits for the next.
const BATCHES: usize = 10;
const MAX_EVENT: usize = 1024 * 1024;
const ASK: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    Off,
    #[default]
    Notify,
    Install,
}

/// What was last told to, and taken from, one engine.
pub(super) struct Drained {
    connection: u64,
    enabled: Vec<String>,
    taken: Option<Instant>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureInfo {
    /// The manifest offers a setup.
    pub offered: bool,
    /// As the engine reports; `None` while it is not running.
    pub available: Option<bool>,
    pub granted: Option<bool>,
    pub detail: String,
    pub setup: CaptureState,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub supported: bool,
    pub state: Phase,
    pub version: Option<String>,
    pub error: Option<String>,
    pub capture: CaptureInfo,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSettings {
    pub tool_id: String,
    pub enabled: bool,
    pub background: bool,
    pub updates: UpdateMode,
    pub notifications: bool,
    pub engine: Option<EngineInfo>,
    pub repository: Option<String>,
    pub update_version: Option<String>,
    /// When GitHub was last asked.
    pub checked_at: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsPatch {
    pub enabled: Option<bool>,
    pub background: Option<bool>,
    pub updates: Option<UpdateMode>,
    pub notifications: Option<bool>,
}

/// Where engines' events go.
pub(super) struct ToolSink {
    pub installed: Arc<Mutex<Installed>>,
    pub hub: Arc<Hub>,
    pub events: Events,
    pub limits: Limits,
}

impl ToolSink {
    fn allows(&self, tool_id: &str, permission: Permission) -> bool {
        self.installed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tools
            .get(tool_id)
            .is_some_and(|e| e.approved.contains(&permission))
    }

    fn alert(&self, tool_id: &str, data: &Value) -> AppResult<()> {
        #[derive(Deserialize)]
        struct Raised {
            id: String,
            time: String,
            severity: Severity,
            title: String,
            #[serde(default)]
            message: String,
            #[serde(default)]
            desktop: bool,
        }
        let raised: Raised = serde_json::from_value(data.clone())?;
        self.hub.tool(tool_id)?.engine_alert(Alert {
            id: &raised.id,
            time: parse_iso(&raised.time).unwrap_or_else(|| self.hub.now()),
            severity: raised.severity,
            title: &raised.title,
            message: &raised.message,
            desktop: raised.desktop,
        })
    }
}

impl Sink for ToolSink {
    fn event(&self, tool_id: &str, event: EngineEvent) {
        if event.name == "alert" {
            if self.allows(tool_id, Permission::Notifications)
                && self
                    .limits
                    .take(tool_id, "engine-alert", 100.0, 1.0)
                    .is_ok()
                && let Err(e) = self.alert(tool_id, &event.data)
            {
                tracing::warn!("alert from the engine of {tool_id}: {e}");
            }
            return;
        }
        if self.allows(tool_id, Permission::Engine)
            && self
                .limits
                .take(tool_id, "engine-event", 500.0, 100.0)
                .is_ok()
            && event.data.to_string().len() <= MAX_EVENT
        {
            (self.events)(ToolEvent::EngineEvent {
                tool_id: tool_id.to_string(),
                data: json!({ "event": event.name, "data": event.data }),
            });
        }
    }

    fn changed(&self, tool_id: &str) {
        (self.events)(ToolEvent::EngineChanged {
            tool_id: tool_id.to_string(),
        });
    }
}

impl Tools {
    pub(super) fn engine_data(&self, id: &str) -> PathBuf {
        self.root.join("data").join(id)
    }

    /// How to run an installed tool's engine on this computer.
    pub(super) fn spec(&self, id: &str, entry: &Entry) -> Option<Spec> {
        let declared = entry.manifest.engine.as_ref()?;
        let target = declared.here()?;

        Some(Spec {
            tool_id: id.to_string(),
            name: entry.manifest.name.clone(),
            binary: self.folder(entry).join("engine").join(&target.asset),
            sha256: entry
                .engine_sha
                .clone()
                .unwrap_or_else(|| target.sha256.clone()),
            data_dir: self.engine_data(id),
            background: entry.background,
            capture: declared.capture,
        })
    }

    fn entry(&self, id: &str) -> AppResult<Entry> {
        self.installed()
            .tools
            .get(id)
            .cloned()
            .ok_or_else(not_installed)
    }

    fn system(&self) -> Arc<dyn System> {
        self.engines.system().clone()
    }

    /// Stop the tool's engine, background or not.
    pub(super) async fn stop_engine(&self, id: &str) {
        self.engines.stop(id, &self.engine_data(id)).await;
        self.drained().remove(id);
    }

    /// Stop it and take its login item away.
    pub(super) async fn remove_engine(&self, id: &str) {
        if let Err(e) = self.system().login_remove(id) {
            tracing::warn!("could not remove the login item of {id}: {e}");
        }
        self.stop_engine(id).await;
    }

    /// Make what runs match what is installed and set. The caller holds
    /// `changes`. The error is the login item's; the engine runs regardless.
    pub(super) async fn reconcile(&self, id: &str) -> AppResult<()> {
        let wanted = {
            let installed = self.installed();
            installed.tools.get(id).and_then(|entry| {
                entry.manifest.engine.as_ref()?;
                let spec = self
                    .disabled(&installed, entry)
                    .is_none()
                    .then(|| self.spec(id, entry))
                    .flatten();
                Some(spec)
            })
        };
        let Some(spec) = wanted else {
            // No engine. One left by an earlier version has been removed.
            return Ok(());
        };
        let Some(spec) = spec else {
            self.remove_engine(id).await;
            return Ok(());
        };

        let system = self.system();
        let mut result = Ok(());
        if spec.background {
            result = self.engines.program(&spec).and_then(|program| {
                let endpoint = engine::endpoint(&spec.data_dir, id)?;
                engine::prepare_data_dir(&spec.data_dir)?;
                engine::ensure_token(&spec.data_dir)?;
                system.login_set(&spec, &program, &endpoint)
            });
        } else if system.login_exists(id) {
            // Removing it stops what it started; start again afterwards.
            self.stop_engine(id).await;
            result = system.login_remove(id);
        }
        self.engines.run(spec).await;

        result
    }

    /// At startup: run what should be running.
    pub async fn start_engines(&self) {
        let _change = self.changes.lock().await;
        let ids: Vec<String> = self.installed().tools.keys().cloned().collect();
        for id in ids {
            if let Err(e) = self.reconcile(&id).await {
                tracing::warn!("engine of {id}: {e}");
            }
        }
    }

    // ------------------------------------------------------------ Settings

    pub async fn settings(&self, id: &str) -> AppResult<ToolSettings> {
        let entry = self.entry(id)?;
        let enabled = entry.member_enabled;
        let engine = match &entry.manifest.engine {
            None => None,
            Some(declared) => {
                let spec = self.spec(id, &entry);
                let snapshot = self.engines.status(id).await;
                let setup = spec.as_ref().map_or(CaptureState::None, |s| {
                    self.system().capture_state(id, &s.sha256)
                });
                Some(EngineInfo {
                    supported: spec.is_some(),
                    state: if spec.is_some() {
                        snapshot.state
                    } else {
                        Phase::Unsupported
                    },
                    version: snapshot.version,
                    error: snapshot.error,
                    capture: CaptureInfo {
                        offered: declared.capture,
                        available: snapshot.capture.as_ref().map(|c| c.available),
                        granted: snapshot.capture.as_ref().map(|c| c.granted),
                        detail: snapshot.capture.map(|c| c.detail).unwrap_or_default(),
                        setup,
                    },
                })
            }
        };
        Ok(ToolSettings {
            tool_id: id.to_string(),
            enabled,
            background: entry.background,
            updates: entry.updates,
            notifications: !self.hub.muted(id),
            engine,
            repository: entry.manifest.repository.clone(),
            update_version: self.offered_update(&entry),
            checked_at: entry
                .github
                .checked
                .and_then(|s| i64::try_from(s).ok())
                .map(|s| crate::data::iso(s * 1000)),
        })
    }

    pub async fn set_settings(&self, id: &str, patch: SettingsPatch) -> AppResult<ToolSettings> {
        self.entry(id)?;
        if let Some(on) = patch.notifications
            && self.hub.tool(id).is_ok()
        {
            self.hub.set_muted(Some(id), !on)?;
        }
        if let Some(mode) = patch.updates {
            let _change = self.changes.lock().await;
            self.commit(|s| {
                if let Some(entry) = s.tools.get_mut(id) {
                    entry.updates = mode;
                }
            })?;
        }
        if let Some(background) = patch.background {
            self.set_background(id, background).await?;
        }
        if let Some(enabled) = patch.enabled {
            self.set_enabled(id, enabled).await?;
        }

        self.settings(id).await
    }

    async fn set_background(&self, id: &str, background: bool) -> AppResult<()> {
        let _change = self.changes.lock().await;
        let entry = self.entry(id)?;
        if entry.manifest.engine.is_none() {
            return Err(AppError::invalid(
                "Only a tool with an engine runs in the background.",
            ));
        }
        let set = |value: bool| {
            self.commit(|s| {
                if let Some(entry) = s.tools.get_mut(id) {
                    entry.background = value;
                }
            })
        };
        set(background)?;
        self.stop_engine(id).await;
        if let Err(e) = self.reconcile(id).await {
            set(entry.background)?;
            self.stop_engine(id).await;
            let _ = self.reconcile(id).await;
            return Err(e);
        }

        Ok(())
    }

    /// `tw.engine.status()`.
    pub(super) async fn engine_status(&self, id: &str, entry: &Entry) -> AppResult<Value> {
        let supported = self.spec(id, entry).is_some();
        let snapshot = self.engines.status(id).await;

        Ok(json!({
            "state": if supported { snapshot.state } else { Phase::Unsupported },
            "version": snapshot.version,
            "error": snapshot.error,
            "background": entry.background,
            "capture": snapshot.capture,
        }))
    }

    pub fn restart_engine(&self, id: &str) -> AppResult<()> {
        self.engines.restart(id)
    }

    /// "Delete local data" covers what the engine keeps.
    pub async fn delete_engine_data(&self, id: &str) -> AppResult<()> {
        if !super::manifest::valid_tool_id(id) {
            return Err(not_installed());
        }
        let _change = self.changes.lock().await;
        let dir = self.engine_data(id);
        if !dir.exists() {
            return Ok(());
        }
        self.stop_engine(id).await;
        std::fs::remove_dir_all(dir)?;
        if let Err(e) = self.reconcile(id).await {
            tracing::warn!("engine of {id}: {e}");
        }

        Ok(())
    }

    // ------------------------------------------------------------ Capture

    fn capture_spec(&self, id: &str) -> AppResult<Spec> {
        let entry = self.entry(id)?;
        self.spec(id, &entry)
            .filter(|s| s.capture)
            .ok_or_else(|| AppError::invalid("This tool does not capture packets."))
    }

    pub fn capture_prompt(&self, id: &str) -> AppResult<CapturePrompt> {
        let spec = self.capture_spec(id)?;
        Ok(self.system().capture_prompt(id, &spec.name))
    }

    /// Run the setup, or undo it. The member has read `capture_prompt`; the
    /// system asks for the password itself.
    pub async fn capture_apply(&self, id: &str, setup: bool) -> AppResult<()> {
        let spec = self.capture_spec(id)?;
        if setup {
            engine::verify(&spec.binary, &spec.sha256)?;
        }
        let system = self.system();
        let (tool, wanted) = (id.to_string(), spec.clone());
        tokio::task::spawn_blocking(move || {
            if setup {
                system.capture_setup(&wanted)
            } else {
                system.capture_remove(&tool)
            }
        })
        .await
        .map_err(|e| AppError::internal(format!("capture setup: {e}")))??;

        let _change = self.changes.lock().await;
        // The program to run changed, though nothing else did.
        self.stop_engine(id).await;
        if let Err(e) = self.reconcile(id).await {
            tracing::warn!("engine of {id}: {e}");
        }
        self.emit(ToolEvent::Changed);

        Ok(())
    }

    // ------------------------------------------------------------ Web sync

    pub(super) fn drained(&self) -> std::sync::MutexGuard<'_, HashMap<String, Drained>> {
        self.drained.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tell each running engine what may be sent, and take what it queued.
    /// Called every few seconds; records are taken every 30.
    pub async fn drain_engines(&self) {
        for (id, client) in self.engines.running() {
            if let Err(e) = self.drain(&id, &client).await {
                tracing::debug!("could not drain the engine of {id}: {e}");
            }
        }
    }

    async fn drain(&self, id: &str, client: &Client) -> AppResult<()> {
        let Ok(store) = self.hub.tool(id) else {
            // It declares nothing that could be sent.
            return Ok(());
        };
        let enabled = store.consented_types()?;
        let (tell, take) = {
            let drained = self.drained();
            let last = drained.get(id).filter(|d| d.connection == client.id());
            (
                last.is_none_or(|d| d.enabled != enabled),
                last.and_then(|d| d.taken)
                    .is_none_or(|at| at.elapsed() >= TAKE_EVERY),
            )
        };
        if tell {
            client
                .call("sync.config", json!({ "enabled": enabled }), ASK)
                .await?;
            let mut drained = self.drained();
            let taken = drained
                .get(id)
                .filter(|d| d.connection == client.id())
                .and_then(|d| d.taken);
            drained.insert(
                id.to_string(),
                Drained {
                    connection: client.id(),
                    enabled: enabled.clone(),
                    taken,
                },
            );
        }
        if !take {
            return Ok(());
        }
        if let Some(d) = self.drained().get_mut(id) {
            d.taken = Some(Instant::now());
        }

        for data_type in &enabled {
            for _ in 0..BATCHES {
                let batch = client
                    .call(
                        "sync.take",
                        json!({ "dataType": data_type, "limit": TAKE }),
                        ASK,
                    )
                    .await?;
                let records = batch["records"].as_array().map_or(&[][..], Vec::as_slice);
                if records.len() > TAKE {
                    return Err(AppError::invalid("The engine sent too many records."));
                }
                // Queued before they are acknowledged: sent twice is harmless,
                // lost is not.
                self.hub.tool(id)?.enqueue_records(data_type, records)?;
                let Some(cursor) = batch["cursor"].as_str() else {
                    break;
                };
                client
                    .call(
                        "sync.ack",
                        json!({ "dataType": data_type, "cursor": cursor }),
                        ASK,
                    )
                    .await?;
                if records.len() < TAKE {
                    break;
                }
            }
        }

        Ok(())
    }

    pub(super) fn with_engine_fields(&self, id: &str, entry: &Entry, view: &mut InstalledTool) {
        view.engine = entry.manifest.engine.is_some();
        view.capture_setup = entry.manifest.engine.as_ref().is_some_and(|e| e.capture)
            && self.engines.system().capture_installed(id);
        view.capture_copy = view
            .capture_setup
            .then(|| self.engines.system().capture_binary(id))
            .flatten()
            .map(|copy| copy.to_string_lossy().into_owned());
    }
}
