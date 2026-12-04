use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use tekworks_core::error::{AppError, AppResult};
use tekworks_core::site::SitePage;

use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: String,
    platform: &'static str,
    arch: &'static str,
    api_base: String,
    debug: bool,
    update_behaviour: &'static str,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: state.version.clone(),
        platform: tekworks_core::auth::platform(),
        arch: std::env::consts::ARCH,
        api_base: state.api.base().to_string(),
        debug: cfg!(debug_assertions),
        update_behaviour: crate::commands::update::behaviour(),
    }
}

/// Hand an address Rust chose to the system browser.
pub fn open_in_browser(app: &AppHandle, url: &str) -> AppResult<()> {
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| AppError::internal(format!("open browser: {e}")))
}

#[tauri::command]
pub fn open_site(app: AppHandle, state: State<'_, AppState>, page: String) -> AppResult<()> {
    let page: SitePage = serde_json::from_value(Value::String(page))
        .map_err(|_| AppError::invalid("Unknown page."))?;

    open_in_browser(&app, &page.url(state.api.base()))
}

#[tauri::command]
pub async fn app_restart(app: AppHandle) -> AppResult<()> {
    crate::commands::update::restart(&app).await
}
