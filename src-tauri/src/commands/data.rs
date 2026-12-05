//! Local tool data and web-sync consent.

use tauri::{AppHandle, State};

use tekworks_core::data::{ConsentPrompt, Overview};
use tekworks_core::error::AppResult;

use crate::commands::account::authed;
use crate::state::AppState;

#[tauri::command]
pub fn data_overview(state: State<'_, AppState>) -> AppResult<Overview> {
    state.hub.overview()
}

#[tauri::command]
pub fn data_set_retention(
    state: State<'_, AppState>,
    tool_id: String,
    days: u32,
) -> AppResult<Overview> {
    state.hub.set_retention(&tool_id, days)?;
    state.hub.overview()
}

#[tauri::command]
pub async fn data_delete_local(state: State<'_, AppState>, tool_id: String) -> AppResult<Overview> {
    state.hub.delete_local(&tool_id)?;
    state.tools.delete_engine_data(&tool_id).await?;
    state.audit.info(format!("Deleted local data of {tool_id}"));
    state.hub.overview()
}

#[tauri::command]
pub async fn data_delete_web(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<Overview> {
    authed(&app, &state, state.hub.delete_web(&tool_id)).await?;
    state
        .audit
        .security(format!("Deleted the web copy of {tool_id}"));
    state.hub.overview()
}

#[tauri::command]
pub async fn sync_refresh(app: AppHandle, state: State<'_, AppState>) -> AppResult<Overview> {
    authed(&app, &state, state.hub.refresh()).await?;
    state.hub.overview()
}

#[tauri::command]
pub async fn sync_consent_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<ConsentPrompt> {
    authed(&app, &state, state.hub.prompt(&tool_id)).await
}

#[tauri::command]
pub async fn sync_consent_accept(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
    declaration_version: u32,
    account_id: String,
    enabled: Vec<String>,
) -> AppResult<Overview> {
    let list = enabled.join(", ");
    authed(
        &app,
        &state,
        state
            .hub
            .accept(&tool_id, declaration_version, &account_id, enabled),
    )
    .await?;
    state
        .audit
        .security(format!("Web sync turned on for {tool_id}: {list}"));
    state.wake.notify_one();
    state.hub.overview()
}

#[tauri::command]
pub async fn sync_turn_off(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
    data_type: Option<String>,
) -> AppResult<Overview> {
    authed(
        &app,
        &state,
        state.hub.turn_off(&tool_id, data_type.as_deref()),
    )
    .await?;
    let what = data_type.map(|t| format!(" ({t})")).unwrap_or_default();
    state
        .audit
        .security(format!("Web sync turned off for {tool_id}{what}"));
    state.hub.overview()
}

#[tauri::command]
pub async fn sync_resume_heartbeat(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<Overview> {
    authed(&app, &state, state.hub.resume_heartbeat(&tool_id)).await?;
    state.hub.overview()
}
