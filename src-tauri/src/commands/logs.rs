use tauri::State;

use tekworks_core::error::AppResult;
use tekworks_core::logging::LogEntry;

use crate::state::AppState;

#[tauri::command]
pub fn logs_read(state: State<'_, AppState>, limit: i64) -> Vec<LogEntry> {
    state.audit.read(usize::try_from(limit).unwrap_or(0))
}

#[tauri::command]
pub fn logs_clear(state: State<'_, AppState>) -> AppResult<()> {
    state.audit.clear()?;

    Ok(())
}
