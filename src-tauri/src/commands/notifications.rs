//! The in-app notification list. A page on the website is opened by Rust from
//! what it stored; the webview names only the notification.

use tauri::{AppHandle, State};

use tekworks_core::data::{NotificationList, Overview};
use tekworks_core::error::AppResult;

use crate::commands::account::authed;
use crate::commands::app::open_in_browser;
use crate::state::AppState;

#[tauri::command]
pub fn notifications_list(state: State<'_, AppState>) -> AppResult<NotificationList> {
    state.hub.notifications()
}

#[tauri::command]
pub async fn notifications_refresh(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<NotificationList> {
    authed(&app, &state, state.hub.refresh_notifications()).await?;
    state.hub.notifications()
}

#[tauri::command]
pub async fn notifications_mark_read(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Option<Vec<String>>,
) -> AppResult<NotificationList> {
    authed(&app, &state, state.hub.mark_read(ids.as_deref())).await?;
    state.hub.notifications()
}

#[tauri::command]
pub fn notifications_open(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<()> {
    open_in_browser(&app, &state.hub.notification_url(&id)?)
}

#[tauri::command]
pub fn notifications_set_muted(
    state: State<'_, AppState>,
    tool_id: Option<String>,
    muted: bool,
) -> AppResult<Overview> {
    state.hub.set_muted(tool_id.as_deref(), muted)?;
    state.hub.overview()
}
