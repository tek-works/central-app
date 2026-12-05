//! Installed tools: catalogue, install and removal, approval, and the sessions
//! their frames run in. See docs/tools-contract.md.
//!
//! The rules:
//! - Nothing is read from a package before its signature is checked.
//! - What the member approves is read from that checked package, and the
//!   approval must repeat exactly what was shown.
//! - Installing is one rename: `installed.json` says which folder is the tool,
//!   so a failure anywhere leaves the old version or nothing.
//! - A frame is a session. Rust decides which tool a session is and what it may
//!   do, on every call.

pub mod catalogue;
pub mod engine;
mod host;
mod hosted;
pub mod manifest;
mod monitors;
pub mod net;
pub mod package;
pub mod releases;
mod running;
pub mod scan;
mod serve;
mod updates;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine as _;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub use catalogue::{Access, Article, ArticleSummary, CatalogueDetail, CatalogueTool, Paged};
pub use host::Outcome;
pub use running::{CaptureInfo, EngineInfo, SettingsPatch, ToolSettings, UpdateMode};
pub use serve::FrameResponse;

use crate::api::ApiClient;
use crate::data::Hub;
use crate::error::{AppError, AppResult};
use engine::system::System;
use engine::{Engines, Timing};
use manifest::{Manifest, Permission, PermissionInfo, describe, valid_tool_id};
use package::ToolsKey;
use releases::Releases;

const PLAN_LIFE: Duration = Duration::from_secs(10 * 60);
const MAX_PLANS: usize = 4;
const MAX_SESSIONS: usize = 32;

/// What the shell is told.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolEvent {
    /// Installed tools, or what they may do, changed.
    Changed,
    /// Only the number of some tool's enabled monitors changed.
    MonitorsChanged,
    /// News of a scan, for the one page that started it.
    ScanProgress {
        tool_id: String,
        session_id: String,
        data: Value,
    },
    MonitorResult {
        tool_id: String,
        data: Value,
    },
    /// A tool asked for web sync; the app's own prompt answers.
    SyncRequest {
        tool_id: String,
    },
    /// An engine said something, for that tool's open pages.
    EngineEvent {
        tool_id: String,
        data: Value,
    },
    /// An engine started, stopped or failed.
    EngineChanged {
        tool_id: String,
    },
    /// A tool asked for capture setup; the app's own prompt answers.
    CaptureRequest {
        tool_id: String,
    },
}

type Events = Arc<dyn Fn(ToolEvent) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DisabledReason {
    Member,
    TargetMissing,
    TargetVersion,
    Access,
    AppTooOld,
    Broken,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledTool {
    pub id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub author: String,
    pub icon: Option<String>,
    pub access: Access,
    pub enabled: bool,
    pub disabled_reason: Option<DisabledReason>,
    pub permissions: Vec<PermissionInfo>,
    pub addon_for: Option<String>,
    pub addons: Vec<String>,
    pub update_version: Option<String>,
    pub dev: bool,
    pub monitors: usize,
    pub category: Option<String>,
    /// It runs a program on this computer.
    pub engine: bool,
    /// Capture setup is in place, so removal can be offered.
    pub capture_setup: bool,
    /// Linux: the copy that has the capture rights. `None` while
    /// `capture_setup` is set: the setup is for the whole computer (macOS).
    pub capture_copy: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanAddon {
    pub target_id: String,
    pub target_name: String,
    pub combined_permissions: Vec<PermissionInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEngine {
    /// Bytes still to download, for this computer.
    pub size: u64,
    pub capture: bool,
    /// The installed version ran no program.
    pub is_new: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlan {
    pub plan_id: String,
    pub tool_id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub author: String,
    pub from_version: Option<String>,
    pub dev: bool,
    pub size: u64,
    pub permissions: Vec<PermissionInfo>,
    pub new_permissions: Vec<Permission>,
    pub needs_approval: bool,
    pub addon: Option<PlanAddon>,
    pub addons_affected: Vec<Named>,
    pub data_types: Vec<manifest::DataType>,
    pub web_support: bool,
    pub category: Option<String>,
    pub engine: Option<PlanEngine>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSession {
    pub session_id: String,
    pub tool_id: String,
    pub url: String,
}

/// What the Windows login item runs. The launch file is only a pointer: the
/// program, its hash and the settings come from what is installed, and only a
/// tool still meant to run in the background is started.
pub fn start_from_launch_file(file: &Path, app_data: &Path) -> AppResult<()> {
    let outside = || AppError::invalid("That launch file is not the app's.");
    if !std::fs::canonicalize(file)?.starts_with(std::fs::canonicalize(app_data)?)
        || file.file_name().is_none_or(|n| n != "launch.json")
    {
        return Err(outside());
    }
    // The folders as the app spelled them (a canonical Windows path reads
    // differently, a share's most of all), so the endpoint's name matches.
    let data_dir = file.parent().ok_or_else(outside)?;
    let root = data_dir
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "data"))
        .and_then(Path::parent)
        .ok_or_else(outside)?;
    let launch: engine::LaunchFile = serde_json::from_slice(&std::fs::read(file)?)?;
    let installed: Installed =
        serde_json::from_slice(&std::fs::read(root.join("installed.json"))?)?;
    let entry = installed
        .tools
        .get(&launch.tool_id)
        .filter(|e| e.member_enabled && !e.lapsed && e.background)
        .filter(|_| data_dir.file_name().is_some_and(|n| n == &*launch.tool_id))
        .ok_or_else(outside)?;
    let declared = entry.manifest.engine.as_ref().ok_or_else(outside)?;
    let target = declared.here().ok_or_else(outside)?;
    // Only a debug build takes a developer folder's hash for the manifest's.
    let sha256 = entry
        .engine_sha
        .clone()
        .filter(|_| cfg!(debug_assertions))
        .unwrap_or_else(|| target.sha256.clone());
    let binary = root
        .join("pkg")
        .join(&entry.folder)
        .join("engine")
        .join(&target.asset);
    if launch.sha256 != sha256
        || std::fs::canonicalize(&launch.program)? != std::fs::canonicalize(&binary)?
    {
        return Err(outside());
    }

    engine::start_detached(&engine::Spec {
        tool_id: launch.tool_id.clone(),
        name: entry.manifest.name.clone(),
        binary,
        sha256,
        data_dir: data_dir.to_path_buf(),
        background: true,
        capture: false,
    })
}

/// One line of `installed.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    manifest: Manifest,
    /// Folder under `pkg/`.
    folder: String,
    approved: BTreeSet<Permission>,
    #[serde(default = "yes")]
    member_enabled: bool,
    /// The server said this member may no longer use it.
    #[serde(default)]
    lapsed: bool,
    #[serde(default)]
    access: Access,
    #[serde(default)]
    update_version: Option<String>,
    /// Developer mode: the folder it was copied from. Debug builds only.
    #[serde(default)]
    dev_source: Option<PathBuf>,
    /// Developer mode only: what the unsigned engine hashed to when loaded.
    /// Anything else is checked against the signed manifest.
    #[serde(default)]
    engine_sha: Option<String>,
    /// Keep the engine running while the app is closed.
    #[serde(default)]
    background: bool,
    #[serde(default)]
    updates: UpdateMode,
    #[serde(default)]
    github: updates::Releases,
    /// The catalogue's last word, kept for when it cannot be reached: it no
    /// longer has the tool, or took these versions back.
    #[serde(default)]
    delisted: bool,
    #[serde(default)]
    withdrawn: BTreeSet<String>,
    /// It said the signed-in member may have this premium tool.
    #[serde(default)]
    entitled: bool,
    /// The update already announced.
    #[serde(default)]
    notified: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Installed {
    tools: BTreeMap<String, Entry>,
}

struct Plan {
    entry: Entry,
    staged: PathBuf,
    public: InstallPlan,
    made: Instant,
}

#[derive(Debug, Clone)]
struct Session {
    tool_id: String,
    folder: String,
    /// Add-ons loaded into this frame: `(id, folder)`.
    addons: Vec<(String, String)>,
    made: Instant,
    /// Dropped with the session, which is how what it has running learns of it.
    closed: Arc<tokio::sync::watch::Sender<()>>,
}

pub struct Config {
    /// Where installed tools live.
    pub root: PathBuf,
    /// `src-tauri/tools.pub`, or the build-time override.
    pub public_key: String,
    pub app_version: String,
    /// The origin the custom protocol has on this platform.
    pub frame_origin: String,
    /// Where updates and engines are downloaded from.
    pub releases: releases::Source,
    pub system: Arc<dyn System>,
    pub timing: Timing,
}

pub struct Tools {
    root: PathBuf,
    key: Option<ToolsKey>,
    app_version: Version,
    frame_origin: String,
    api: Arc<ApiClient>,
    hub: Arc<Hub>,
    resolver: Arc<dyn net::Resolver>,
    installed: Arc<Mutex<Installed>>,
    engines: Engines,
    releases: Releases,
    drained: Mutex<HashMap<String, running::Drained>>,
    /// One update check at a time.
    checking: tokio::sync::Mutex<()>,
    plans: Mutex<HashMap<String, Plan>>,
    sessions: Mutex<HashMap<String, Session>>,
    /// One change to what is installed at a time; monitor results are written
    /// under it too, so nothing lands after a tool's data was deleted.
    changes: tokio::sync::Mutex<()>,
    limits: host::Limits,
    events: Events,
    /// Each installed folder's icon as a `data:` URL. A folder never changes.
    icons: Mutex<HashMap<String, Option<String>>>,
    /// Set if the platform's webview cannot keep a tool in its frame.
    no_sandbox: std::sync::atomic::AtomicBool,
}

/// Where installed tools live; other API bases get their own, like the data.
pub fn tools_root(data_dir: &Path, base: &str) -> PathBuf {
    data_dir.join(match crate::base::scope(base) {
        Some(scope) => format!("tools-{scope}"),
        None => "tools".to_string(),
    })
}

fn random_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn not_installed() -> AppError {
    AppError::new("not_found", "That tool is not installed.")
}

fn out_of_date() -> AppError {
    AppError::new("not_found", "This tool page is out of date. Reopen it.")
}

fn incompatible(message: impl Into<String>) -> AppError {
    AppError::new("incompatible", message)
}

impl Tools {
    pub fn open(
        config: Config,
        api: Arc<ApiClient>,
        hub: Arc<Hub>,
        resolver: Arc<dyn net::Resolver>,
        events: impl Fn(ToolEvent) + Send + Sync + 'static,
    ) -> AppResult<Self> {
        let app_version = Version::parse(&config.app_version)
            .map_err(|e| AppError::internal(format!("app version: {e}")))?;
        let key = ToolsKey::parse(&config.public_key);
        if key.is_none() {
            tracing::error!("no usable tools key: nothing can be installed");
        }
        std::fs::create_dir_all(config.root.join("pkg"))?;
        let _ = std::fs::remove_dir_all(config.root.join("staging"));
        std::fs::create_dir_all(config.root.join("staging"))?;

        let state_file = config.root.join("installed.json");
        let (mut installed, readable) = match std::fs::read(&state_file) {
            Ok(bytes) => match serde_json::from_slice::<Installed>(&bytes) {
                Ok(state) => (state, true),
                Err(e) => {
                    tracing::error!("the list of installed tools is damaged: {e}");
                    let _ = std::fs::rename(&state_file, state_file.with_extension("damaged"));
                    (Installed::default(), false)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Installed::default(), true),
            Err(e) => return Err(e.into()),
        };

        // A release build runs signed packages only, whatever a debug build
        // left in the same place.
        if !cfg!(debug_assertions) {
            installed.tools.retain(|_, e| e.dev_source.is_none());
        }

        // Folders nothing points at: an interrupted install or removal.
        if readable {
            let kept: BTreeSet<&str> = installed
                .tools
                .values()
                .map(|e| e.folder.as_str())
                .collect();
            for found in std::fs::read_dir(config.root.join("pkg"))?.flatten() {
                if !found.file_name().to_str().is_some_and(|n| kept.contains(n)) {
                    let _ = std::fs::remove_dir_all(found.path());
                }
            }
        }

        // Only the signed manifest vouches for an engine in a release build.
        if !cfg!(debug_assertions) {
            for entry in installed.tools.values_mut() {
                entry.engine_sha = None;
            }
        }

        let installed = Arc::new(Mutex::new(installed));
        let events: Events = Arc::new(events);
        let sink = Arc::new(running::ToolSink {
            installed: installed.clone(),
            hub: hub.clone(),
            events: events.clone(),
            limits: Default::default(),
        });
        let tools = Self {
            root: config.root,
            key,
            app_version,
            frame_origin: config.frame_origin,
            api,
            hub,
            resolver,
            installed,
            engines: Engines::new(config.system, sink, config.timing),
            releases: Releases::new(config.releases, &config.app_version)?,
            drained: Default::default(),
            checking: Default::default(),
            plans: Default::default(),
            sessions: Default::default(),
            changes: Default::default(),
            limits: Default::default(),
            events,
            icons: Default::default(),
            no_sandbox: Default::default(),
        };

        let entries: Vec<Entry> = tools.installed().tools.values().cloned().collect();
        for entry in entries {
            if let Some(declaration) = entry.manifest.declaration()
                && let Err(e) = tools.hub.register(declaration)
            {
                tracing::error!("could not register {}: {e}", entry.manifest.id);
            }
        }

        Ok(tools)
    }

    fn installed(&self) -> MutexGuard<'_, Installed> {
        self.installed.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn plans(&self) -> MutexGuard<'_, HashMap<String, Plan>> {
        self.plans.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<String, Session>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn emit(&self, event: ToolEvent) {
        (self.events)(event);
    }

    fn folder(&self, entry: &Entry) -> PathBuf {
        self.root.join("pkg").join(&entry.folder)
    }

    /// Change what is installed: on disk first, in one rename.
    fn commit<T>(&self, change: impl FnOnce(&mut Installed) -> T) -> AppResult<T> {
        let mut installed = self.installed();
        let mut next = Installed {
            tools: installed.tools.clone(),
        };
        let out = change(&mut next);
        crate::fsx::write_private(
            &self.root.join("installed.json"),
            &serde_json::to_vec_pretty(&next)?,
        )?;
        *installed = next;

        Ok(out)
    }

    // ------------------------------------------------------------ State

    /// Why an installed tool or add-on cannot run now.
    fn disabled(&self, installed: &Installed, entry: &Entry) -> Option<DisabledReason> {
        if !entry.member_enabled {
            return Some(DisabledReason::Member);
        }
        if entry.manifest.min_app_version > self.app_version {
            return Some(DisabledReason::AppTooOld);
        }
        if entry.lapsed {
            return Some(DisabledReason::Access);
        }
        if !self.folder(entry).join("tool.json").is_file() {
            return Some(DisabledReason::Broken);
        }
        let addon = entry.manifest.addon.as_ref()?;
        match installed.tools.get(&addon.target) {
            Some(target) if target.manifest.addon.is_none() => {
                if !addon.target_versions.contains(&target.manifest.version) {
                    Some(DisabledReason::TargetVersion)
                } else if self.disabled(installed, target).is_some() {
                    Some(DisabledReason::TargetMissing)
                } else {
                    None
                }
            }
            _ => Some(DisabledReason::TargetMissing),
        }
    }

    /// The tool, if it is installed, is not an add-on and may run.
    fn runnable(&self, installed: &Installed, id: &str) -> AppResult<Entry> {
        let entry = installed
            .tools
            .get(id)
            .filter(|e| e.manifest.addon.is_none())
            .ok_or_else(not_installed)?;
        if self.disabled(installed, entry).is_some() {
            return Err(AppError::new("tool_disabled", "That tool is turned off."));
        }

        Ok(entry.clone())
    }

    /// Add-ons that would load into `target` now.
    fn active_addons(&self, installed: &Installed, target: &str) -> Vec<(String, Entry)> {
        installed
            .tools
            .iter()
            .filter(|(_, e)| {
                e.manifest
                    .addon
                    .as_ref()
                    .is_some_and(|a| a.target == target)
                    && self.disabled(installed, e).is_none()
            })
            .map(|(id, e)| (id.clone(), e.clone()))
            .collect()
    }

    fn icon(&self, entry: &Entry) -> Option<String> {
        self.icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(entry.folder.clone())
            .or_insert_with(|| {
                let bytes = std::fs::read(self.folder(entry).join("icon.png")).ok()?;
                bytes.starts_with(b"\x89PNG\r\n\x1a\n").then(|| {
                    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                    format!("data:image/png;base64,{data}")
                })
            })
            .clone()
    }

    fn view(&self, installed: &Installed, id: &str, entry: &Entry) -> InstalledTool {
        let reason = self.disabled(installed, entry);
        let icon = self.icon(entry);
        let monitors = self.enabled_monitors(id).unwrap_or(0);

        let mut view = InstalledTool {
            id: id.to_string(),
            name: entry.manifest.name.clone(),
            version: entry.manifest.version.to_string(),
            summary: entry.manifest.summary.clone(),
            author: entry.manifest.author.clone(),
            category: entry.manifest.category.clone(),
            icon,
            access: entry.access,
            enabled: reason.is_none(),
            disabled_reason: reason,
            permissions: describe(&entry.approved),
            addon_for: entry.manifest.addon.as_ref().map(|a| a.target.clone()),
            addons: installed
                .tools
                .iter()
                .filter(|(_, e)| e.manifest.addon.as_ref().is_some_and(|a| a.target == id))
                .map(|(id, _)| id.clone())
                .collect(),
            update_version: self.offered_update(entry),
            dev: entry.dev_source.is_some(),
            monitors,
            engine: false,
            capture_setup: false,
            capture_copy: None,
        };
        self.with_engine_fields(id, entry, &mut view);

        view
    }

    pub fn list(&self) -> Vec<InstalledTool> {
        let installed = self.installed();
        // Forget the icons of folders that are gone.
        self.icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|folder, _| installed.tools.values().any(|e| e.folder == *folder));
        installed
            .tools
            .iter()
            .map(|(id, e)| self.view(&installed, id, e))
            .collect()
    }

    // ------------------------------------------------------------ Catalogue

    fn catalogue_view(&self, summary: &catalogue::Summary) -> CatalogueTool {
        let installed = self.installed();
        let current = installed
            .tools
            .get(&summary.id)
            .map(|e| e.manifest.version.to_string());
        let target = summary
            .addon_for
            .as_ref()
            .and_then(|t| installed.tools.get(t))
            .map(|e| e.manifest.name.clone());

        catalogue::tool_view(
            self.api.base(),
            &self.app_version.to_string(),
            summary,
            current.as_deref(),
            target,
        )
    }

    pub async fn discover(
        &self,
        cursor: Option<&str>,
        query: Option<&str>,
    ) -> AppResult<Paged<CatalogueTool>> {
        let catalogue::List { items, next_cursor } =
            catalogue::tools(&self.api, cursor, query).await?;

        Ok(Paged {
            items: items.iter().map(|s| self.catalogue_view(s)).collect(),
            next_cursor,
        })
    }

    pub async fn discover_tool(&self, id: &str) -> AppResult<CatalogueDetail> {
        let (detail, _) = catalogue::tool(&self.api, id).await?;

        Ok(CatalogueDetail {
            tool: self.catalogue_view(&detail.summary),
            versions: detail
                .versions
                .iter()
                .map(catalogue::version_view)
                .collect(),
            description: detail.description,
        })
    }

    pub async fn repo_url(&self, id: &str) -> AppResult<String> {
        let (detail, _) = catalogue::tool(&self.api, id).await?;

        catalogue::repo_url(&detail.summary)
            .ok_or_else(|| AppError::new("not_found", "That tool has no repository."))
    }

    // ------------------------------------------------------------ Installing

    /// Download and check a version, and say what installing it would mean.
    /// Nothing is installed. For an installed tool with a repository, the
    /// version may come from its GitHub releases.
    pub async fn prepare(&self, id: &str, version: Option<&str>) -> AppResult<InstallPlan> {
        let found = catalogue::tool(&self.api, id).await;
        let released = {
            let _change = self.changes.lock().await;
            if self.remember(id, &found)?
                && let Err(e) = self.reconcile(id).await
            {
                tracing::warn!("engine of {id}: {e}");
            }
            self.installed()
                .tools
                .get(id)
                .and_then(|e| self.released(e))
        };
        if let Some(released) = released {
            let listed = found.as_ref().ok().map(|(detail, _)| detail);
            let from_github = match (version, listed) {
                (Some(wanted), listed) => {
                    wanted == released
                        && listed.is_none_or(|d| {
                            !d.versions.iter().any(|v| v.version == wanted)
                                && d.summary.latest.version != wanted
                        })
                }
                (None, Some(detail)) => catalogue::newer(&released, &detail.summary.latest.version),
                (None, None) => true,
            };
            if from_github {
                return self.prepare_release(id, &released).await;
            }
        }

        let (detail, _) = found?;
        let summary = &detail.summary;
        let wanted = version.unwrap_or(&summary.latest.version);
        let found = detail
            .versions
            .iter()
            .chain([&summary.latest])
            .find(|v| v.version == wanted)
            .ok_or_else(|| AppError::new("not_found", "That version is not published."))?;
        let wanted = Version::parse(wanted)
            .map_err(|_| AppError::new("server_error", "Unexpected response."))?;

        self.refuse_downgrade(id, &wanted)?;
        if summary.access == Access::Premium && !summary.entitled {
            return Err(AppError::new(
                "forbidden",
                "This is a premium tool and your account does not include it.",
            ));
        }
        if found.size > package::MAX_PACKED {
            return Err(AppError::new("bad_package", "The package is too large."));
        }

        let bytes =
            catalogue::package(&self.api, id, &wanted.to_string(), package::MAX_PACKED).await?;
        self.check_signature(&bytes, &found.signature, &found.sha256)?;

        let staged = self.root.join("staging").join(random_id());
        let (manifest, size) = package::unpack(&bytes, &staged)?;
        // The signature says TekWorks made these bytes; this says they are the
        // ones asked for, not another tool or an older release served instead.
        if manifest.id != id || manifest.version != wanted {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(AppError::new(
                "bad_package",
                "The server sent a different tool or version than was asked for.",
            ));
        }

        self.plan(manifest, staged, size, summary.access, None)
    }

    fn check_signature(&self, bytes: &[u8], signature: &str, sha256: &str) -> AppResult<()> {
        let key = self.key.as_ref().ok_or_else(|| {
            AppError::new("bad_signature", "This build cannot check tool signatures.")
        })?;
        key.verify(bytes, signature)?;

        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if !sha256.is_empty() && !digest.eq_ignore_ascii_case(sha256) {
            return Err(AppError::new("bad_package", "The download is damaged."));
        }

        Ok(())
    }

    /// Developer mode: the same plan from an unpacked folder. Not in release
    /// builds, which have no unsigned path.
    #[cfg(any(test, debug_assertions))]
    pub fn prepare_dev(&self, source: &Path) -> AppResult<InstallPlan> {
        let staged = self.root.join("staging").join(random_id());
        let (manifest, size) = package::copy_folder(source, &staged)?;
        let engine_sha = match copy_dev_engine(&manifest, source, &staged) {
            Ok(sha) => sha,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staged);
                return Err(e);
            }
        };

        let plan = self.plan(
            manifest,
            staged,
            size,
            Access::Free,
            Some(source.to_path_buf()),
        )?;
        if let Some(planned) = self.plans().get_mut(&plan.plan_id) {
            planned.entry.engine_sha = engine_sha;
        }

        Ok(plan)
    }

    /// Reread a developer-mode folder. Asking for more needs a new approval.
    #[cfg(any(test, debug_assertions))]
    pub async fn reload_dev(&self, id: &str) -> AppResult<Vec<InstalledTool>> {
        let (source, approved) = {
            let installed = self.installed();
            let entry = installed.tools.get(id).ok_or_else(not_installed)?;
            let source = entry
                .dev_source
                .clone()
                .ok_or_else(|| AppError::invalid("That is not a developer-mode tool."))?;
            (source, entry.approved.clone())
        };
        let plan = self.prepare_dev(&source)?;

        if plan.tool_id != id || !plan.new_permissions.is_empty() {
            self.cancel(&plan.plan_id);
            return Err(AppError::new(
                "permission_denied",
                "The tool now asks for more. Load it again to approve that.",
            ));
        }
        let permissions: Vec<Permission> = plan
            .permissions
            .iter()
            .map(|p| p.id)
            .filter(|p| approved.contains(p))
            .collect();
        self.confirm(&plan.plan_id, &permissions).await
    }

    fn refuse_downgrade(&self, id: &str, version: &Version) -> AppResult<()> {
        let installed = self.installed();
        match installed.tools.get(id) {
            Some(entry) if entry.dev_source.is_none() && entry.manifest.version > *version => {
                Err(incompatible(format!(
                    "Version {} is installed; an older one is never put over it.",
                    entry.manifest.version
                )))
            }
            _ => Ok(()),
        }
    }

    /// Whether `manifest` can be installed over what is there now, and what the
    /// member must be told.
    fn assess(
        &self,
        manifest: &Manifest,
        dev: bool,
    ) -> AppResult<(Option<String>, Option<PlanAddon>, Vec<Named>)> {
        if manifest.min_app_version > self.app_version {
            return Err(incompatible(format!(
                "This needs TekWorks Central {} or newer.",
                manifest.min_app_version
            )));
        }
        if let Some(declaration) = manifest.declaration() {
            declaration.validate()?;
        }
        if manifest.engine.as_ref().is_some_and(|e| e.here().is_none()) {
            return Err(incompatible(format!(
                "{} is not available for this system.",
                manifest.name
            )));
        }
        if !dev {
            self.refuse_downgrade(&manifest.id, &manifest.version)?;
            self.refuse_withdrawn(&manifest.id, &manifest.version)?;
        }

        let installed = self.installed();
        let current = installed.tools.get(&manifest.id);
        if let Some(current) = current {
            let target = |m: &Manifest| m.addon.as_ref().map(|a| a.target.clone());
            if target(&current.manifest) != target(manifest) {
                return Err(AppError::new(
                    "bad_package",
                    "This update would change what the tool is. Uninstall it first.",
                ));
            }
        }

        let addon = match &manifest.addon {
            None => None,
            Some(addon) => {
                let target = installed
                    .tools
                    .get(&addon.target)
                    .filter(|t| t.manifest.addon.is_none())
                    .ok_or_else(|| {
                        incompatible(format!("Install the tool \"{}\" first.", addon.target))
                    })?;
                if !addon.target_versions.contains(&target.manifest.version) {
                    return Err(incompatible(format!(
                        "This add-on does not work with {} {}.",
                        target.manifest.name, target.manifest.version
                    )));
                }
                if !addon.uses.iter().all(|used| {
                    target
                        .manifest
                        .extension_points
                        .iter()
                        .any(|p| p.id == *used)
                }) {
                    return Err(incompatible(format!(
                        "{} does not offer what this add-on extends.",
                        target.manifest.name
                    )));
                }
                // Results are the target's data, so it must declare them.
                if manifest.permissions.contains(&Permission::Monitors)
                    && !target.approved.contains(&Permission::Monitors)
                {
                    return Err(incompatible(format!(
                        "{} does not run scheduled checks.",
                        target.manifest.name
                    )));
                }
                let mut combined = target.approved.clone();
                combined.extend(manifest.permission_set());
                // Other add-ons of the same tool share the frame as well.
                for (id, other) in &installed.tools {
                    if *id != manifest.id
                        && other
                            .manifest
                            .addon
                            .as_ref()
                            .is_some_and(|a| a.target == addon.target)
                    {
                        combined.extend(other.approved.iter().copied());
                    }
                }
                Some(PlanAddon {
                    target_id: addon.target.clone(),
                    target_name: target.manifest.name.clone(),
                    combined_permissions: describe(&combined),
                })
            }
        };

        let affected = installed
            .tools
            .iter()
            .filter(|(_, e)| {
                e.manifest
                    .addon
                    .as_ref()
                    .is_some_and(|a| a.target == manifest.id)
            })
            .map(|(id, e)| Named {
                id: id.clone(),
                name: e.manifest.name.clone(),
            })
            .collect();

        Ok((
            current.map(|e| e.manifest.version.to_string()),
            addon,
            affected,
        ))
    }

    fn plan(
        &self,
        manifest: Manifest,
        staged: PathBuf,
        size: u64,
        access: Access,
        dev_source: Option<PathBuf>,
    ) -> AppResult<InstallPlan> {
        let (from_version, addon, addons_affected) =
            match self.assess(&manifest, dev_source.is_some()) {
                Ok(found) => found,
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&staged);
                    return Err(e);
                }
            };
        let current = self.installed().tools.get(&manifest.id).cloned();
        let approved_before = current
            .as_ref()
            .map(|e| e.approved.clone())
            .unwrap_or_default();
        let engine = manifest.engine.as_ref().and_then(|e| {
            Some(PlanEngine {
                size: if dev_source.is_some() {
                    0
                } else {
                    e.here()?.size
                },
                capture: e.capture,
                is_new: current.as_ref().is_none_or(|c| c.manifest.engine.is_none()),
            })
        });
        let permissions = manifest.permission_set();
        let new_permissions: Vec<Permission> =
            permissions.difference(&approved_before).copied().collect();
        let plan_id = random_id();
        let public = InstallPlan {
            plan_id: plan_id.clone(),
            tool_id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.to_string(),
            summary: manifest.summary.clone(),
            author: manifest.author.clone(),
            needs_approval: from_version.is_none() || !new_permissions.is_empty(),
            from_version,
            dev: dev_source.is_some(),
            size,
            permissions: describe(&permissions),
            new_permissions,
            addon,
            addons_affected,
            data_types: manifest.data.types.clone(),
            web_support: manifest.data.web,
            category: manifest.category.clone(),
            engine,
        };
        let entry = Entry {
            folder: random_id(),
            approved: permissions,
            member_enabled: true,
            lapsed: false,
            access,
            update_version: None,
            dev_source,
            engine_sha: None,
            background: false,
            updates: Default::default(),
            github: Default::default(),
            delisted: false,
            withdrawn: Default::default(),
            entitled: false,
            notified: None,
            manifest,
        };

        let mut plans = self.plans();
        plans.retain(|_, p| {
            let keep = p.made.elapsed() < PLAN_LIFE && p.public.tool_id != public.tool_id;
            if !keep {
                let _ = std::fs::remove_dir_all(&p.staged);
            }
            keep
        });
        while plans.len() >= MAX_PLANS {
            let oldest = plans
                .iter()
                .min_by_key(|(_, p)| p.made)
                .map(|(id, _)| id.clone());
            if let Some(old) = oldest.and_then(|id| plans.remove(&id)) {
                let _ = std::fs::remove_dir_all(old.staged);
            }
        }
        plans.insert(
            plan_id,
            Plan {
                entry,
                staged,
                public: public.clone(),
                made: Instant::now(),
            },
        );

        Ok(public)
    }

    pub fn cancel(&self, plan_id: &str) {
        if let Some(plan) = self.plans().remove(plan_id) {
            let _ = std::fs::remove_dir_all(plan.staged);
        }
    }

    /// Take the plan out, if what was shown is what it asks.
    fn take_plan(&self, plan_id: &str, permissions: &[Permission]) -> AppResult<Plan> {
        let expired = || {
            AppError::new(
                "not_found",
                "That install request has expired. Start it again.",
            )
        };
        let mut plans = self.plans();
        let plan = plans.get(plan_id).ok_or_else(expired)?;
        if plan.made.elapsed() >= PLAN_LIFE {
            return Err(expired());
        }
        let shown: BTreeSet<Permission> = permissions.iter().copied().collect();
        if shown.len() != permissions.len() || shown != plan.entry.approved {
            return Err(AppError::new(
                "permission_denied",
                "The permissions approved are not the ones this tool asks for.",
            ));
        }

        plans.remove(plan_id).ok_or_else(expired)
    }

    /// Download the engine into the staged package, so that both are installed
    /// by the same rename. The signed manifest says what it must be.
    async fn fetch_engine(&self, plan: &Plan) -> AppResult<()> {
        let manifest = &plan.entry.manifest;
        // A developer folder brought its own, copied when it was read.
        if plan.entry.dev_source.is_some() {
            return Ok(());
        }
        let Some(target) = manifest.engine.as_ref().and_then(|e| e.here()) else {
            return Ok(());
        };
        let repository = manifest
            .repository
            .as_deref()
            .ok_or_else(|| AppError::new("bad_package", "An engine needs a repository."))?;
        let bytes = self
            .releases
            .asset(repository, &manifest.version, &target.asset, target.size)
            .await?;
        if bytes.len() as u64 != target.size || engine::sha256_hex(&bytes) != target.sha256 {
            return Err(AppError::new(
                "bad_package",
                "The engine downloaded is not the one the package names.",
            ));
        }

        write_program(&plan.staged.join("engine").join(&target.asset), &bytes)
    }

    /// Install what a plan described. `permissions` is what the member was
    /// shown, and must be exactly the plan's.
    pub async fn confirm(
        &self,
        plan_id: &str,
        permissions: &[Permission],
    ) -> AppResult<Vec<InstalledTool>> {
        let plan = self.take_plan(plan_id, permissions)?;
        // Before the lock: it can take a while, and nothing else needs to wait.
        if let Err(e) = self.fetch_engine(&plan).await {
            // The plan stands, so the member can try again.
            self.plans().insert(plan_id.to_string(), plan);
            return Err(e);
        }
        let _change = self.changes.lock().await;
        let id = plan.public.tool_id.clone();

        // Whatever the member was told must still be true.
        let now = self.assess(&plan.entry.manifest, plan.entry.dev_source.is_some());
        let unchanged = now.as_ref().is_ok_and(|(from, addon, affected)| {
            *from == plan.public.from_version
                && *addon == plan.public.addon
                && *affected == plan.public.addons_affected
        });
        if !unchanged {
            let _ = std::fs::remove_dir_all(&plan.staged);
            now?;
            return Err(AppError::new(
                "not_found",
                "Your installed tools changed meanwhile. Start the install again.",
            ));
        }

        let mut entry = plan.entry;
        let current = self.installed().tools.get(&id).cloned();
        // The member's settings outlive the version they were made on.
        if let Some(current) = &current {
            entry.member_enabled = current.member_enabled;
            entry.updates = current.updates;
            entry.withdrawn = current.withdrawn.clone();
            entry.entitled = current.entitled;
            entry.background = current.background && entry.manifest.engine.is_some();
        }
        let had_engine = current.is_some_and(|c| c.manifest.engine.is_some());
        if had_engine {
            // A running program cannot be replaced on every system.
            self.stop_engine(&id).await;
        }
        let folder = self.folder(&entry);
        let has_engine = entry.manifest.engine.is_some();
        let declaration = entry.manifest.declaration();
        let installed = std::fs::rename(&plan.staged, &folder)
            .map_err(AppError::from)
            .and_then(|()| self.commit(|s| s.tools.insert(id.clone(), entry)));
        let old = match installed {
            Ok(old) => old,
            Err(e) => {
                let _ = std::fs::remove_dir_all(folder);
                // What was there still is.
                if had_engine && let Err(e) = self.reconcile(&id).await {
                    tracing::warn!("engine of {id}: {e}");
                }
                return Err(e);
            }
        };
        if let Some(old) = old {
            let _ = std::fs::remove_dir_all(self.folder(&old));
        }
        if let Some(declaration) = declaration {
            self.hub.register(declaration)?;
        }
        // Checks the new version may no longer run are gone, not just idle.
        let drops_monitors = self.installed().tools.get(&id).is_some_and(|e| {
            e.manifest.addon.is_none() && !e.approved.contains(&Permission::Monitors)
        });
        if drops_monitors {
            self.hub.monitor_delete(&id, None)?;
        }
        self.forget_sessions(&id);
        if had_engine && !has_engine {
            self.remove_engine(&id).await;
        }
        if let Err(e) = self.reconcile(&id).await {
            tracing::warn!("engine of {id}: {e}");
        }
        self.emit(ToolEvent::Changed);

        Ok(self.list())
    }

    /// Whether any installed tool is premium, so access is worth re-checking.
    pub fn has_premium(&self) -> bool {
        self.installed()
            .tools
            .values()
            .any(|e| e.access == Access::Premium)
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> AppResult<Vec<InstalledTool>> {
        let is_tool = {
            let _change = self.changes.lock().await;
            let is_tool = self
                .installed()
                .tools
                .get(id)
                .ok_or_else(not_installed)?
                .manifest
                .addon
                .is_none();
            self.commit(|s| {
                if let Some(entry) = s.tools.get_mut(id) {
                    entry.member_enabled = enabled;
                }
            })?;
            // Add-ons going or coming with it are looked at too.
            let affected: Vec<String> = self.installed().tools.keys().cloned().collect();
            for other in affected {
                if let Err(e) = self.reconcile(&other).await {
                    tracing::warn!("engine of {other}: {e}");
                }
            }
            is_tool
        };
        if !enabled {
            self.forget_sessions(id);
            // Stopping on purpose is not a silence worth an alarm.
            if is_tool && let Err(e) = self.hub.pause_heartbeat(id).await {
                tracing::warn!("could not pause the heartbeat of {id}: {e}");
            }
        }
        self.emit(ToolEvent::Changed);

        Ok(self.list())
    }

    /// Remove a tool's files, monitors and engine, and the data and capture
    /// setup only if asked.
    pub async fn uninstall(
        &self,
        id: &str,
        delete_local: bool,
        delete_web: bool,
        remove_capture: bool,
    ) -> AppResult<Vec<InstalledTool>> {
        // First: if the member cancels the password prompt, nothing happened.
        if remove_capture && self.list().iter().any(|t| t.id == id && t.capture_setup) {
            self.capture_apply(id, false).await?;
        }
        let _change = self.changes.lock().await;
        let entry = self
            .installed()
            .tools
            .get(id)
            .cloned()
            .ok_or_else(not_installed)?;
        // An add-on has no data of its own: it shares its target's.
        let owns_data = entry.manifest.addon.is_none();

        if owns_data {
            if delete_web {
                // First, so that a failure leaves everything as it was.
                self.hub.delete_web(id).await?;
            } else if self.api.account_id().is_some() {
                // Sync stops with the tool; the web copy stays.
                if let Err(e) = self.hub.turn_off(id, None).await {
                    tracing::warn!("could not turn sync off for {id}: {e}");
                }
            }
        }

        if entry.manifest.engine.is_some() {
            // Before its files go.
            self.remove_engine(id).await;
        }
        self.commit(|s| s.tools.remove(id))?;
        let _ = std::fs::remove_dir_all(self.folder(&entry));
        if delete_local && owns_data {
            let _ = std::fs::remove_dir_all(self.engine_data(id));
        }
        self.forget_sessions(id);

        if owns_data {
            self.hub.monitor_delete(id, None)?;
            self.hub.unregister(id);
            if delete_local {
                self.hub.delete_local(id)?;
                // With no consent left to remember, nothing else is kept either.
                if !self.hub.has_consent(id)? {
                    self.hub.forget(id)?;
                }
            }
        }
        self.emit(ToolEvent::Changed);

        Ok(self.list())
    }

    // ------------------------------------------------------------ Sessions

    fn forget_sessions(&self, id: &str) {
        self.sessions()
            .retain(|_, s| s.tool_id != id && !s.addons.iter().any(|(a, _)| a == id));
        // An add-on changed: its target's frames hold the old script.
        if let Some(target) = self
            .installed()
            .tools
            .get(id)
            .and_then(|e| e.manifest.addon.as_ref())
            .map(|a| a.target.clone())
        {
            self.sessions().retain(|_, s| s.tool_id != target);
        }
    }

    /// The webview could not be made safe for tool pages: open none.
    pub fn sandbox_unavailable(&self) {
        self.no_sandbox
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.sessions().clear();
    }

    pub fn open_session(&self, id: &str) -> AppResult<ToolSession> {
        if self.no_sandbox.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(incompatible(
                "This system's web view is too old to run tools safely. Update WebKitGTK.",
            ));
        }
        let (entry, addons) = {
            let installed = self.installed();
            (
                self.runnable(&installed, id)?,
                self.active_addons(&installed, id),
            )
        };
        let session_id = random_id();
        let page = entry.manifest.entry.clone().ok_or_else(not_installed)?;
        let url = format!(
            "{}/{session_id}/{}",
            self.frame_origin,
            page.replace(' ', "%20")
        );

        let mut sessions = self.sessions();
        while sessions.len() >= MAX_SESSIONS {
            let oldest = sessions
                .iter()
                .min_by_key(|(_, s)| s.made)
                .map(|(id, _)| id.clone());
            let Some(oldest) = oldest else { break };
            sessions.remove(&oldest);
        }
        sessions.insert(
            session_id.clone(),
            Session {
                tool_id: id.to_string(),
                folder: entry.folder,
                addons: addons.into_iter().map(|(id, e)| (id, e.folder)).collect(),
                made: Instant::now(),
                closed: Default::default(),
            },
        );

        Ok(ToolSession {
            session_id,
            tool_id: id.to_string(),
            url,
        })
    }

    pub fn close_session(&self, session_id: &str) {
        self.sessions().remove(session_id);
    }

    fn session_closed(&self, session_id: &str) -> AppResult<tokio::sync::watch::Receiver<()>> {
        self.sessions()
            .get(session_id)
            .map(|s| s.closed.subscribe())
            .ok_or_else(out_of_date)
    }

    /// A live session: its tool, and the add-ons in its frame that are still
    /// installed, unchanged and allowed to run.
    fn session(&self, session_id: &str) -> AppResult<(Entry, Vec<(String, Entry)>)> {
        let session = self
            .sessions()
            .get(session_id)
            .cloned()
            .ok_or_else(out_of_date)?;
        let installed = self.installed();
        let tool = self.runnable(&installed, &session.tool_id)?;
        if tool.folder != session.folder {
            return Err(out_of_date());
        }
        let addons = self
            .active_addons(&installed, &session.tool_id)
            .into_iter()
            .filter(|(id, e)| {
                session
                    .addons
                    .iter()
                    .any(|(a, folder)| a == id && *folder == e.folder)
            })
            .collect();

        Ok((tool, addons))
    }

    /// What a tool may do: its own approval, plus that of the add-ons running
    /// with it (they share the frame, so they cannot be told apart).
    fn effective(tool: &Entry, addons: &[(String, Entry)]) -> BTreeSet<Permission> {
        let mut set = tool.approved.clone();
        for (_, addon) in addons {
            set.extend(addon.approved.iter().copied());
        }
        // Monitor results are the tool's data; without its own declaration of
        // them there are no monitors, whatever an add-on asks.
        if !tool.approved.contains(&Permission::Monitors) {
            set.remove(&Permission::Monitors);
        }
        set
    }
}

pub fn parse_permissions(ids: &[String]) -> AppResult<Vec<Permission>> {
    ids.iter()
        .map(|id| Permission::parse(id).ok_or_else(|| AppError::invalid("Unknown permission.")))
        .collect()
}

pub fn check_tool_id(id: &str) -> AppResult<()> {
    valid_tool_id(id).then_some(()).ok_or_else(not_installed)
}

#[cfg(any(test, debug_assertions))]
fn copy_dev_engine(manifest: &Manifest, source: &Path, staged: &Path) -> AppResult<Option<String>> {
    let Some(target) = manifest.engine.as_ref().and_then(|e| e.here()) else {
        return Ok(None);
    };
    let from = source.join("engine-dev").join(&target.asset);
    let bytes = std::fs::read(&from).map_err(|_| {
        AppError::new(
            "bad_package",
            format!("The folder has no engine-dev/{}.", target.asset),
        )
    })?;
    write_program(&staged.join("engine").join(&target.asset), &bytes)?;

    Ok(Some(engine::sha256_hex(&bytes)))
}

fn write_program(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }

    Ok(())
}
