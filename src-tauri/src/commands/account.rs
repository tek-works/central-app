use tauri::{AppHandle, State};

use tekworks_core::error::AppResult;
use tekworks_core::models::{HoldingPage, Me};

use crate::state::{AppState, watching_auth};

/// Run an authenticated request, telling the webview and the log if it changed
/// the session (a refused refresh signs out).
pub(crate) async fn authed<T>(
    app: &AppHandle,
    state: &AppState,
    request: impl Future<Output = AppResult<T>>,
) -> AppResult<T> {
    let was_signed_in = state.api.status().signed_in;
    let result = watching_auth(app, state, request).await;

    if was_signed_in && !state.api.status().signed_in {
        state.audit.security("The session was ended by the server");
    }

    result
}

#[tauri::command]
pub async fn account_me(app: AppHandle, state: State<'_, AppState>) -> AppResult<Me> {
    authed(&app, &state, state.api.me()).await
}

#[tauri::command]
pub async fn account_services(
    app: AppHandle,
    state: State<'_, AppState>,
    cursor: Option<String>,
) -> AppResult<HoldingPage> {
    authed(&app, &state, state.api.services(cursor.as_deref())).await
}

#[tauri::command]
pub async fn account_licenses(
    app: AppHandle,
    state: State<'_, AppState>,
    cursor: Option<String>,
) -> AppResult<HoldingPage> {
    authed(&app, &state, state.api.licenses(cursor.as_deref())).await
}
