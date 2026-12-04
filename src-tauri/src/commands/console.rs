//! The Console: install `twc` and run it. The webview types words for that one
//! program; it names no program, path or URL (docs/contract.md, Console).

use tauri::{AppHandle, Emitter, State};

use tekworks_core::console::{ConsoleResult, ConsoleStatus};
use tekworks_core::error::AppResult;

use crate::state::AppState;

#[tauri::command]
pub fn console_status(state: State<'_, AppState>) -> ConsoleStatus {
    state.console.status()
}

#[tauri::command]
pub async fn console_install(state: State<'_, AppState>) -> AppResult<ConsoleStatus> {
    let before = state.console.status().version;
    let after = state.console.install().await.inspect_err(|e| {
        state
            .audit
            .warn(format!("Could not install twc: {}", e.message));
    })?;

    if let Some(version) = after.version.as_ref()
        && before.as_ref() != Some(version)
    {
        state.audit.security(format!("Installed twc {version}"));
    }

    Ok(after)
}

#[tauri::command]
pub async fn console_run(
    app: AppHandle,
    state: State<'_, AppState>,
    line: String,
) -> AppResult<ConsoleResult> {
    state
        .console
        .run(&line, |output| {
            let _ = app.emit("console-output", output);
        })
        .await
}

#[tauri::command]
pub fn console_cancel(state: State<'_, AppState>) {
    state.console.cancel();
}
