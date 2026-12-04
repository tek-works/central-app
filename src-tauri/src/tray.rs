//! The tray icon and its menu.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;
use crate::window;

const ID: &str = "main";

/// Make the tray match the settings: present only while the member has opted in
/// to running in the background, never otherwise. Call on the main thread.
pub fn sync(app: &AppHandle) {
    let state = app.state::<AppState>();
    let settings = state.settings.get();
    let wanted = settings.close_to_tray || settings.start_minimized;

    if wanted == state.has_tray.load(Ordering::Relaxed) {
        return;
    }

    if wanted {
        init(app);
        if state.has_tray.load(Ordering::Relaxed) {
            tracing::info!("tray icon added");
        }
        return;
    }

    // Nothing may be left hidden with its way back gone.
    if app
        .get_webview_window("main")
        .is_some_and(|w| !w.is_visible().unwrap_or(false))
    {
        window::show(app);
    }
    drop(app.remove_tray_by_id(ID));
    state.has_tray.store(false, Ordering::Relaxed);
    tracing::info!("tray icon removed");
}

/// Create the tray. Failing is not fatal: the app then has no tray, and the
/// settings that need one fall back. On Linux a missing
/// libayatana-appindicator panics inside the library, hence the catch.
fn init(app: &AppHandle) {
    let made = match catch_unwind(AssertUnwindSafe(|| build(app))) {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            tracing::warn!("no tray icon: {e}");
            false
        }
        Err(_) => {
            tracing::warn!("no tray icon: the tray library could not be loaded");
            false
        }
    };

    app.state::<AppState>()
        .has_tray
        .store(made, Ordering::Relaxed);
}

fn open(app: &AppHandle, route: Option<&str>) {
    window::show(app);

    if let Some(route) = route {
        let _ = app.emit("navigate", route);
    }
}

fn build(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open TekWorks Central", true, None::<&str>)?,
            &MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?,
            &MenuItem::with_id(app, "updates", "Check for updates", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )?;

    let mut tray = TrayIconBuilder::with_id(ID)
        .tooltip("TekWorks Central")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open(app, None),
            "settings" => open(app, Some("/account/settings")),
            "updates" => {
                window::show(app);
                let _ = app.emit("check-updates", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // Linux delivers no click events; the menu is the way there.
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open(tray.app_handle(), None);
            }
        });

    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }

    tray.build(app)?;

    Ok(())
}
