use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

use tekworks_core::error::AppResult;
use tekworks_core::settings::Settings;

use crate::state::AppState;

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> Settings {
    state.settings.get()
}

#[tauri::command]
pub fn settings_patch(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: Value,
) -> AppResult<Settings> {
    let before = state.settings.get();
    let after = state.settings.patch(&patch)?;

    changed(&app, &state, &before, &after);

    Ok(after)
}

#[tauri::command]
pub fn settings_reset(app: AppHandle, state: State<'_, AppState>) -> AppResult<Settings> {
    let before = state.settings.get();
    let after = state.settings.reset()?;

    state.audit.info("Settings were reset");
    changed(&app, &state, &before, &after);

    Ok(after)
}

fn changed(app: &AppHandle, state: &AppState, before: &Settings, after: &Settings) {
    state.audit.set_verbose(after.logging);

    if before.logging != after.logging {
        let word = if after.logging { "on" } else { "off" };
        state
            .audit
            .security(format!("Activity logging turned {word}"));
    }

    if before.update_channel != after.update_channel {
        state.audit.security(format!(
            "Update channel changed to {}",
            tekworks_core::updater::channel_file(after.update_channel)
        ));
    }

    // Only on a change: re-setting decorations resizes some window managers.
    #[cfg(desktop)]
    if before.native_decorations != after.native_decorations
        || before.always_on_top != after.always_on_top
    {
        crate::window::apply(app, after);
    }

    // The tray exists only while the member has opted in to the background.
    #[cfg(desktop)]
    if before.close_to_tray != after.close_to_tray
        || before.start_minimized != after.start_minimized
    {
        crate::tray::sync(app);
    }

    if before.auto_install_updates != after.auto_install_updates {
        let word = if after.auto_install_updates {
            "on"
        } else {
            "off"
        };
        state
            .audit
            .security(format!("Automatic update installs turned {word}"));

        #[cfg(desktop)]
        if after.auto_install_updates {
            tauri::async_runtime::spawn(crate::commands::update::auto_apply(app.clone()));
        }
    }

    let _ = app.emit("settings-changed", after);
}
