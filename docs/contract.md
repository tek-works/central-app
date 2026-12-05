# TekWorks app contract

The one document the server, the Rust shell (`src-tauri/`) and the React UI (`src/`) agree on. Change it first, then the code.

## Product

| Thing | Value |
| --- | --- |
| Product name | `TekWorks Central` |
| Bundle identifier | `net.tekworks.desktop` (also the credential store service name) |
| Binary / npm name | `tekworks` / `tekworks-app` |
| Deep-link scheme | `tekworks://` (a wake-up only; nothing is read from the URL but the fact it arrived) |
| Version | `0.2.0` in `package.json`, `tauri.conf.json`, `Cargo.toml` |
| Command line client | `twc` (repository `tek-works/central-cli`), built on `tekworks-core`; see Command line client |
| Platforms | Linux, Windows, macOS now. Keep mobile buildable where it costs nothing (`#[cfg(desktop)]` on desktop-only parts). |
| Central base URL | Default `https://central.tekworks.net`. Build-time `TEKWORKS_API_BASE` overrides; debug builds also read it at run time. Never a setting, never a webview argument. `http://` is accepted only in debug builds or for loopback. |

## Rule

Credentials and the filesystem live in Rust. The webview gets data. No `fetch` in the frontend, no command returns a token, and no command takes a URL or a path.

## HTTP API (served by Central, prefix `/api/app/v1`)

JSON, camelCase. Success is the object itself with a 2xx status. Failure is `{ "error": { "code": string, "message": string } }` with a 4xx/5xx status. The sync and notification routes are in [sync-contract.md](sync-contract.md). Codes: `invalid_request`, `unauthorized`, `forbidden`, `not_found`, `rate_limited`, `authorization_pending`, `slow_down`, `access_denied`, `expired_token`, `server_error`. All timestamps ISO-8601 strings. All responses `Cache-Control: no-store`.

Sign-in is the OAuth 2.0 device authorization grant (RFC 8628) with PKCE S256.

`Client` = `{ name: string (1..64), platform: "linux"|"windows"|"macos"|"android"|"ios"|"unknown", version: string (1..32) }`

These routes serve every TekWorks client: this app and the command line client. The app's `name` is the host name and its `User-Agent` is `TekWorks-App/<version>`; the command line client sends `twc on <host name>` and `TekWorks-CLI/<version>`. Both are labels, never authorisation inputs.

| Method, path | Auth | Body | 200 response |
| --- | --- | --- | --- |
| `POST /auth/device` | none | `{ codeChallenge, client: Client }` | `{ deviceCode, userCode: "XXXX-XXXX", verificationUri, verificationUriComplete, expiresIn: seconds, interval: seconds }` |
| `POST /auth/token` | none | `{ deviceCode, codeVerifier }` | `TokenResponse`; until approved, 400 `authorization_pending` / `slow_down`; 400 `access_denied` / `expired_token` are final |
| `POST /auth/refresh` | none | `{ refreshToken, client?: Client }` | `TokenResponse`; refresh tokens rotate, reuse revokes the family; any refusal is 401 `unauthorized` |
| `POST /auth/revoke` | none | `{ refreshToken }` | `{ ok: true }` (also for unknown tokens) |
| `GET /me` | bearer | | `Me` |
| `GET /services` | bearer | `?cursor=` | `HoldingPage` of kind SERVICE |
| `GET /licenses` | bearer | `?cursor=` | `HoldingPage` of kind LICENSE |

`TokenResponse` = `{ accessToken, refreshToken, expiresIn: seconds, user: User }`

`User` = `{ id: string, name: string|null, username: string|null, email: string|null, avatar: string|null (absolute https URL, or absolute URL on Central's origin), role: "ADMIN"|"STAFF"|"CONTRIBUTOR"|"SALES"|"USER" }`.

`Me` = `{ user: User, balanceCents: integer }`

`HoldingPage` = `{ items: Holding[], nextCursor: string|null }`

`Holding` =
```
{ id, createdAt, moduleName, productName, planName, granted: boolean,
  status: "active"|"permanent"|"grace"|"expired"|"disabled",
  paidThrough: string|null, termUnit: "MONTH"|"YEAR"|null, termCount: integer|null,
  autoRenew: boolean, renewalPriceCents: integer|null, tier: string|null, seats: integer|null,
  keyHint: string|null, lastRenewalError: string|null,
  activations: [{ id, hostname, clientVersion, createdAt, lastSeenAt, revoked: boolean }] }
```
No key hashes, secrets, machine ids, IPs or admin-only reasons.

Browser side: `verificationUri` is `<PUBLIC_URL>/app/authorize`, `verificationUriComplete` adds `?code=XXXX-XXXX`. The page requires a signed-in member (signing in returns them to it), shows the device name, platform, version and request IP, and has Approve and Deny. It never approves on load.

## IPC (webview to Rust)

Every command is invoked by this name with these camelCase argument names. Errors reject with `{ code: string, message: string }`.

| Command | Args | Returns |
| --- | --- | --- |
| `app_info` | | `{ version, platform: "linux"\|"windows"\|"macos"\|"android"\|"ios", arch, apiBase, debug: boolean, updateBehaviour: "inPlace"\|"password"\|"onRestart" }` (`password`: a .deb or .rpm install asks for the administrator password; `onRestart`: Windows) |
| `auth_status` | | `AuthStatus` = `{ signedIn: boolean, pending: PendingLogin\|null, user: User\|null }` (no network) |
| `auth_login_start` | | `PendingLogin` = `{ userCode, verificationUri, verificationUriComplete, expiresIn, interval }`; Rust also opens the system browser |
| `auth_login_poll` | | `{ status: "pending"\|"slowDown"\|"complete"\|"denied"\|"expired", user: User\|null }` |
| `auth_login_cancel` | | `null` |
| `auth_open_verification` | | `null` (reopens the browser for the pending login) |
| `auth_logout` | | `null` |
| `account_me` | | `Me` |
| `account_services` | `{ cursor: string\|null }` | `HoldingPage` |
| `account_licenses` | `{ cursor: string\|null }` | `HoldingPage` |
| `open_site` | `{ page: SitePage }` | `null`. `SitePage` = `"home"\|"account"\|"billing"\|"services"\|"licenses"\|"store"\|"support"`; Rust maps it to a path on the base URL |
| `settings_get` | | `Settings` |
| `settings_patch` | `{ patch: Partial<Settings> }` | `Settings` |
| `settings_reset` | | `Settings` |
| `autostart_get` | | `boolean` |
| `autostart_set` | `{ enabled: boolean }` | `boolean` |
| `update_check` | | `UpdateStatus` = `{ currentVersion, available: boolean, version: string\|null, notes: string\|null, date: string\|null, canInstall: boolean, reason: string\|null, dismissed: boolean, auto: "none"\|"installing"\|"blocked" }`. With `autoInstallUpdates` on, a check that finds a version also starts installing it (see Updates). |
| `update_dismiss` | `{ version }` | `null`; the notice for that version stays closed, across restarts |
| `update_install` | | `null` when installed; restart is still needed |
| `app_restart` | | `null` |
| `logs_read` | `{ limit: integer }` | `[{ time, level: "info"\|"warn"\|"error"\|"security", message }]`, newest first |
| `logs_clear` | | `null` |

`Settings` (all fields always present):

| Field | Type | Default | Meaning |
| --- | --- | --- | --- |
| `theme` | `"dark"\|"light"\|"system"` | `"dark"` | |
| `uiScale` | number 0.8..1.5 | 1 | |
| `reduceMotion` | boolean | false | |
| `closeToTray` | boolean | false | background opt-in: close button hides to the tray |
| `startMinimized` | boolean | false | background opt-in: start hidden in the tray (or minimised if there is no tray) |
| `rememberWindow` | boolean | true | restore size, position, maximised |
| `nativeDecorations` | boolean | false | OS window frame instead of the app's title bar; applies immediately |
| `alwaysOnTop` | boolean | false | applies immediately |
| `sidebarCollapsed` | boolean | false | |
| `sidebarClosedGroups` | string[] (at most 100, each at most 80 characters) | `[]` | tool groups folded in the sidebar: `"group"` or `"group/sub-group"`; longer entries are dropped, and of a longer list the newest (last) 100 are kept |
| `autoCheckUpdates` | boolean | true | check on launch and every 6h |
| `autoInstallUpdates` | boolean | false | download, install **and restart** without asking (see Updates) |
| `updateChannel` | `"stable"\|"beta"` | `"stable"` | |
| `logging` | boolean | true | security-level entries are written even when off |

Autostart is not in `Settings`; the OS is the source of truth (`autostart_get`). An entry that is on is rewritten to point at the running program the first time a packaged release build starts from a new path (an update or reinstall may move it). An entry that is off, or turned off in the system's own startup list, is left alone.

### Running in the background

Opt-in, and off by default: `closeToTray`, `startMinimized` and start at login (autostart). Settings, General groups them under **Background** and says that local alerts only run while the app is running. Nothing turns any of them on by itself; a tool that would benefit may only offer it with an explicit button.

- A tray icon exists only while `closeToTray` or `startMinimized` is on, and is added or removed as the settings change.
- A hidden window can always be brought back: by the tray, by launching the app again, by a `tekworks://` link or by clicking one of its notifications (where the system reports clicks). Without a working tray, closing quits and "start minimised" minimises. Removing the tray shows a hidden window first.

### Tool data, sync consent and notifications

All data is local (SQLite, one namespace per tool) unless the member turns on web sync for a tool and data type. Tools write through the Rust storage only; no command writes tool data from the webview. Local alerts work with sync off and signed out. Muting a tool stops its OS pop-ups and leaves it out of the unread count; the entries are still listed, and web alert delivery is governed by consent, not by muting.

`Notification` = `{ id: "local:…"\|"web:…", source: "local"\|"web", createdAt, category, severity: "info"\|"warning"\|"critical", title, body, toolId: string\|null, toolName: string\|null, canOpen: boolean, read: boolean, muted: boolean }`. A website notification's `path` is never given to the webview: `canOpen` says Rust accepted it.

`NotificationList` = `{ items: Notification[] (newest first, at most 200), unread: integer }`. Website entries are those of the signed-in member only.

`Overview` =
```
{ deviceId, deviceName, accountId: string|null, web: "unknown"|"available"|"unavailable",
  serverRetentionDays: integer|null, webMuted: boolean,
  tools: [{ id, name, description, installed: boolean, sample: boolean, muted: boolean,
    dataTypes: [{ id, name, description, syncable: boolean, localCount: integer|null }],
    recordCount, oldestAt: string|null, retentionDays: integer, webSupport: boolean,
    sync: { status: "unsupported"|"off"|"on"|"needsConsent", enabled: string[], consentedAt: string|null,
      reason: string|null, queued: integer, heartbeat: "none"|"on"|"paused",
      webRecordCount: integer|null, hasWebCopy: boolean, pendingOff: boolean },
    coverage: { since: string|null, gaps: [{ from, to }] } }] }
```
`coverage` is the last 24 hours: the stretches in which the tool was not watching (app or machine off), which are not to be shown as healthy.

`ConsentPrompt` = `{ toolId, toolName, declarationVersion, accountId, deviceName, dataTypes: [{ id, name, description }], retentionDays, heartbeatSec: integer|null }`

| Command | Args | Returns |
| --- | --- | --- |
| `data_overview` | | `Overview` (no network) |
| `data_set_retention` | `{ toolId, days: 1..3650 }` (default 30) | `Overview` |
| `data_delete_local` | `{ toolId }` | `Overview`; records, history, unsent queue and alerts of the tool on this computer, and its engine data folder |
| `data_delete_web` | `{ toolId }` | `Overview`; `DELETE /sync/{toolId}`, ends consent |
| `sync_refresh` | | `Overview` after asking the server |
| `sync_consent_prompt` | `{ toolId }` | `ConsentPrompt`; rejects with `unavailable` when the server has no sync routes |
| `sync_consent_accept` | `{ toolId, declarationVersion, accountId, enabled: string[] (1+) }` | `Overview`. Only from the consent prompt's own button. |
| `sync_turn_off` | `{ toolId, dataType: string\|null }` (null: the whole tool) | `Overview` |
| `sync_resume_heartbeat` | `{ toolId }` | `Overview` |
| `notifications_list` | | `NotificationList` (no network) |
| `notifications_refresh` | | `NotificationList` after fetching the website's |
| `notifications_mark_read` | `{ ids: string[]\|null }` (null: all) | `NotificationList` |
| `notifications_open` | `{ id }` | `null`; opens the stored page in the system browser |
| `notifications_set_muted` | `{ toolId: string\|null, muted }` (null: website notifications) | `Overview` |
| `dev_sample_run` | `{ toolId, alert: boolean }` | `null`. **Debug builds only**, with the sample tools. |

Added error codes: `unavailable`, `consent_required`, `install_failed`.

Client rules (on top of [sync-contract.md](sync-contract.md)):

- A record or alert is queued only if consent is on for its data type and the signed-in member at the moment it is written. Nothing from before consent, or from while signed out, is sent. The queue is persistent, at most 20 000 entries per member and tool.
- Every sync request is made with a token the server issued to the account the data was queued under.
- Retries back off from 30 s to 1 h; a `rate_limited` reply (rate or daily limit) keeps the data, whatever its status. `consent_required` stops the tool, drops its queue and asks again. A 404 means "not available": quiet, retried hourly, the queue kept.
- The app only ever reduces consent from what the server says; before sending after a start or sign-in it asks `GET /sync`. A reduction is sent as the intersection of what both sides have on.
- Signing out on purpose first calls `POST /sync/heartbeat/stop` for monitored tools (best effort, 8 s; never a `PUT`), then drops that member's queue and website notifications; consent is kept. The alarm is re-armed only by the member (`sync_resume_heartbeat`), since a `PUT` is only sent on an explicit action.
- Website notifications are fetched every 2 minutes while signed in. The first fetch after signing in raises no pop-ups.

### The tool registry

`tekworks_core::data::Hub::register(Declaration)` is the interface the installable tool system feeds; `Hub::tool(id)` returns the tool's namespaced store (`put`, `records`, `alive`, `gaps`, `alert`). A `Declaration` is `{ id, name, description, declarationVersion, dataTypes: [{ id, name, description, syncable }], webAlerts, heartbeatSec, sample }`. A tool with no syncable type and `webAlerts: false` has no web support. Tool ids follow the sync contract (`heartbeat` is reserved) and names and descriptions have no control characters. A declaration that differs from what was consented to stops sync until the member is asked again. A tool being removed should be turned off (`Hub::turn_off`) before `unregister`, or the website will report it silent.

Events (Rust to webview): `notifications-changed` and `data-changed` (no payload), `update-progress` (`{ version, percent: 0..100\|null }`), `update-auto` (`{ version, stage: "installing"\|"failed"\|"idle", message: string\|null }`), `auth-changed` (payload `AuthStatus`), `deep-link` (no payload; the UI polls login if one is pending), `settings-changed` (payload `Settings`), `navigate` (payload: a route path string, from the tray menu, one of `/`, `/account/settings`; a clicked notification sends `/notifications`), `check-updates` (no payload; the tray's "Check for updates": the UI opens Settings, Updates and calls `update_check`, whatever `autoCheckUpdates` says).

### Discover, installed tools and the tool frame

The rules behind these are in [tools-contract.md](tools-contract.md); writing a tool is in [tools.md](tools.md). The webview names ids and slugs only. Browsing works signed out.

`Permission` = `"net.dns"|"net.tcp"|"net.scan"|"net.http"|"net.private"|"notifications"|"monitors"|"files.save"|"engine"|"hosted.monitors"`. `PermissionInfo` = `{ id: Permission, title, description }` (Rust supplies the words; show them as they are).

`CatalogueVersion` = `{ version, minAppVersion, permissions: PermissionInfo[], size: integer, releasedAt, notes }`

`CatalogueTool` = `{ id, name, summary, author, access: "free"|"premium", entitled: boolean, addonFor: string|null, addonForName: string|null (set when the target is installed), iconUrl: string|null (https), hasRepo: boolean, latest: CatalogueVersion, installedVersion: string|null, updateAvailable: boolean, compatible: boolean (this app meets latest.minAppVersion), canDownload: boolean }`

`CatalogueToolDetail` = `CatalogueTool` + `{ description (markdown), versions: CatalogueVersion[] (newest first) }`

`ArticleSummary` = `{ slug, title, summary, author, publishedAt, imageUrl: string|null (https), tags: string[] }`; `Article` = `ArticleSummary` + `{ body (markdown), canOpen: boolean }`. `canOpen` is true exactly when `discover_open_article` would open the page: it is on the API's origin or on the public website (see the tools contract).

Markdown is rendered without raw HTML. Links inside it are not opened: nothing takes a URL.

| Command | Args | Returns |
| --- | --- | --- |
| `discover_tools` | `{ cursor: string\|null, query: string\|null }` | `{ items: CatalogueTool[], nextCursor: string\|null }` |
| `discover_tool` | `{ toolId }` | `CatalogueToolDetail` |
| `discover_open_repo` | `{ toolId }` | `null` (the https repository address, in the system browser) |
| `discover_articles` | `{ cursor: string\|null }` | `{ items: ArticleSummary[], nextCursor: string\|null }` |
| `discover_article` | `{ slug }` | `Article` |
| `discover_open_article` | `{ slug }` | `null` ("Open on website": the system browser) |

`InstalledTool` = `{ id, name, version, summary, author, icon: string|null (data: URL), access: "free"|"premium", enabled: boolean (usable now), disabledReason: null|"member"|"targetMissing"|"targetVersion"|"access"|"appTooOld"|"broken", permissions: PermissionInfo[], addonFor: string|null, addons: string[] (installed add-on ids targeting it), updateVersion: string|null, dev: boolean (developer mode), monitors: integer (enabled ones), category: string|null (`"group"` or `"group/sub-group"`, from the installed tool.json), engine: boolean (it runs a program on this computer), captureSetup: boolean (capture setup is in place, so removal can be offered), captureCopy: string|null (Linux: the copy with the rights; `null` with `captureSetup` means the setup is the whole computer's, macOS) }`. An add-on is listed too; it has no page to open. `updateVersion` is the newer of what the catalogue and the tool's GitHub releases offer, never a version the catalogue withdrew (engine-contract.md).

`InstallPlan` is read from the downloaded, signature-checked package, so it is what will be installed:
```
{ planId, toolId, name, version, summary, author, fromVersion: string|null, dev: boolean, size: integer (unpacked bytes),
  permissions: PermissionInfo[] (the whole list), newPermissions: Permission[] (not approved before),
  needsApproval: boolean (first install, or something new),
  addon: null | { targetId, targetName, combinedPermissions: PermissionInfo[] },
  engine: null | { size: integer (bytes still to download; 0 for a developer folder), capture: boolean, isNew: boolean (the installed version ran no program) },
  addonsAffected: [{ id, name }] (installed add-ons that will also get these permissions),
  dataTypes: [{ id, name, description }], webSupport: boolean, category: string|null }
```
For an add-on, say that while enabled it runs inside the target, shares its data, and both then have `combinedPermissions`.

| Command | Args | Returns |
| --- | --- | --- |
| `tools_installed` | | `InstalledTool[]` (no network) |
| `tools_check_updates` | `{ manual: boolean }` | `InstalledTool[]` after asking the catalogue (`updateVersion`, access, withdrawals) and GitHub (engine-contract.md). `manual`: the member asked, so every repository is asked now, whatever its update setting. The app also checks by itself at start and every 6 hours. |
| `tool_install_prepare` | `{ toolId, version: string\|null }` (null: latest) | `InstallPlan`; downloads and verifies, installs nothing. Also the way to update. |
| `tool_install_confirm` | `{ planId, permissions: Permission[] }` | `InstalledTool[]`. `permissions` is exactly the ids of the plan the member was shown; anything else is refused. Only from the dialog's own button; when `needsApproval` is false the UI may call it without a dialog. |
| `tool_install_cancel` | `{ planId }` | `null` |
| `tool_set_enabled` | `{ toolId, enabled: boolean }` | `InstalledTool[]` |
| `tool_uninstall` | `{ toolId, deleteLocalData: boolean, deleteWebData: boolean, removeCapture: boolean }` | `InstalledTool[]`. Ask both data questions, separately, neither preselected; offer removing capture setup when `captureSetup`, preselected only when `captureCopy` (unchecked, show how to remove the copy later); without `captureCopy` say it affects the whole Mac. Cancelling the system's password prompt rejects (`cancelled`) and nothing is removed. With `deleteWebData`, a server failure rejects and nothing is removed. |
| `tool_settings_get` | `{ toolId }` | `ToolSettings` (below) |
| `tool_settings_set` | `{ toolId, patch: { enabled?, background?, updates?, notifications? } }` | `ToolSettings`. `background` rejects (`system_error`) when the login item cannot be written; nothing then changes. |
| `tool_engine_restart` | `{ toolId }` | `null`; `engine_unavailable` if none is meant to run |
| `tool_capture_prompt` | `{ toolId }` | `{ platform: "linux"\|"macos"\|"windows"\|"other", title, changes: string[], undo, canRun: boolean, link: string\|null, installed: boolean\|null (Windows: Npcap) }`. Show it as it is, before `tool_capture_apply`. |
| `tool_capture_apply` | `{ toolId, action: "setup"\|"remove" }` | `null`, after the system's own password prompt; rejects `cancelled`, `permission_denied`, `system_error`. Only from the prompt's own button. |
| `tool_open_npcap` | | `null`; opens `https://npcap.com/` |
| `tool_open` | `{ toolId }` | `ToolSession` = `{ sessionId, toolId, url }` |
| `tool_close` | `{ sessionId }` | `null` (when the frame is removed) |
| `tool_call` | `{ sessionId, method: string, params: object\|null }` | the method's result (any JSON); rejects `{ code, message }` |
| `dev_tool_load` | | `InstallPlan \| null` (null: picker cancelled). **Debug builds only**: Rust shows a folder picker for an unpacked tool. |
| `dev_tool_reload` | `{ toolId }` | `InstalledTool[]`. **Debug builds only**: reread a developer-mode folder; rejects with `permission_denied` if it now asks for more. |

An add-on is only installable while its target is (`incompatible` otherwise). Plans expire after 10 minutes (`not_found`). Added error codes: `bad_signature`, `bad_package`, `incompatible`, `permission_denied`, `blocked_address`, `limit`, `tool_disabled`.

Events: `tools-changed` (no payload: what is installed or allowed changed), `tool-monitors-changed` (no payload: only the number of enabled monitors of some tool changed; the UI rereads `tools_installed` and nothing else, and may gather several into one read), `tool-event` (`{ toolId, sessionId: string|null, event: "monitor-result"|"scan-progress"|"engine-event", data }`; forward to that tool's open frames, and when `sessionId` is not null only to the frame of that session), `tool-sync-request` (`{ toolId }`: the tool asked for web sync; if its page is showing, open the usual consent prompt through `sync_consent_prompt`), `tool-capture-request` (`{ toolId }`: the tool asked for capture setup; if its page is showing, open the prompt from `tool_capture_prompt`), `tool-engine-changed` (`{ toolId }`: read `tool_settings_get` again).

`ToolSettings` = `{ toolId, enabled: boolean, background: boolean, updates: "off"|"notify"|"install", notifications: boolean, engine: null | { supported: boolean, state: "starting"|"running"|"stopped"|"unsupported"|"failed", version: string|null, error: string|null, capture: { offered: boolean, available: boolean|null, granted: boolean|null, detail: string, setup: "none"|"current"|"outdated"|"manual" } }, repository: string|null, updateVersion: string|null, checkedAt: string|null }`. The screen is `/tools/:id/settings`; a tool can neither read nor set any of it.

#### What the UI does with a tool frame

- `<iframe sandbox="allow-scripts" src={ToolSession.url}>`: exactly that sandbox value, no `allow` attribute, never `srcdoc`.
- Keep a map from `frame.contentWindow` to `sessionId`. On `message`, ignore anything whose `event.source` is not a known frame, or whose `data.tw !== 1` or lacks a string `id` (or number) and `method`. Never take a session or tool id from the message.
- Forward `tool_call { sessionId, method, params }` and reply to that window with `postMessage({ tw: 1, id, ok: true, result }, "*")` or `{ tw: 1, id, ok: false, error: { code, message } }`.
- Send nothing else into a frame than replies and `{ tw: 1, event, data }`: `theme` (`{ theme: "dark"|"light", scale: number }`, on each frame load and on change), `visibility` (`{ visible: boolean }`), `monitor-result`, `scan-progress` and `engine-event` (from `tool-event`). Nothing about the account, and nothing from `__TAURI_INTERNALS__`.
- On `tools-changed`, `tool_open` may now answer differently: close and reopen the frame if the tool's version or add-ons changed, and remove it if the tool is gone or disabled (`tool_call` then rejects with `not_found` or `tool_disabled`).

## Command line client

`twc` uses the HTTP API above through `tekworks-core` with `default-features = false` (no tool storage, no tool packages, no window or updater code). A change to those modules is a change to both programs.

**It is a separate device, not a second user of the app's session.** Refresh tokens rotate and a reused one revokes the whole family, so the two never share one: `twc login` runs its own device grant, appears on its own in the account's signed-in apps and is revoked on its own. Signing out of one leaves the other signed in.

| What | Where |
| --- | --- |
| Refresh token | OS credential store, service `net.tekworks.cli`; else `<data>/net.tekworks.cli/credentials.bin`, mode 600, not encrypted |
| Access token | Same two places (`access.bin`), so that one command does not cost one rotation |
| Cached profile, `session.lock` | `<data>/net.tekworks.cli/` (local, non-roaming data directory) |

Several `twc` processes may run at once, so every change to its session is made while holding an exclusive lock on `session.lock`, after rereading what is stored.

The same base URL rules apply (`TEKWORKS_API_BASE`; no option and no setting changes it).

The Console (below) lets the webview choose `twc`'s arguments. So `twc` must never print a token, and must have no command or option that reads or writes a file the caller names, runs another program of the caller's choosing, or changes which server it talks to. Adding one means changing the Console's rules first.

## Console

A page that runs `twc` and nothing else. It is not a shell: Rust runs the one binary it installed itself, with arguments split from the typed line, and no shell, variable, glob, pipe or redirection is involved.

| Command | Args | Returns |
| --- | --- | --- |
| `console_status` | | `ConsoleStatus` (no network) |
| `console_install` | | `ConsoleStatus`; downloads, verifies and installs the latest stable release. Already having it is not an error. |
| `console_run` | `{ line: string (at most 4096 bytes of UTF-8) }` | `ConsoleResult` when the command ends; output arrives meanwhile as `console-output` events |
| `console_cancel` | | `null`; stops the running command, if any |

`ConsoleStatus` = `{ supported: boolean (there is a twc build for this computer), installed: boolean, version: string|null }`

`ConsoleResult` = `{ exitCode: integer|null (null: stopped), cancelled: boolean, timedOut: boolean, truncated: boolean }`

Event `console-output`: `{ stream: "stdout"|"stderr", text: string }`, in whole lines where possible, control characters other than newline and tab removed.

Rules:

- The input field holds at most 4096 bytes of UTF-8, counted as Rust counts them.
- The line is split on spaces and tabs. `'…'` and `"…"` group words; a backslash escapes a quote, a backslash or a space, and is otherwise itself. An unclosed quote, another control character, more than 64 words or an empty line is `invalid_request`. A first word `twc` is dropped.
- One command at a time (`busy`). No standard input. A command is stopped after 11 minutes (a sign-in lasts 10) or after 1 MiB of output.
- Nothing about the app's own session is given to `twc`.

### Installing twc

From the GitHub releases of `tek-works/central-cli`, the one marked latest (never a draft or pre-release), tag `vMAJOR.MINOR.PATCH`. Assets:

| Computer | Asset |
| --- | --- |
| Linux x86_64 | `twc-<version>-linux-x86_64` |
| Windows x86_64 | `twc-<version>-windows-x86_64.exe` |
| macOS (Intel and Apple silicon) | `twc-<version>-macos-universal` |

each with `<asset>.sig`, as `tauri signer sign --app-version <version>` writes it, made with the app's release key (`src-tauri/updater.pub`, the same key that signs app updates). Before the file is made executable Rust requires a valid signature whose signed comment names exactly that file and that version. It then requires the new program to answer `--version` with it, and only then replaces the installed one. A lower version never replaces a higher one. Redirects are followed only over https to GitHub's hosts, and no credential is sent.

The binary is kept in `<app data>/console/` and is not put on the `PATH`.

Added error codes: `no_release` (nothing published yet), `incompatible` (no build for this computer), `bad_signature`, `busy`, `rate_limited` (GitHub's limit), `install_failed`.

## Updates

Tauri updater, signature-checked against the public key compiled in from `src-tauri/updater.pub` (or build-time `TEKWORKS_UPDATER_PUBKEY`). Endpoint: build-time `TEKWORKS_UPDATER_ENDPOINT`, default `<base>/api/app/v1/updates/<channel file>` where the file is `latest.json` (stable) or `latest-beta.json` (beta). The endpoint and key are not settings. With no key, `canInstall` is false and `reason` says so. A 404 from the endpoint means "no release published", reported as not available, not an error.

The server serves `GET /api/app/v1/updates/<file>` (no auth): the two manifests and the bundle files next to them. Manifests are sent `no-store`. The manifest's bundle URLs point back at this route.

### Which files are accepted

The release key also signs `twc`, so a good signature is not enough. After the plugin has checked it, Rust requires the signed comment to name an app bundle of the kind this install takes, at the offered version: file name (spaces read as `-`) `TekWorks-Central_<version>_…` ending `.AppImage`, `.deb`, `.rpm`, `-setup.exe`, `.msi` or `.app.tar.gz` as installed here, or `TekWorks-Central.app.tar.gz` on macOS. Anything else is refused and not installed. Renaming the product means shipping the app that accepts the new name first.

### Windows: the former name

Builds up to 0.1.0 were installed as `TekWorks`. The NSIS installer removes that installation after installing `TekWorks Central`: its program files, shortcuts (replaced by ones for the new name) and uninstall entry, moving the start-on-login entry to the new program. The bundle identifier is unchanged, so settings, data and the stored sign-in stay. A taskbar pin of the old program is not recreated. The old install is left in place, with its entry, if its program cannot be removed. Uninstalling `TekWorks Central` also removes its start-on-login entry.

### Installing

Automatic installs are off by default; checking (`autoCheckUpdates`) is on.

**Off:** a notice at the top offers **Install** and a close button. Install shows progress, then "restart to finish" with a Restart button; the app never restarts by itself. Closing hides the notice for that version only; Settings, Updates still offers it. A build that cannot install says why and offers no Install button. On Windows, Install downloads and verifies, and the installer runs at the restart.

**On** (opted in): any check that finds a version (and, while `autoCheckUpdates` is on, one made by Rust shortly after launch and every 6 hours) downloads, installs and restarts without asking, whether the window is open, minimised or hidden, and whatever notices were closed. Before restarting, what is being sent finishes and the database is flushed. The app returns in the same visibility (hidden only if the background is still opted in) and lists "Updated to X". A version whose install was started is not tried again automatically unless the app comes up as it (or newer): a cancelled password prompt, a failed or ineffective install cannot loop. A failed download is retried at the next check.

## UI layout

Left sidebar, top to bottom: **Discover**, **Home**, **Notifications** (with the unread count), then a section headed **Tools** listing the installed tools (add-ons are not listed: they have no screen; a tool that cannot run now is dimmed). Bottom, pinned: **Console**, then a section headed **Account** holding Services, Licenses, Profile, Settings, and the sign-in/out control. The Tools list comes from `tools_installed`; there is no compiled-in registry. Settings has sections for notifications (mutes) and for data and sync. Routes: `/`, `/discover`, `/discover/tools/:id`, `/discover/articles/:slug`, `/notifications`, `/tools/:id`, `/tools/:id/settings`, `/console`, `/account/services`, `/account/licenses`, `/account/profile`, `/account/settings`.

Services, Licenses and Profile need a session and show a sign-in prompt without one. Discover, Home, installed tools, Console and Settings work signed out.

Console shows only an **Install central-cli** button until `twc` is installed, then the output, a one-line input (up and down recall earlier lines), Stop while a command runs, and a button to check for a newer `twc`. It says that `twc` has its own sign-in. Output is kept while other pages are open.

`signedIn` with `user: null` means a stored session whose profile is not cached. The UI then calls `account_me` until it succeeds (at once, every 10s, and on request), showing an offline state with Retry and Sign out meanwhile, never an endless spinner. Success emits `auth-changed`.

Frameless window with the app's own title bar by default (`data-tauri-drag-region`), unless `nativeDecorations`.
