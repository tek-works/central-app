//! The main window: creation, showing, close-to-tray and remembered geometry.

use std::sync::atomic::Ordering;

use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Url, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

use tekworks_core::settings::Settings;
use tekworks_core::update_memory::Visibility;
use tekworks_core::window as memory;

use crate::state::AppState;

const MAIN: &str = "main";

fn file(state: &AppState) -> std::path::PathBuf {
    state.data_dir.join("window.json")
}

/// The webview shows the bundled app and nothing else.
fn is_app_url(url: &Url, dev_url: Option<&Url>) -> bool {
    url.scheme() == "tauri"
        || url.host_str() == Some("tauri.localhost")
        || dev_url.is_some_and(|dev| dev.origin() == url.origin())
}

pub fn create(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let state = app.state::<AppState>();
    let settings = state.settings.get();
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .ok_or("tauri.conf.json has no main window")?;
    let dev_url = app
        .config()
        .build
        .dev_url
        .clone()
        .filter(|_| tauri::is_dev());

    // On Linux and macOS this is asked about frames too, so tool pages must
    // pass here; Linux refuses one as the top document in `frames::harden`.
    // On Windows it is asked about the top document only: tool pages must not.
    let builder = WebviewWindowBuilder::from_config(app, config)?.on_navigation(move |url| {
        is_app_url(url, dev_url.as_ref()) || (!cfg!(windows) && crate::frames::is_tool_url(url))
    });

    #[cfg(desktop)]
    let builder = builder
        .decorations(settings.native_decorations)
        .always_on_top(settings.always_on_top);

    let window = builder.build()?;
    #[cfg(feature = "frame-probe")]
    let hardened = !crate::probe::control();
    #[cfg(not(feature = "frame-probe"))]
    let hardened = true;
    if hardened {
        let tools = state.tools.clone();
        crate::frames::harden(&window, move || tools.sandbox_unavailable())?;
    }

    #[cfg(desktop)]
    {
        if settings.remember_window {
            restore(&window, &state);
        }

        let handle = app.clone();
        window.on_window_event(move |event| on_event(&handle, event));
    }

    start(app, &window, &settings);

    Ok(())
}

fn start(app: &AppHandle, window: &WebviewWindow, settings: &Settings) {
    #[cfg(desktop)]
    {
        let state = app.state::<AppState>();
        let opted_in = settings.close_to_tray || settings.start_minimized;
        // After restarting itself the app comes back as it was; otherwise the
        // settings decide.
        let wanted = match state.launch.visibility {
            // Hidden only if the member still allows the background.
            Some(Visibility::Hidden) if opted_in => Visibility::Hidden,
            Some(Visibility::Minimized) => Visibility::Minimized,
            Some(_) => Visibility::Visible,
            None if settings.start_minimized => Visibility::Hidden,
            None => Visibility::Visible,
        };

        match wanted {
            Visibility::Visible => {}
            // Without a tray a hidden window could not be brought back.
            Visibility::Hidden if state.has_tray.load(Ordering::Relaxed) => return,
            Visibility::Hidden | Visibility::Minimized => {
                let _ = window.show();
                let _ = window.minimize();
                return;
            }
        }
    }

    #[cfg(mobile)]
    let _ = (window, settings);

    show(app);
}

/// How the window is now, to restore after a restart.
pub fn visibility(app: &AppHandle) -> Visibility {
    let Some(window) = app.get_webview_window(MAIN) else {
        return Visibility::Visible;
    };

    if !window.is_visible().unwrap_or(true) {
        Visibility::Hidden
    } else {
        #[cfg(desktop)]
        if window.is_minimized().unwrap_or(false) {
            return Visibility::Minimized;
        }
        Visibility::Visible
    }
}

pub fn show(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };

    let _ = window.show();

    #[cfg(desktop)]
    {
        let _ = window.unminimize();

        if app
            .try_state::<AppState>()
            .is_some_and(|s| s.maximize_on_show.swap(false, Ordering::Relaxed))
        {
            let _ = window.maximize();
        }
    }

    let _ = window.set_focus();
}

/// Apply the settings that change the window immediately.
#[cfg(desktop)]
pub fn apply(app: &AppHandle, settings: &Settings) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.set_decorations(settings.native_decorations);
        let _ = window.set_always_on_top(settings.always_on_top);
    }
}

#[cfg(desktop)]
fn restore(window: &WebviewWindow, state: &AppState) {
    let Some(saved) = memory::load(&file(state)) else {
        return;
    };
    let monitors: Vec<memory::Rect> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| memory::Rect {
            x: m.position().x,
            y: m.position().y,
            width: m.size().width,
            height: m.size().height,
        })
        .collect();
    let Some(placement) = memory::place(saved, &monitors) else {
        return;
    };

    // Position first: the size is physical pixels of the target monitor.
    if let Some((x, y)) = placement.position {
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
    let _ = window.set_size(PhysicalSize::new(placement.width, placement.height));

    state
        .maximize_on_show
        .store(placement.maximized, Ordering::Relaxed);

    if let Ok(mut slot) = state.geometry.lock() {
        *slot = Some(saved);
    }
}

#[cfg(desktop)]
fn on_event(app: &AppHandle, event: &WindowEvent) {
    match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => observe(app),
        WindowEvent::CloseRequested { api, .. } => {
            observe(app);
            save(app);

            let state = app.state::<AppState>();

            if state.settings.get().close_to_tray
                && state.has_tray.load(Ordering::Relaxed)
                && let Some(window) = app.get_webview_window(MAIN)
            {
                api.prevent_close();
                let _ = window.hide();
            }
        }
        _ => {}
    }
}

/// Note where the window is, while it is somewhere meaningful.
#[cfg(desktop)]
fn observe(app: &AppHandle) {
    let (Some(window), Some(state)) = (app.get_webview_window(MAIN), app.try_state::<AppState>())
    else {
        return;
    };

    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return;
    }

    let (Ok(position), Ok(size), Ok(maximized)) = (
        window.outer_position(),
        window.inner_size(),
        window.is_maximized(),
    ) else {
        return;
    };

    let current = memory::Geometry {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized,
    };

    if let Ok(mut slot) = state.geometry.lock() {
        *slot = Some(memory::observe(*slot, current));
    }
}

/// Write the remembered geometry, if the user wants it remembered.
pub fn save(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };

    if !state.settings.get().remember_window {
        return;
    }

    let geometry = state.geometry.lock().ok().and_then(|g| *g);

    if let Some(geometry) = geometry
        && let Err(e) = memory::save(&file(&state), geometry)
    {
        tracing::warn!("could not save the window position: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_app_itself_may_be_navigated_to() {
        let url = |s: &str| Url::parse(s).unwrap();
        let dev = url("http://localhost:1420");

        assert!(is_app_url(&url("tauri://localhost/index.html"), None));
        assert!(is_app_url(&url("http://tauri.localhost/"), None));
        assert!(is_app_url(&url("http://localhost:1420/x"), Some(&dev)));
        assert!(!is_app_url(&url("http://localhost:1420/x"), None));
        assert!(!is_app_url(
            &url("https://central.tekworks.net"),
            Some(&dev)
        ));
    }
}
