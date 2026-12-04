//! Self-update. When to check is the frontend's business; where to look and
//! which key must have signed the bundle are compiled in.

use tauri::{AppHandle, State};

use tekworks_core::error::{AppError, AppResult};
use tekworks_core::updater::{self, AutoUpdate, UpdateStatus};

use crate::state::AppState;

#[cfg(desktop)]
pub use desktop::{Updates, auto_apply};

/// Close the notice for one version. Settings still offers it.
#[tauri::command]
pub fn update_dismiss(state: State<'_, AppState>, version: String) {
    if version.len() <= 64 {
        state.update_memory.dismiss(&version);
    }
}

const NO_RELEASE: &str = "No release has been published yet.";

#[cfg(desktop)]
mod desktop {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use serde::Serialize;
    use tauri::{AppHandle, Emitter, Manager};
    use tauri_plugin_updater::{Error, Update, UpdaterExt};

    use super::*;

    const NOT_PACKAGED: &str =
        "This copy was not installed from a release package, so it cannot update itself.";
    const NO_TARGET: &str = "The published release has no build for this computer.";

    #[derive(Default)]
    pub struct Updates {
        progress: tokio::sync::Mutex<Progress>,
        /// An automatic update is under way.
        pub(super) applying: AtomicBool,
    }

    impl Updates {
        pub(super) fn busy(&self) -> bool {
            self.applying.load(Ordering::SeqCst)
        }
    }

    #[derive(Default)]
    struct Progress {
        /// A version already installed and waiting for a restart.
        installed: Option<String>,
        /// Windows: downloaded and verified, installed on restart, because
        /// running the installer closes the app.
        staged: Option<(Update, Vec<u8>)>,
    }

    pub fn endpoint(state: &AppState) -> String {
        updater::endpoint(
            state.api.base(),
            option_env!("TEKWORKS_UPDATER_ENDPOINT"),
            state.settings.get().update_channel,
        )
    }

    /// The key to verify with, or why this build cannot install updates.
    pub fn installable() -> Result<String, &'static str> {
        let key =
            updater::public_key(option_env!("TEKWORKS_UPDATER_PUBKEY")).ok_or(updater::NO_KEY)?;

        // macOS reports a bundle type even for a bare binary, hence the first test.
        if cfg!(debug_assertions) || tauri::utils::platform::bundle_type().is_none() {
            return Err(NOT_PACKAGED);
        }

        Ok(key)
    }

    pub enum Found {
        Update(Box<Update>),
        Nothing(Option<&'static str>),
    }

    pub async fn find(app: &AppHandle, state: &AppState, key: String) -> AppResult<Found> {
        let endpoint = endpoint(state);
        let url = endpoint
            .parse()
            .map_err(|e| AppError::internal(format!("update address: {e}")))?;
        let updater = app
            .updater_builder()
            .pubkey(key)
            .endpoints(vec![url])
            .and_then(|b| b.build())
            .map_err(|e| AppError::internal(format!("updater: {e}")))?;

        match updater.check().await {
            Ok(Some(update)) => Ok(Found::Update(Box::new(update))),
            Ok(None) => Ok(Found::Nothing(None)),
            Err(Error::TargetNotFound(_) | Error::TargetsNotFound(_)) => {
                Ok(Found::Nothing(Some(NO_TARGET)))
            }
            // The plugin reports a missing manifest and a broken server alike;
            // only a 404 means that nothing is published.
            Err(Error::ReleaseNotFound) => {
                let http = tekworks_core::api::http_client(&state.version)?;

                match updater::fetch_manifest(&http, &endpoint).await? {
                    None => Ok(Found::Nothing(Some(NO_RELEASE))),
                    Some(_) => Err(AppError::new(
                        "server_error",
                        "The update manifest is not readable.",
                    )),
                }
            }
            Err(e) => {
                tracing::warn!("update check: {e}");
                Err(AppError::network("Could not check for updates."))
            }
        }
    }

    #[derive(Clone, Serialize)]
    struct Downloading<'a> {
        version: &'a str,
        percent: Option<u8>,
    }

    #[derive(Clone, Serialize)]
    struct Auto<'a> {
        version: &'a str,
        /// `installing`, `failed`, or `idle` when it was called off.
        stage: &'static str,
        message: Option<String>,
    }

    fn auto_event(app: &AppHandle, version: &str, stage: &'static str, message: Option<String>) {
        let _ = app.emit(
            "update-auto",
            Auto {
                version,
                stage,
                message,
            },
        );
    }

    fn failed(state: &AppState, version: &str, e: impl std::fmt::Display) -> AppError {
        state.audit.error(format!("Update {version} failed: {e}"));
        AppError::internal(format!("update: {e}"))
    }

    /// The file endings a bundle for this kind of install has.
    fn bundle_endings() -> &'static [&'static str] {
        use tauri::utils::config::BundleType;

        match tauri::utils::platform::bundle_type() {
            Some(BundleType::AppImage) => &[".AppImage"],
            Some(BundleType::Deb) => &[".deb"],
            Some(BundleType::Rpm) => &[".rpm"],
            Some(BundleType::Msi | BundleType::Nsis) => &["-setup.exe", ".msi"],
            Some(BundleType::App | BundleType::Dmg) => &[".app.tar.gz"],
            _ => &[],
        }
    }

    /// Fetch the bundle; the plugin verifies its signature before returning it.
    /// What the signature names is checked here: the same key signs `twc`.
    async fn download(app: &AppHandle, state: &AppState, update: &Update) -> AppResult<Vec<u8>> {
        let version = update.version.clone();
        state.audit.security(format!(
            "Downloading update {version} (running {})",
            state.version
        ));

        let mut received = 0u64;
        let mut shown = None;

        let bytes = update
            .download(
                |chunk, total| {
                    received += chunk as u64;
                    let percent = total
                        .filter(|t| *t > 0)
                        .map(|t| (received.saturating_mul(100) / t).min(100) as u8);

                    if percent != shown {
                        shown = percent;
                        let _ = app.emit(
                            "update-progress",
                            Downloading {
                                version: &version,
                                percent,
                            },
                        );
                    }
                },
                || {},
            )
            .await
            .map_err(|e| failed(state, &version, e))?;

        let ours = installable().is_ok_and(|key| {
            updater::signed_for_app(&bytes, &update.signature, &key, &version, bundle_endings())
        });
        if !ours {
            state.audit.security(format!(
                "Refused update {version}: the signed file is not a bundle of this app"
            ));
            return Err(AppError::new(
                "bad_signature",
                "The download is not a signed release of this app, so it was not installed.",
            ));
        }

        Ok(bytes)
    }

    /// Replace the installed app. Windows cannot while running, so it keeps the
    /// installer for the restart.
    async fn put_in_place(
        state: &AppState,
        progress: &mut Progress,
        update: Update,
        bytes: Vec<u8>,
    ) -> AppResult<()> {
        let version = update.version.clone();

        if cfg!(windows) {
            progress.staged = Some((update, bytes));
        } else {
            // Blocking, and a package install sits at a password prompt.
            tauri::async_runtime::spawn_blocking(move || match package_installer() {
                Some(installer) => install_package(&bytes, installer),
                None => update.install(bytes).map_err(|e| e.to_string()),
            })
            .await
            .map_err(|e| AppError::internal(format!("update task: {e}")))?
            .map_err(|why| {
                state.audit.error(format!("Update {version} failed: {why}"));
                AppError::new("install_failed", why)
            })?;
        }

        state
            .audit
            .security(format!("Update {version} is ready; restart to finish"));
        progress.installed = Some(version);

        Ok(())
    }

    /// `(command, argument, extension)` for a system package install.
    fn package_installer() -> Option<(&'static str, &'static str, &'static str)> {
        #[cfg(target_os = "linux")]
        {
            use tauri::utils::config::BundleType;

            match tauri::utils::platform::bundle_type() {
                Some(BundleType::Deb) => return Some(("dpkg", "-i", "deb")),
                Some(BundleType::Rpm) => return Some(("rpm", "-U", "rpm")),
                _ => {}
            }
        }

        None
    }

    /// Install a verified package with exactly one password prompt. The
    /// plugin's own path falls back to further prompts when one is cancelled.
    fn install_package(
        bytes: &[u8],
        (command, argument, extension): (&str, &str, &str),
    ) -> Result<(), String> {
        let mut random = [0u8; 8];
        getrandom(&mut random);
        let dir = std::env::temp_dir().join(format!(
            "tekworks-update-{}-{}",
            std::process::id(),
            u64::from_le_bytes(random)
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        // Fails if something is already there, so nobody else's directory is used.
        builder.create(&dir).map_err(|e| e.to_string())?;

        let package = dir.join(format!("package.{extension}"));
        let done = tekworks_core::fsx::write_private(&package, bytes)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                std::process::Command::new("pkexec")
                    .arg(command)
                    .arg(argument)
                    .arg(&package)
                    .status()
                    .map_err(|_| {
                        "pkexec is not available. Install the new package by hand.".to_string()
                    })
            })
            .and_then(|status| match status.code() {
                Some(0) => Ok(()),
                Some(126) => Err("The administrator password prompt was cancelled.".to_string()),
                Some(127) => Err("Administrator permission was not given.".to_string()),
                _ => Err("The package could not be installed.".to_string()),
            });
        let _ = std::fs::remove_dir_all(&dir);

        done
    }

    fn getrandom(out: &mut [u8; 8]) {
        use std::hash::{BuildHasher, Hasher};

        let seed = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        out.copy_from_slice(&seed.to_le_bytes());
    }

    /// The member pressed Install. It never restarts.
    pub async fn install(app: &AppHandle, state: &AppState) -> AppResult<()> {
        let key = installable().map_err(AppError::invalid)?;
        let mut progress = state.updates.progress.lock().await;

        let Found::Update(update) = find(app, state, key).await? else {
            return Err(AppError::new("not_found", "There is no update to install."));
        };

        if progress.installed.as_ref() == Some(&update.version) {
            return Ok(());
        }

        let bytes = download(app, state, &update).await?;

        put_in_place(state, &mut progress, *update, bytes).await
    }

    /// With automatic installs on: download, install and restart, without
    /// asking. One attempt per version.
    pub async fn auto_apply(app: AppHandle) {
        let state = app.state::<AppState>();

        if state.updates.applying.swap(true, Ordering::SeqCst) {
            return;
        }

        apply(&app, &state).await;
        state.updates.applying.store(false, Ordering::SeqCst);
    }

    async fn apply(app: &AppHandle, state: &AppState) {
        let wanted = || state.settings.get().auto_install_updates;
        let Ok(key) = installable() else { return };

        if !wanted() {
            return;
        }

        let mut progress = state.updates.progress.lock().await;

        let version = match progress.installed.clone() {
            // Installed by hand and not restarted yet.
            Some(version) => {
                if state.update_memory.was_attempted(&version)
                    || !state.update_memory.attempting(&version)
                {
                    return;
                }
                version
            }
            None => {
                let update = match find(app, state, key).await {
                    Ok(Found::Update(update)) => update,
                    // The webview was told it is installing; say it is not.
                    Ok(Found::Nothing(_)) => {
                        auto_event(app, "", "idle", None);
                        return;
                    }
                    Err(e) => {
                        tracing::warn!("automatic update check: {e}");
                        auto_event(app, "", "idle", None);
                        return;
                    }
                };
                let version = update.version.clone();

                if state.update_memory.was_attempted(&version) {
                    return;
                }

                auto_event(app, &version, "installing", None);

                // A failed download is tried again at the next check.
                let bytes = match download(app, state, &update).await {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        auto_event(app, &version, "failed", Some(e.message));
                        return;
                    }
                };

                if !wanted() {
                    auto_event(app, &version, "idle", None);
                    return;
                }

                // Recorded first: a crash, a cancelled password prompt or an
                // install that does nothing must not lead to a second try.
                if !state.update_memory.attempting(&version) {
                    auto_event(app, &version, "idle", None);
                    return;
                }

                if let Err(e) = put_in_place(state, &mut progress, *update, bytes).await {
                    gave_up(app, state, &version, &e.message);
                    return;
                }

                version
            }
        };

        drop(progress);
        auto_event(app, &version, "installing", None);

        if let Err(e) = restart(app).await {
            gave_up(app, state, &version, &e.message);
        }
    }

    fn gave_up(app: &AppHandle, state: &AppState, version: &str, why: &str) {
        auto_event(app, version, "failed", Some(why.to_string()));

        if let Err(e) = state.hub.record_note(
            &format!("TekWorks Central could not update to {version}"),
            "It will not try this version again by itself. Install it from Settings, Updates.",
        ) {
            tracing::warn!("could not record the failed update: {e}");
        }
    }

    /// Finish what is being sent, remember how the window is, and restart.
    pub async fn restart(app: &AppHandle) -> AppResult<()> {
        let state = app.state::<AppState>();
        let quiet = tokio::time::timeout(Duration::from_secs(15), state.hub.quiesce()).await;

        state
            .update_memory
            .restarting(crate::window::visibility(app), crate::state::now_ms());
        crate::window::save(app);

        // Windows: the downloaded installer runs now, ends this process itself
        // and starts the new one.
        let mut progress = state.updates.progress.lock().await;
        if let Some((update, bytes)) = progress.staged.take() {
            if let Err(e) = update.install(&bytes) {
                progress.installed = None;
                return Err(failed(&state, &update.version, e));
            }
            return Ok(());
        }
        drop(progress);

        app.request_restart();
        // Held so nothing new is sent while the app goes down.
        tokio::time::sleep(Duration::from_secs(10)).await;
        drop(quiet);

        Ok(())
    }
}

#[cfg(desktop)]
pub use desktop::restart;

#[cfg(mobile)]
pub async fn restart(app: &AppHandle) -> AppResult<()> {
    app.restart()
}

/// What installing does on this computer, for the wording in the UI.
pub fn behaviour() -> &'static str {
    if cfg!(windows) {
        return "onRestart";
    }

    #[cfg(target_os = "linux")]
    {
        use tauri::utils::config::BundleType;

        if matches!(
            tauri::utils::platform::bundle_type(),
            Some(BundleType::Deb | BundleType::Rpm)
        ) {
            return "password";
        }
    }

    "inPlace"
}

/// For a build that cannot install: report what the manifest says.
async fn look_only(state: &AppState, endpoint: &str, why: &str) -> AppResult<UpdateStatus> {
    let http = tekworks_core::api::http_client(&state.version)?;

    Ok(match updater::fetch_manifest(&http, endpoint).await? {
        Some(manifest) => manifest.status(&state.version, why),
        None => UpdateStatus::none(&state.version, false, Some(why.to_string())),
    })
}

#[cfg(desktop)]
#[tauri::command]
pub async fn update_check(app: AppHandle, state: State<'_, AppState>) -> AppResult<UpdateStatus> {
    let current = state.version.clone();

    let key = match desktop::installable() {
        Ok(key) => key,
        Err(why) => {
            let mut status = look_only(&state, &desktop::endpoint(&state), why).await?;
            status.dismissed = status
                .version
                .as_deref()
                .is_some_and(|v| state.update_memory.is_dismissed(v));
            return Ok(status);
        }
    };

    let mut status = match desktop::find(&app, &state, key).await? {
        desktop::Found::Nothing(reason) => {
            UpdateStatus::none(&current, true, reason.map(str::to_string))
        }
        desktop::Found::Update(update) => UpdateStatus {
            current_version: current,
            available: true,
            version: Some(update.version.clone()),
            notes: update.body.clone(),
            date: update
                .raw_json
                .get("pub_date")
                .and_then(|d| d.as_str())
                .map(str::to_string),
            can_install: true,
            reason: None,
            dismissed: false,
            auto: AutoUpdate::None,
        },
    };

    if let Some(version) = status.version.clone() {
        status.dismissed = state.update_memory.is_dismissed(&version);

        // Whatever asked for this check, automatic installing acts on it.
        if state.settings.get().auto_install_updates {
            let tried = state.update_memory.was_attempted(&version) && !state.updates.busy();

            if tried {
                status.auto = AutoUpdate::Blocked;
            } else {
                status.auto = AutoUpdate::Installing;
                tauri::async_runtime::spawn(desktop::auto_apply(app.clone()));
            }
        }
    }

    Ok(status)
}

#[cfg(desktop)]
#[tauri::command]
pub async fn update_install(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    desktop::install(&app, &state).await
}

#[cfg(mobile)]
const FROM_STORE: &str = "Updates come from the app store on this device.";

#[cfg(mobile)]
#[tauri::command]
pub async fn update_check(_app: AppHandle, state: State<'_, AppState>) -> AppResult<UpdateStatus> {
    let endpoint = updater::endpoint(
        state.api.base(),
        option_env!("TEKWORKS_UPDATER_ENDPOINT"),
        state.settings.get().update_channel,
    );

    look_only(&state, &endpoint, FROM_STORE).await
}

#[cfg(mobile)]
#[tauri::command]
pub async fn update_install(_app: AppHandle, _state: State<'_, AppState>) -> AppResult<()> {
    Err(AppError::invalid(FROM_STORE))
}
