//! The TekWorks shell. The rule (docs/contract.md): credentials and the
//! filesystem live in Rust; the webview gets data, no token, and passes no URL
//! or path.

mod commands;
mod notify;
#[cfg(debug_assertions)]
mod sample;
mod state;
#[cfg(desktop)]
mod tray;
mod window;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use tauri::utils::config::{Csp, CspDirectiveSources};
use tauri::{Manager, RunEvent};

use crate::state::AppState;

/// Where the panic hook writes; set once the paths are known.
static CRASH_LOG: OnceLock<(PathBuf, String)> = OnceLock::new();

fn install_panic_hook() {
    let previous = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        if let Some((path, version)) = CRASH_LOG.get() {
            let location = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_else(|| "unknown".to_string());
            let payload = info.payload();
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("non-string panic payload");
            let report = tekworks_core::crash::format_report(
                version,
                &tekworks_core::logging::now_rfc3339(),
                &location,
                message,
            );

            let _ = tekworks_core::crash::append(path, &report);
        }

        previous(info);
    }));
}

/// A plain-http base (a dev or loopback server) serves avatars the static
/// `img-src https:` does not cover.
fn allow_base_images(csp: Option<&mut Csp>, base: &str) {
    let Some(Csp::DirectiveMap(directives)) = csp else {
        return;
    };

    if !base.starts_with("http://") {
        return;
    }

    if let Some(sources) = directives.get_mut("img-src") {
        let mut list: Vec<String> = sources.clone().into();
        list.push(base.to_string());
        *sources = CspDirectiveSources::List(list);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    install_panic_hook();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "tekworks_lib=info,tekworks_core=info,warn".into()),
        )
        .init();

    let mut context = tauri::generate_context!();
    allow_base_images(
        context.config_mut().app.security.csp.as_mut(),
        tekworks_core::base::api_base(),
    );

    let builder = tauri::Builder::default();

    // One instance; must be the first plugin. A second launch shows the first
    // window, and its `deep-link` feature forwards a tekworks:// argument.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        window::show(app);
    }));

    let builder = builder
        .plugin(tauri_plugin_opener::init())
        // Used from Rust only.
        .plugin(tauri_plugin_notification::init());

    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_deep_link::init())
        // The key and endpoint are supplied per check; see `commands::update`.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ));

    builder
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::build(&handle)?;

            let _ = CRASH_LOG.set((state.data_dir.join("crash.log"), state.version.clone()));

            state
                .audit
                .info(format!("TekWorks {} started", state.version));

            // Where credentials are being sent is a fact worth keeping.
            if state.api.base() != tekworks_core::base::DEFAULT_BASE {
                state
                    .audit
                    .security(format!("This build talks to {}", state.api.base()));
            }

            #[cfg(debug_assertions)]
            sample::register(&state.hub)?;
            // A debug build may have left its stand-ins in the same database.
            #[cfg(not(debug_assertions))]
            state.hub.forget_samples()?;

            if let Some(version) = &state.launch.updated_to {
                state.audit.security(format!("Updated to {version}"));
                state.hub.record_note(
                    &format!("Updated to {version}"),
                    "TekWorks is now running the new version.",
                )?;
            }

            app.manage(state);

            // Before the window, so "start minimised" knows whether there is a
            // tray to hide in. There is one only if the member opted in.
            #[cfg(desktop)]
            tray::sync(&handle);

            window::create(&handle)?;

            #[cfg(desktop)]
            {
                register_deep_links(&handle);
                notify::open_on_click(&handle);
                tauri::async_runtime::spawn(update_cycle(handle.clone()));
            }

            tauri::async_runtime::spawn(data_cycle(handle.clone()));

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_info,
            commands::app::app_restart,
            commands::app::open_site,
            commands::auth::auth_status,
            commands::auth::auth_login_start,
            commands::auth::auth_login_poll,
            commands::auth::auth_login_cancel,
            commands::auth::auth_open_verification,
            commands::auth::auth_logout,
            commands::account::account_me,
            commands::account::account_services,
            commands::account::account_licenses,
            commands::settings::settings_get,
            commands::settings::settings_patch,
            commands::settings::settings_reset,
            commands::autostart::autostart_get,
            commands::autostart::autostart_set,
            commands::update::update_check,
            commands::update::update_install,
            commands::logs::logs_read,
            commands::logs::logs_clear,
            commands::update::update_dismiss,
            commands::data::data_overview,
            commands::data::data_set_retention,
            commands::data::data_delete_local,
            commands::data::data_delete_web,
            commands::data::sync_refresh,
            commands::data::sync_consent_prompt,
            commands::data::sync_consent_accept,
            commands::data::sync_turn_off,
            commands::data::sync_resume_heartbeat,
            commands::notifications::notifications_list,
            commands::notifications::notifications_refresh,
            commands::notifications::notifications_mark_read,
            commands::notifications::notifications_open,
            commands::notifications::notifications_set_muted,
            #[cfg(debug_assertions)]
            sample::dev_sample_run,
        ])
        .build(context)
        .expect("error while building the TekWorks app")
        .run(|handle, event| match event {
            RunEvent::Exit => window::save(handle),
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => window::show(handle),
            _ => {}
        });
}

/// Retention, the sync queue, heartbeats and website notifications.
async fn data_cycle(app: tauri::AppHandle) {
    const EVERY: Duration = Duration::from_secs(15);

    loop {
        let state = app.state::<AppState>();
        // Through `watching_auth`: the server may have ended the session.
        if let Err(e) = state::watching_auth(&app, &state, state.hub.tick()).await {
            tracing::warn!("background cycle: {e}");
        }
        let _ = tokio::time::timeout(EVERY, state.wake.notified()).await;
    }
}

/// Automatic installs, when opted in. In Rust because the webview's timers are
/// throttled while the window is hidden. Does nothing otherwise.
#[cfg(desktop)]
async fn update_cycle(app: tauri::AppHandle) {
    tokio::time::sleep(Duration::from_secs(20)).await;

    loop {
        let settings = app.state::<AppState>().settings.get();
        if settings.auto_check_updates && settings.auto_install_updates {
            commands::update::auto_apply(app.clone()).await;
        }
        tokio::time::sleep(Duration::from_secs(6 * 60 * 60)).await;
    }
}

/// `tekworks://` only wakes the app. Nothing is read from the URL: any program
/// can claim or send a custom scheme.
#[cfg(desktop)]
fn register_deep_links(app: &tauri::AppHandle) {
    use tauri::Emitter;
    use tauri_plugin_deep_link::DeepLinkExt;

    // Installers register the scheme; an AppImage and a dev build cannot rely
    // on that. Best effort.
    #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
    if let Err(e) = app.deep_link().register_all() {
        tracing::warn!("could not register tekworks://: {e}");
    }

    let handle = app.clone();

    app.deep_link().on_open_url(move |_event| {
        window::show(&handle);
        let _ = handle.emit("deep-link", ());
    });
}
