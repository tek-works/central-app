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
