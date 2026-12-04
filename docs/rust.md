# The Rust side

The contract is `docs/contract.md`; this is how it is built.

## Layout

| Path | What |
| --- | --- |
| `src-tauri/core` (`tekworks-core`) | No Tauri. Shared with the command line client (`default-features = false`): API client, auth, secure store, base URL, wire types, catalogue requests. App only (feature `app`, on by default): settings, updater resolution and memory, activity log, crash log, window geometry; `data/`: tool storage, consent, sync queue, notifications; `tools/`: packages, install and approval, host functions, address checks, monitors; `console.rs`: installing and running `twc`. |
| `src-tauri/src` | The shell: IPC commands, tray, window, deep link, plugins. |
| `src-tauri/capabilities` | What the main window may call: listening for events, its title bar's window actions and the app's own commands, each named (the list is in `build.rs`). A new command goes in both. |

## Developing

```sh
npm run desktop                                   # tauri dev
TEKWORKS_API_BASE=http://localhost:3000 npm run desktop   # a dev Central

cd src-tauri
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p tekworks-core                       # no GTK/WebKit needed
cargo clippy -p tekworks-core --no-default-features -- -D warnings   # what twc builds
```

Compiling the shell needs `dist/`, so run `npm run build` once first.

`TEKWORKS_API_BASE` is read at run time only by debug builds. Any base other than
the default keeps its session in separate entries, so a dev server is never sent
the production refresh token.

## Where things are kept

Linux paths; the platform equivalents elsewhere.

| What | Where |
| --- | --- |
| Refresh token | OS credential store, service `net.tekworks.desktop`. With none available: `~/.local/share/net.tekworks.desktop/credentials.bin`, mode 600, **not encrypted**. |
| Access token | Memory only. |
| Cached profile | `…/net.tekworks.desktop/user.json` |
| Settings | `~/.config/net.tekworks.desktop/settings.json` |
| Window geometry | `…/net.tekworks.desktop/window.json` |
| Tool data, consent, sync queue, notifications, deviceId | `…/net.tekworks.desktop/data.db` (SQLite, mode 600, **not encrypted**) |
| Installed tools and `installed.json` | `…/net.tekworks.desktop/tools/` |
| `twc` and its version | `…/net.tekworks.desktop/console/` |
| Update memory (closed notice, attempted version, restart state) | `…/net.tekworks.desktop/update.json` |
| Activity log | `…/net.tekworks.desktop/logs/activity.log` (1 MiB, one rotation) |
| Crash log | `…/net.tekworks.desktop/crash.log` |

## Error codes over IPC

The server's codes pass through. Local failures add `network`, `internal`, and
reuse `unauthorized`, `invalid_request`, `not_found` and `server_error`.
`unauthorized` from an account command means signed out; if the session was
ended by the server, `auth-changed` is emitted as well.

## Behaviour the contract does not spell out

- `auth_status.pending.expiresIn` is the time left.
- `auth_status.user` is the profile cached at sign-in. If a session is stored
  but the cache is gone, `user` is null until an `account_me` succeeds; the UI
  drives that.
- Polls are never concurrent and are held at least 4.5s apart, so a deep-link
  wake-up cannot earn a `slow_down`.
- `auth_login_poll` after the login already completed answers `complete`. A
  `network` or `server_error` rejection leaves the login pending; poll again.
- The verification address from the server must be https or on the API base's
  origin, or it is not opened. An avatar that is neither is dropped.
- `settings_patch` refuses unknown keys and wrong types, and clamps `uiScale`.
- Update installs: Linux and macOS replace the app at once and `app_restart`
  starts the new one. A `.deb` install asks for the administrator password. On
  Windows, running the installer closes the app, so `update_install` only
  downloads and verifies, and `app_restart` runs the installer; quitting without
  restarting discards the download.
- A build that cannot install (no key, a debug or unpackaged build) still reports
  whether a newer version is published, with `canInstall: false`.

## Tools

How to write one, and what the sandbox does and does not hold, is in
[tools.md](tools.md). Run `scripts/frame-probe.sh` after changing Tauri, wry,
a CSP or `frames.rs`.

- The shell calls `Tools::run_monitors` every 5 s and re-checks premium access
  every 6 h.
- Linux needs WebKitGTK 2.42 or newer to build and to open tools.

## Data, sync and updates

- `data/mod.rs` is the local half, `data/sync.rs` the network half. The shell
  runs `Hub::tick` every 15 s (and at once after a sign-in or consent).
- `sample.rs` (stand-in tools and `dev_sample_run`) is compiled into debug
  builds only; a release build deletes what they left in the database.
- Package installs (.deb, .rpm) run one `pkexec` prompt here rather than the
  updater plugin's path, which asks again after a cancelled prompt.
- Automatic installs run in Rust (`commands/update.rs`), since a hidden
  webview's timers are throttled.

## Platform notes

- The tray icon exists only while a background option is on.
- **No tray** (library missing): close quits, and "start minimised" minimises.
- **Notifications** are sent from Rust; clicking one shows the window where the
  notification service reports clicks.
- **GNOME without an AppIndicator extension** accepts a tray icon and shows
  none. With "close to tray" on, launching the app again brings the window back.
- **Wayland** does not let an app read or set its window position; size and
  maximised state are still restored.
- `tekworks://` is registered by the installers, and by the app itself on Linux
  at launch. Nothing is read from the URL.
- Mobile is not built or tested; desktop-only parts are behind `cfg(desktop)`.
