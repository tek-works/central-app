/// Every app command. Naming them here gives each one a permission, so only
/// what `capabilities/` grants can call it (docs/contract.md, IPC).
const COMMANDS: &[&str] = &[
    "app_info",
    "app_restart",
    "open_site",
    "auth_status",
    "auth_login_start",
    "auth_login_poll",
    "auth_login_cancel",
    "auth_open_verification",
    "auth_logout",
    "account_me",
    "account_services",
    "account_licenses",
    "settings_get",
    "settings_patch",
    "settings_reset",
    "autostart_get",
    "autostart_set",
    "update_check",
    "update_install",
    "update_dismiss",
    "logs_read",
    "logs_clear",
    "data_overview",
    "data_set_retention",
    "data_delete_local",
    "data_delete_web",
    "sync_refresh",
    "sync_consent_prompt",
    "sync_consent_accept",
    "sync_turn_off",
    "sync_resume_heartbeat",
    "notifications_list",
    "notifications_refresh",
    "notifications_mark_read",
    "notifications_open",
    "notifications_set_muted",
    "dev_sample_run",
    "discover_tools",
    "discover_tool",
    "discover_open_repo",
    "discover_articles",
    "discover_article",
    "discover_open_article",
    "tools_installed",
    "tools_check_updates",
    "tool_install_prepare",
    "tool_install_confirm",
    "tool_install_cancel",
    "tool_set_enabled",
    "tool_uninstall",
    "tool_settings_get",
    "tool_settings_set",
    "tool_engine_restart",
    "tool_capture_prompt",
    "tool_capture_apply",
    "tool_open_npcap",
    "tool_open",
    "tool_close",
    "tool_call",
    "console_status",
    "console_install",
    "console_run",
    "console_cancel",
    "dev_tool_load",
    "dev_tool_reload",
];

fn main() {
    // Both are read with `option_env!`, which cargo does not otherwise track.
    println!("cargo:rerun-if-env-changed=TEKWORKS_UPDATER_PUBKEY");
    println!("cargo:rerun-if-env-changed=TEKWORKS_TOOLS_PUBKEY");
    println!("cargo:rerun-if-env-changed=TEKWORKS_UPDATER_ENDPOINT");
    println!("cargo:rerun-if-changed=updater.pub");

    // `updater.pub` is the public half of the release key, so every build can
    // verify updates. The environment variable wins, for another key pair.
    let from_env = std::env::var("TEKWORKS_UPDATER_PUBKEY").is_ok_and(|key| !key.trim().is_empty());

    if !from_env
        && let Ok(key) = std::fs::read_to_string("updater.pub")
        && !key.trim().is_empty()
    {
        println!("cargo:rustc-env=TEKWORKS_UPDATER_PUBKEY={}", key.trim());
    }

    let mut commands = COMMANDS.to_vec();
    if std::env::var_os("CARGO_FEATURE_FRAME_PROBE").is_some() {
        commands.extend(["probe_canary", "probe_report"]);
    }
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(commands.leak())),
    )
    .expect("tauri build")
}
