use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use tauri::{AppHandle, Emitter, Manager};

use std::sync::Arc;

use tekworks_core::api::ApiClient;
use tekworks_core::console::Console;
use tekworks_core::data::Hub;
use tekworks_core::logging::Audit;
use tekworks_core::settings::SettingsStore;
use tekworks_core::tools::engine::system::Platform;
use tekworks_core::tools::{self, ToolEvent, Tools, net::SystemResolver};
use tekworks_core::update_memory::{Launch, UpdateMemory};
use tekworks_core::window::Geometry;

pub struct AppState {
    pub version: String,
    pub data_dir: PathBuf,
    pub api: Arc<ApiClient>,
    /// Tool data, sync and notifications.
    pub hub: Arc<Hub>,
    /// Installed tools and their frames.
    pub tools: Arc<Tools>,
    /// `twc`, installed and run for the Console page.
    pub console: Console,
    /// Wakes the background cycle early.
    pub wake: tokio::sync::Notify,
    pub update_memory: UpdateMemory,
    /// What this start is, as far as updates go.
    pub launch: Launch,
    pub settings: SettingsStore,
    pub audit: Audit,
    /// Whether a tray icon exists to hide into.
    pub has_tray: AtomicBool,
    pub geometry: Mutex<Option<Geometry>>,
    /// A restored "maximised" waits for the first show: maximising a hidden
    /// window shows it on some platforms.
    pub maximize_on_show: AtomicBool,
    #[cfg(desktop)]
    pub updates: crate::commands::update::Updates,
}

impl AppState {
    pub fn build(app: &AppHandle) -> Result<Self, Box<dyn std::error::Error>> {
        let version = app.package_info().version.to_string();
        let data_dir = app.path().app_data_dir()?;
        let config_dir = app.path().app_config_dir()?;

        std::fs::create_dir_all(&data_dir)?;

        let settings = SettingsStore::load(config_dir.join("settings.json"));
        let audit = Audit::new(data_dir.join("logs/activity.log"), settings.get().logging);
        let base = tekworks_core::base::api_base();
        let api = Arc::new(ApiClient::new(base, &version, &data_dir)?);
        let events = app.clone();
        let hub = Arc::new(Hub::open(
            &tekworks_core::data::database_path(&data_dir, base),
            api.clone(),
            move |event| crate::notify::deliver(&events, event),
        )?);
        let events = app.clone();
        let tools = Arc::new(Tools::open(
            tools::Config {
                root: tools::tools_root(&data_dir, base),
                public_key: tools_key().to_string(),
                app_version: version.clone(),
                frame_origin: crate::frames::origin().to_string(),
                releases: Default::default(),
                system: Arc::new(Platform {
                    scope: tekworks_core::base::scope(base),
                }),
                timing: Default::default(),
            },
            api.clone(),
            hub.clone(),
            Arc::new(SystemResolver),
            move |event| tool_event(&events, event),
        )?);
        // The release key `build.rs` compiles in, the one updates are checked with.
        let console = Console::new(
            data_dir.join("console"),
            option_env!("TEKWORKS_UPDATER_PUBKEY"),
            &version,
        )?;
        let update_memory = UpdateMemory::load(data_dir.join("update.json"));
        let launch = update_memory.launched(&version, now_ms());

        Ok(Self {
            version,
            data_dir,
            api,
            hub,
            tools,
            console,
            wake: Default::default(),
            update_memory,
            launch,
            settings,
            audit,
            has_tray: AtomicBool::new(false),
            geometry: Mutex::new(None),
            maximize_on_show: AtomicBool::new(false),
            #[cfg(desktop)]
            updates: Default::default(),
        })
    }
}

/// The key tool packages must be signed with: not the updater's. A build-time
/// `TEKWORKS_TOOLS_PUBKEY` replaces it.
fn tools_key() -> &'static str {
    option_env!("TEKWORKS_TOOLS_PUBKEY")
        .filter(|k| !k.trim().is_empty())
        .unwrap_or(include_str!("../tools.pub"))
}

fn tool_event(app: &AppHandle, event: ToolEvent) {
    let _ = match event {
        ToolEvent::Changed => app.emit("tools-changed", ()),
        ToolEvent::MonitorsChanged => app.emit("tool-monitors-changed", ()),
        ToolEvent::MonitorResult { tool_id, data } => app.emit(
            "tool-event",
            serde_json::json!({
                "toolId": tool_id, "sessionId": null, "event": "monitor-result", "data": data,
            }),
        ),
        ToolEvent::ScanProgress {
            tool_id,
            session_id,
            data,
        } => app.emit(
            "tool-event",
            serde_json::json!({
                "toolId": tool_id, "sessionId": session_id, "event": "scan-progress", "data": data,
            }),
        ),
        ToolEvent::EngineEvent { tool_id, data } => app.emit(
            "tool-event",
            serde_json::json!({
                "toolId": tool_id, "sessionId": null, "event": "engine-event", "data": data,
            }),
        ),
        ToolEvent::EngineChanged { tool_id } => app.emit(
            "tool-engine-changed",
            serde_json::json!({ "toolId": tool_id }),
        ),
        ToolEvent::CaptureRequest { tool_id } => app.emit(
            "tool-capture-request",
            serde_json::json!({ "toolId": tool_id }),
        ),
        ToolEvent::SyncRequest { tool_id } => app.emit(
            "tool-sync-request",
            serde_json::json!({ "toolId": tool_id }),
        ),
    };
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Run something that may change the session, and emit `auth-changed` if it did.
pub async fn watching_auth<T>(
    app: &AppHandle,
    state: &AppState,
    work: impl Future<Output = T>,
) -> T {
    let before = state.api.status();
    let out = work.await;
    let after = state.api.status();

    if before.differs(&after) {
        let _ = app.emit("auth-changed", after);
        // Another member (or none): what is listed and sent changes with it.
        let _ = app.emit("notifications-changed", ());
        let _ = app.emit("data-changed", ());
        state.wake.notify_one();
    }

    out
}
