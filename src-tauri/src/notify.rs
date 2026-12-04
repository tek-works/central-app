//! What the data layer reports: OS notifications and events for the webview.

use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

use tekworks_core::data::Event;

pub fn deliver(app: &AppHandle, event: Event) {
    match event {
        Event::Popup { title, body } => {
            if let Err(e) = app.notification().builder().title(title).body(body).show() {
                tracing::warn!("could not show a notification: {e}");
            }
        }
        Event::Notifications => {
            let _ = app.emit("notifications-changed", ());
        }
        Event::Data => {
            let _ = app.emit("data-changed", ());
        }
    }
}

/// Clicking a notification brings the window back, wherever it was.
#[cfg(desktop)]
pub fn open_on_click(app: &AppHandle) {
    let handle = app.clone();
    let done = app.notification().on_action(move |_| {
        let app = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            crate::window::show(&app);
            let _ = app.emit("navigate", "/notifications");
        });
    });

    if let Err(e) = done {
        tracing::warn!("notification clicks are not available: {e}");
    }
}
