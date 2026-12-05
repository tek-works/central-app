//! Installed tools and their frames. `tool_call` is the only door a tool has,
//! and every permission is checked behind it, in the core.

use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use tekworks_core::error::{AppError, AppResult};
use tekworks_core::tools::engine::system::{CapturePrompt, NPCAP};
use tekworks_core::tools::{
    InstallPlan, InstalledTool, Outcome, SettingsPatch, ToolSession, ToolSettings,
    parse_permissions,
};

use crate::commands::account::authed;
use crate::state::AppState;

#[tauri::command]
pub fn tools_installed(state: State<'_, AppState>) -> Vec<InstalledTool> {
    state.tools.list()
}

#[tauri::command]
pub async fn tools_check_updates(
    app: AppHandle,
    state: State<'_, AppState>,
    manual: bool,
) -> AppResult<Vec<InstalledTool>> {
    authed(&app, &state, state.tools.check_updates(manual)).await
}

#[tauri::command]
pub async fn tool_install_prepare(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
    version: Option<String>,
) -> AppResult<InstallPlan> {
    let done = authed(
        &app,
        &state,
        state.tools.prepare(&tool_id, version.as_deref()),
    )
    .await;

    if let Err(e) = &done
        && matches!(e.code.as_str(), "bad_signature" | "bad_package")
    {
        state
            .audit
            .security(format!("Refused a package for {tool_id}: {}", e.message));
    }

    done
}

#[tauri::command]
pub async fn tool_install_confirm(
    state: State<'_, AppState>,
    plan_id: String,
    permissions: Vec<String>,
) -> AppResult<Vec<InstalledTool>> {
    let approved = parse_permissions(&permissions)?;
    let before = state.tools.list();
    let after = state.tools.confirm(&plan_id, &approved).await?;

    for tool in &after {
        if !before
            .iter()
            .any(|t| t.id == tool.id && t.version == tool.version)
        {
            state.audit.security(format!(
                "Installed {} {} with permissions: {}",
                tool.id,
                tool.version,
                if permissions.is_empty() {
                    "none".to_string()
                } else {
                    permissions.join(", ")
                }
            ));
        }
    }
    state.wake.notify_one();

    Ok(after)
}

#[tauri::command]
pub fn tool_install_cancel(state: State<'_, AppState>, plan_id: String) {
    state.tools.cancel(&plan_id);
}

#[tauri::command]
pub async fn tool_set_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
    enabled: bool,
) -> AppResult<Vec<InstalledTool>> {
    authed(&app, &state, state.tools.set_enabled(&tool_id, enabled)).await
}

#[tauri::command]
pub async fn tool_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
    delete_local_data: bool,
    delete_web_data: bool,
    remove_capture: bool,
) -> AppResult<Vec<InstalledTool>> {
    let after = authed(
        &app,
        &state,
        state
            .tools
            .uninstall(&tool_id, delete_local_data, delete_web_data, remove_capture),
    )
    .await?;
    state.audit.security(format!(
        "Uninstalled {tool_id} (local data deleted: {delete_local_data}, web copy deleted: \
         {delete_web_data})"
    ));

    Ok(after)
}

#[tauri::command]
pub async fn tool_settings_get(
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<ToolSettings> {
    state.tools.settings(&tool_id).await
}

#[tauri::command]
pub async fn tool_settings_set(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
    patch: SettingsPatch,
) -> AppResult<ToolSettings> {
    let background = patch.background;
    let after = authed(&app, &state, state.tools.set_settings(&tool_id, patch)).await?;
    if let Some(on) = background {
        state.audit.security(format!(
            "Running {tool_id} in the background was turned {}",
            if on { "on" } else { "off" }
        ));
    }

    Ok(after)
}

#[tauri::command]
pub fn tool_engine_restart(state: State<'_, AppState>, tool_id: String) -> AppResult<()> {
    state.tools.restart_engine(&tool_id)
}

#[tauri::command]
pub fn tool_capture_prompt(
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<CapturePrompt> {
    state.tools.capture_prompt(&tool_id)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureAction {
    Setup,
    Remove,
}

/// After the app's own prompt. The system then asks for the password.
#[tauri::command]
pub async fn tool_capture_apply(
    state: State<'_, AppState>,
    tool_id: String,
    action: CaptureAction,
) -> AppResult<()> {
    let setup = matches!(action, CaptureAction::Setup);
    let done = state.tools.capture_apply(&tool_id, setup).await;
    let what = if setup { "set up" } else { "removed" };
    match &done {
        Ok(()) => state
            .audit
            .security(format!("Packet capture for {tool_id} was {what}")),
        Err(e) => state.audit.security(format!(
            "Packet capture for {tool_id} was not {what}: {}",
            e.message
        )),
    }

    done
}

#[tauri::command]
pub fn tool_open_npcap(app: AppHandle) -> AppResult<()> {
    app.opener()
        .open_url(NPCAP, None::<&str>)
        .map_err(|e| AppError::internal(format!("open: {e}")))
}

#[tauri::command]
pub fn tool_open(state: State<'_, AppState>, tool_id: String) -> AppResult<ToolSession> {
    state.tools.open_session(&tool_id)
}

#[tauri::command]
pub fn tool_close(state: State<'_, AppState>, session_id: String) {
    state.tools.close_session(&session_id);
}

#[tauri::command]
pub async fn tool_call(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    method: String,
    params: Option<Value>,
) -> AppResult<Value> {
    let params = params.unwrap_or(Value::Null);

    match state.tools.call(&session_id, &method, params).await? {
        Outcome::Value(value) => Ok(value),
        Outcome::SaveFile {
            tool_id,
            name,
            bytes,
        } => {
            let saved = save(app, name, bytes).await;
            state.tools.finish_save(&tool_id);
            Ok(json!({ "saved": saved? }))
        }
    }
}

/// The member chooses where, in the system's dialog; the tool learns only
/// whether it was saved.
async fn save(app: AppHandle, name: String, bytes: Vec<u8>) -> AppResult<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(chosen) = app.dialog().file().set_file_name(name).blocking_save_file() else {
            return Ok(false);
        };
        let path = chosen
            .into_path()
            .map_err(|e| AppError::internal(format!("save location: {e}")))?;
        std::fs::write(path, bytes)?;
        Ok(true)
    })
    .await
    .map_err(|e| AppError::internal(format!("save: {e}")))?
}

/// Developer mode: load an unpacked folder the member picks. Debug builds only.
#[cfg(debug_assertions)]
#[tauri::command]
pub async fn dev_tool_load(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Option<InstallPlan>> {
    let picked =
        tauri::async_runtime::spawn_blocking(move || app.dialog().file().blocking_pick_folder())
            .await
            .map_err(|e| AppError::internal(format!("folder picker: {e}")))?;
    let Some(folder) = picked else {
        return Ok(None);
    };
    let path = folder
        .into_path()
        .map_err(|e| AppError::internal(format!("folder: {e}")))?;

    state.tools.prepare_dev(&path).map(Some)
}

#[cfg(debug_assertions)]
#[tauri::command]
pub async fn dev_tool_reload(
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<Vec<InstalledTool>> {
    state.tools.reload_dev(&tool_id).await
}
