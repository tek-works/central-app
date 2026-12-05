//! The TekWorks shell. The rule (docs/contract.md): credentials and the
//! filesystem live in Rust; the webview gets data, no token, and passes no URL
//! or path.

mod commands;
mod frames;
mod notify;
#[cfg(feature = "frame-probe")]
mod probe;
#[cfg(all(feature = "frame-probe", not(debug_assertions)))]
compile_error!("frame-probe is for debug builds only");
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
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(frames::SCHEME, frames::serve);

    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_deep_link::init())
        // The key and endpoint are supplied per check; see `commands::update`.
        .plugin(tauri_plugin_updater::Builder::new().build())
        // The name from before the rename, so an enabled entry stays enabled.
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("TekWorks")
                .build(),
        );

    builder
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::build(&handle)?;

            let _ = CRASH_LOG.set((state.data_dir.join("crash.log"), state.version.clone()));

            state
                .audit
                .info(format!("TekWorks Central {} started", state.version));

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
                    "TekWorks Central is now running the new version.",
                )?;
            }

            #[cfg(desktop)]
            commands::autostart::refresh(&handle, &state.data_dir);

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
            tauri::async_runtime::spawn(monitor_cycle(handle.clone()));
            tauri::async_runtime::spawn(tool_update_cycle(handle.clone()));
            tauri::async_runtime::spawn(engine_cycle(handle.clone()));

            #[cfg(feature = "frame-probe")]
            probe::start(&handle)?;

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
            commands::discover::discover_tools,
            commands::discover::discover_tool,
            commands::discover::discover_open_repo,
            commands::discover::discover_articles,
            commands::discover::discover_article,
            commands::discover::discover_open_article,
            commands::tools::tools_installed,
            commands::tools::tools_check_updates,
            commands::tools::tool_install_prepare,
            commands::tools::tool_install_confirm,
            commands::tools::tool_install_cancel,
            commands::tools::tool_set_enabled,
            commands::tools::tool_uninstall,
            commands::tools::tool_settings_get,
            commands::tools::tool_settings_set,
            commands::tools::tool_engine_restart,
            commands::tools::tool_capture_prompt,
            commands::tools::tool_capture_apply,
            commands::tools::tool_open_npcap,
            commands::tools::tool_open,
            commands::tools::tool_close,
            commands::tools::tool_call,
            commands::console::console_status,
            commands::console::console_install,
            commands::console::console_run,
            commands::console::console_cancel,
            #[cfg(debug_assertions)]
            commands::tools::dev_tool_load,
            #[cfg(debug_assertions)]
            commands::tools::dev_tool_reload,
            #[cfg(feature = "frame-probe")]
            probe::probe_canary,
            #[cfg(feature = "frame-probe")]
            probe::probe_report,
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

/// Scheduled checks of installed tools, while the app runs.
async fn monitor_cycle(app: tauri::AppHandle) {
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let tools = app.state::<AppState>().tools.clone();
        if let Err(e) = tools.run_monitors().await {
            tracing::warn!("monitors: {e}");
        }
    }
}

/// Installed tools' updates, and whether premium tools are still the member's
/// to use: at start, then now and then.
async fn tool_update_cycle(app: tauri::AppHandle) {
    tokio::time::sleep(Duration::from_secs(20)).await;

    loop {
        let state = app.state::<AppState>();
        let tools = state.tools.clone();
        if !tools.list().is_empty()
            && let Err(e) = state::watching_auth(&app, &state, tools.check_updates(false)).await
        {
            tracing::warn!("tool update check: {e}");
        }
        tokio::time::sleep(Duration::from_secs(6 * 60 * 60)).await;
    }
}

/// Starts the engines of installed tools, then passes on to web sync what they
/// queue. Engines left running in the foreground exit with the app: their
/// stdin closes.
async fn engine_cycle(app: tauri::AppHandle) {
    let tools = app.state::<AppState>().tools.clone();
    #[cfg(debug_assertions)]
    dev_tools(&app).await;
    tools.start_engines().await;

    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        tools.drain_engines().await;
    }
}

/// Debug builds only: `TEKWORKS_DEV_TOOLS` lists unpacked tool folders (like
/// `PATH`) to load and approve at start, without the folder picker.
#[cfg(debug_assertions)]
async fn dev_tools(app: &tauri::AppHandle) {
    let Some(folders) = std::env::var_os("TEKWORKS_DEV_TOOLS") else {
        return;
    };
    let tools = app.state::<AppState>().tools.clone();
    for folder in std::env::split_paths(&folders) {
        let loaded = match tools.prepare_dev(&folder) {
            Ok(plan) => {
                let permissions: Vec<_> = plan.permissions.iter().map(|p| p.id).collect();
                tools.confirm(&plan.plan_id, &permissions).await.map(|_| ())
            }
            Err(e) => Err(e),
        };
        match loaded {
            Ok(()) => tracing::info!("loaded {}", folder.display()),
            Err(e) => tracing::error!("could not load {}: {e}", folder.display()),
        }
    }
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

/// The Windows login item of a background engine: check the file the app wrote,
/// start what it names, and exit. Never opens a window.
#[cfg(windows)]
pub fn start_engine(launch_file: &std::path::Path) -> i32 {
    // Where Tauri puts `app_data_dir`.
    let Some(roaming) = std::env::var_os("APPDATA") else {
        return 1;
    };
    let data = PathBuf::from(roaming).join("net.tekworks.desktop");
    match tekworks_core::tools::start_from_launch_file(launch_file, &data) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}
