use tauri::{AppHandle, State};

use tekworks_core::auth::{AuthStatus, PendingLogin, PollResult, PollStatus};
use tekworks_core::error::AppResult;

use crate::commands::app::open_in_browser;
use crate::state::{AppState, watching_auth};

const SIGN_OUT_SYNC: std::time::Duration = std::time::Duration::from_secs(8);

#[tauri::command]
pub fn auth_status(state: State<'_, AppState>) -> AuthStatus {
    state.api.status()
}

/// Start a device login and open the approval page.
#[tauri::command]
pub async fn auth_login_start(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<PendingLogin> {
    let pending = watching_auth(&app, &state, state.api.login_start()).await?;

    state.audit.security("Started a sign-in");

    // The code and address are on screen too, so a browser that will not open
    // does not fail the login.
    if let Err(e) = open_in_browser(&app, &pending.verification_uri_complete) {
        state.audit.warn(format!("Could not open the browser: {e}"));
    }

    Ok(pending)
}

#[tauri::command]
pub async fn auth_login_poll(app: AppHandle, state: State<'_, AppState>) -> AppResult<PollResult> {
    let was_pending = state.api.status().pending.is_some();
    let result = watching_auth(&app, &state, state.api.login_poll()).await?;

    if was_pending {
        match result.status {
            PollStatus::Complete => {
                let who = result
                    .user
                    .as_ref()
                    .and_then(|u| u.username.as_deref().or(u.name.as_deref()))
                    .unwrap_or("your account");

                state.audit.security(format!("Signed in as {who}"));
            }
            PollStatus::Denied => state.audit.security("Sign-in was denied in the browser"),
            PollStatus::Expired => state.audit.info("The sign-in expired"),
            PollStatus::Pending | PollStatus::SlowDown => {}
        }
    }

    Ok(result)
}

#[tauri::command]
pub async fn auth_login_cancel(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    watching_auth(&app, &state, async { state.api.login_cancel() }).await;

    Ok(())
}

#[tauri::command]
pub fn auth_open_verification(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    open_in_browser(&app, &state.api.verification_url()?)
}

#[tauri::command]
pub async fn auth_logout(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    // While the session still works: turn off the silence alarms, so signing
    // out on purpose raises none. Offline, sign-out must not hang on it.
    let account = state.api.account_id();
    let quieted = tokio::time::timeout(SIGN_OUT_SYNC, state.hub.before_sign_out()).await;
    if !matches!(quieted, Ok(Ok(()))) {
        state
            .audit
            .warn("Could not turn off the web's silent-tool alerts before signing out");
    }

    watching_auth(&app, &state, state.api.logout()).await;

    if let Some(account) = account {
        state.hub.after_sign_out(&account)?;
    }
    state.audit.security("Signed out");

    Ok(())
}
