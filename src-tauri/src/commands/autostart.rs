//! Start on login. The OS entry is the only state.

use tauri::{AppHandle, State};

use tekworks_core::error::{AppError, AppResult};

use crate::state::AppState;

#[cfg(desktop)]
#[tauri::command]
pub fn autostart_get(app: AppHandle) -> AppResult<bool> {
    use tauri_plugin_autostart::ManagerExt;

    app.autolaunch()
        .is_enabled()
        .map_err(|e| AppError::internal(format!("autostart: {e}")))
}

#[cfg(desktop)]
#[tauri::command]
pub fn autostart_set(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> AppResult<bool> {
    use tauri_plugin_autostart::ManagerExt;

    // Removing an entry that is not there is an error on some platforms.
    if enabled != autostart_get(app.clone())? {
        let launcher = app.autolaunch();
        let done = if enabled {
            launcher.enable()
        } else {
            launcher.disable()
        };

        done.map_err(|e| AppError::internal(format!("autostart: {e}")))?;

        let word = if enabled { "on" } else { "off" };
        state
            .audit
            .security(format!("Start on login turned {word}"));
    }

    autostart_get(app)
}

/// An update or reinstall can move the program (the Windows install folder
/// changed with the product's name), leaving the entry pointing at nothing. The
/// first run from a new path rewrites an entry that is on. Packaged release
/// builds only, so a development build never takes the entry over.
#[cfg(desktop)]
pub fn refresh(app: &AppHandle, data_dir: &std::path::Path) {
    use tauri_plugin_autostart::ManagerExt;

    if cfg!(debug_assertions) || tauri::utils::platform::bundle_type().is_none() {
        return;
    }
    // An AppImage runs from a mount that differs every time; its file does not.
    let program = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let Some(program) = program else { return };
    let program = program.to_string_lossy();
    let record = data_dir.join("autostart-path");

    if std::fs::read_to_string(&record).is_ok_and(|was| was == program) {
        return;
    }
    let launcher = app.autolaunch();
    // Off, or turned off in the system's startup list: left as it is.
    let done = match launcher.is_enabled() {
        Ok(true) => launcher.enable(),
        other => other.map(drop),
    };
    match done {
        Ok(()) => {
            if let Err(e) = std::fs::write(&record, program.as_bytes()) {
                tracing::warn!("autostart: {e}");
            }
        }
        Err(e) => tracing::warn!("autostart: {e}"),
    }
}

#[cfg(mobile)]
#[tauri::command]
pub fn autostart_get(_app: AppHandle) -> AppResult<bool> {
    Ok(false)
}

#[cfg(mobile)]
#[tauri::command]
pub fn autostart_set(
    _app: AppHandle,
    _state: State<'_, AppState>,
    _enabled: bool,
) -> AppResult<bool> {
    Err(AppError::invalid("Start on login is not available here."))
}
