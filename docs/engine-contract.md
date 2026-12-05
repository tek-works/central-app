# Engines, tool settings, updates and hosted monitors

Extends [tools-contract.md](tools-contract.md). This repository is public: describe only what the app and tool authors need.

An **engine** is a native program that belongs to a tool, for work a sandboxed page cannot do (packet capture, raw sockets, a database, running while the app is closed). It is **not sandboxed**: it runs as the member, so installing a tool with an engine means trusting its code. Only packages signed with the TekWorks tools key are installed, and the prompt says plainly that the tool runs a program on this computer.

## Manifest additions

```
"repository"?: "owner/name"            GitHub repository; enables update checks. Required with an engine.
"engine"?: {
  "protocol": 1,
  "capture": boolean,                  offers the optional capture setup
  "targets": { "<target>": { "asset": filename, "sha256": 64 lowercase hex, "size": 1..67108864 } }
}
```

- `<target>`: `linux-x86_64`, `linux-aarch64`, `windows-x86_64`, `macos-x86_64`, `macos-aarch64`. At least one.
- `asset`: `^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$`. The URL is always derived: `https://github.com/<repository>/releases/download/v<version>/<asset>`. A manifest never names a URL.
- Permission `engine` ("Run a program on this computer, outside the sandbox") is required exactly when `engine` is present. Add-ons may have neither.
- Permission `hosted.monitors` ("Create monitors that TekWorks' servers run for you").
- No engine for this computer: the tool is shown as not available for this system.

The package signature covers the hashes, so the engine needs no signature of its own. The app downloads it during install and update, follows redirects only to `github.com`, `objects.githubusercontent.com` and `release-assets.githubusercontent.com`, checks size and SHA-256, and checks the hash again before every start. Install is atomic: no engine, no install.

The engine is downloaded after the member approves (`tool_install_confirm`). A failed or wrong download leaves what was installed, and the plan, which can be confirmed again.

Debug builds only: a developer-mode folder may hold `engine-dev/<asset>`, used in place of the download; the manifest's `sha256` and `size` are ignored (use 64 zeros and 1), and the file is hashed as it is loaded. `TEKWORKS_DEV_TOOLS=<folder>[:<folder>]` (`;` on Windows) loads and approves such folders at start.

## Running

```
<engine> serve --data-dir <dir> --endpoint <socket path or pipe name> --token-file <file> [--exit-with-stdin]
```

- `<dir>` is the tool's own engine data folder (mode 0700). The token file (0600) is written by the app: 64 hex characters.
- Endpoint: a Unix socket inside `<dir>` (0600), falling back to a short per-user path if too long for a socket; on Windows a named pipe `\\.\pipe\tekworks-engine-<toolId>-<16 hex of the data dir>`, rejecting remote clients. Anyone on the computer can create a pipe of that name, so the engine must set the pipe's owner to the user it runs as and allow only that user and SYSTEM (SDDL `O:<user SID>D:P(A;;GA;;;<user SID>)(A;;GA;;;SY)`, which also holds when it runs elevated). Naming the owner is required: left to the token's default, an elevated process's pipe belongs to the Administrators group (`S-1-5-32-544`), which the app does not accept. The app opens the pipe with identification-level impersonation and, before `hello` and the token, closes it unless its owner (`GetSecurityInfo`) is the app's own user or SYSTEM (`S-1-5-18`).
- A second `serve` on an endpoint that answers exits 0.
- `--exit-with-stdin`: exit when stdin closes. Used when background running is off.
- An engine must keep nothing outside `<dir>`.

## Protocol 1

Newline-delimited UTF-8 JSON, one message per line, at most 4 MiB.

```
request   { "id": integer, "method": "a.b", "params": any }
reply     { "id", "ok": true, "result": any } | { "id", "ok": false, "error": { "code", "message" } }
event     { "event": "name", "data": any }
```

Replies may arrive out of order. The first request on a connection is `hello {token, protocol: 1}` → `{version, protocol: 1, pid}`; anything else first, or a wrong token, closes the connection. Several clients may be connected. Reserved methods:

| Method | |
| --- | --- |
| `hello` | above |
| `shutdown` | stop cleanly |
| `status` | `{version, capture: {available: bool, granted: bool, detail: string}}` plus whatever the engine adds |
| `sync.config` | `{enabled: dataTypeId[]}`: the data types the member consented to. An engine queues nothing for other types and drops what it queued for a type turned off |
| `sync.take` | `{dataType, limit: 1..500}` → `{records: [{id: uuid, time: ISO, series: 0..120, data: object <= 4 KiB}], cursor: string\|null}` |
| `sync.ack` | `{dataType, cursor}`: those records were accepted |

Event `alert {id: uuid, time: ISO, severity: "info"|"warning"|"critical", title: 1..120, message: 0..500, desktop: bool}`: the app lists it (permission `notifications`) and, when `desktop`, shows an OS notification; consented tools also forward it through web sync alerts. With **no client connected** the engine shows desktop notifications itself.

The app drains `sync.take` every 30 s into its web sync queue while it is running (tray included). Records wait in the engine while the app is closed.

## Calls from the tool page

SDK (`tw.engine`), forwarded by Rust after checking the `engine` permission:

- `tw.engine.status()` → `{state: "starting"|"running"|"stopped"|"unsupported"|"failed", version: string|null, error: string|null, background: boolean, capture: {available, granted, detail}|null}`
- `tw.engine.call(method, params)`: `method` matches `^[a-z][A-Za-z0-9]*(\.[a-z][A-Za-z0-9]*){0,3}$`, at most 64 characters, not `hello`, `shutdown` or `sync.*`; `params` at most 1 MiB serialised. Rejects with the engine's `error`, or `engine_unavailable`, or `timeout` (60 s).
- `tw.engine.on(event, listener)` → unsubscribe. Engine events other than `alert` reach every open session of the tool as the app event `engine-event {event, data}`.
- `tw.engine.restart()`, `tw.engine.captureSetup()`: the latter opens the **app's own** prompt; the page can never elevate anything.

## Capture setup

Optional, started by the member, with a prompt saying what changes and how to undo it. The app never runs a tool's engine with administrator rights.

- **Linux**: one `pkexec` script, written by the app, is handed the engine on its standard input (root opens no path the member can change), copies it to `/usr/local/lib/tekworks/engines/<uid>/<toolId>/engine`, checks the SHA-256 of the **copy**, makes it runnable by the member only and runs `setcap cap_net_raw+ep`. That one capability is all that is granted: any program of the member's can run the copy, so it gets no `cap_net_admin`. An engine must capture with `cap_net_raw` alone (a receive buffer beyond `rmem_max` is the only thing lost). "Member only" is `root:<primary group>` mode 0750 when that group is theirs alone (named like them, no one else in it), else `root:root` 0700 with an ACL for the user (`setfacl`; without it setup is refused). A copy of an older version keeps its rights until it is set up again or removed. The app runs that copy while its hash matches the installed version; after an update it asks again.
- **macOS**: an app-written script run with `osascript ... with administrator privileges` installs a LaunchDaemon that gives a `tekworks-capture` group (the member added to it) read and write on `/dev/bpf*`.
- **Windows**: no elevation by the app. The engine uses Npcap when it is installed; the prompt links to `https://npcap.com/`.
- Removal undoes it. Uninstall offers removal. On Linux it is preselected, and a member who unchecks it is shown the command that deletes the copy later. On macOS removal is for the whole Mac, whichever tools and programs used it: the app says so and does not preselect it.
- The engine reports what it can actually do in `status.capture`; the app does not guess.

## Tool settings

Per installed tool, in the app's own screen (never set by the tool):

| Setting | Default | |
| --- | --- | --- |
| Enabled | on | off stops the engine and monitors |
| Run in background when the app is closed | off | engines only: adds a login item (systemd user unit, LaunchAgent, or `HKCU` Run value) running `serve` without `--exit-with-stdin`, and leaves the engine running on quit |
| Updates | notify | `off`, `notify`, `install`. `install` applies by itself only when nothing new is asked for |
| Notifications | on | |

Disable and uninstall remove the login item and stop the engine. Stopping (also before an update) asks the engine, then has the service manager stop it, and kills the process that still listens on its endpoint, as the system names that process (`SO_PEERCRED`, `GetNamedPipeServerProcessId`). A start that is never answered leaves no process behind. "Delete local data" deletes the engine data folder.

A login item outlives the app it was made by, so it looks for it first. The systemd unit is `Type=exec`, has `ConditionPathExists=<app program>` and gives up after 5 starts in 300 s; the LaunchAgent runs `/bin/sh -c '[ -e "$0" ] || exit 0; exec "$@"' <app program> <engine> serve ...` with `ThrottleInterval` 30. The Windows uninstaller deletes the `TekWorks engine *` values that start the program it removes. Removing the app (a `.deb` or AppImage deleted by hand, or the app dragged to the Trash) therefore starts no engine at the next sign-in, but leaves one already running until then, and leaves the unit or LaunchAgent file, which does nothing. `scripts/install.sh --uninstall` also disables and deletes the Linux units. Engine data and capture setup stay.

A systemd unit or LaunchAgent runs the engine file directly (the LaunchAgent through the line above), so a start made by the system at sign-in is not hash-checked; every start made by the app is. A Windows `Run` value is limited to 260 characters, so it runs `"<app>" --start-engine "<data dir>\launch.json"`. The launch file is only a pointer: the app requires it to be in its own data folder, takes the program and hash from the installed tool's signed manifest, requires the launch file to name the same, starts the engine only if the tool is still enabled and set to run in the background, and exits without a window.

The app restarts an engine that stops, waiting 1 s and doubling to 60 s; after 8 short runs in a row it reports `failed` until asked to restart.

## Updates from GitHub

Publishing a signed GitHub release updates the tool's users. Release tags are `v<version>`. For a tool with `repository`, the app reads `https://api.github.com/repos/<repository>/releases/latest` (with `If-None-Match`; on start, every 6 hours, and on "Check for updates"). The release's assets `<toolId>-<version>.twtool` and `<toolId>-<version>.twtool.sig` are the update. Everything in the install rules applies: signature, manifest id and version equal to the asset's name, never a downgrade, same two-step plan; the new manifest must name the same `repository`. The newest compatible version of the catalogue and GitHub wins, in `install` mode too. No credentials are sent.

A release is offered only after its package has been downloaded and has passed these checks. An automatic check does not ask again within 10 minutes. `install` waits while the tool's page is open. With `off`, GitHub is asked only on "Check for updates".

**Premium tools** come from GitHub only while the member is signed in and the catalogue last said they are entitled; a lapsed one is never updated.

**Withdrawal.** The catalogue takes a release back in two ways, both of which cover GitHub:

- The tool's entry lists the version: `withdrawnVersions: string[]`, highest first, on each item of `GET /api/app/v1/tools` and on `GET /api/app/v1/tools/{id}` (always sent, `[]` when none; the app reads an absent one as none, and reads the detail's). A listed version is not offered or installed, from GitHub or anywhere. The server never names it in `latest` or `versions`, and its download is 404.
- It no longer has the tool: with no published, not withdrawn version left, the detail is 404 (`not_found`) and the tool drops from the list, so no `withdrawnVersions` arrives. No version of it is then offered or installed, from GitHub either, and the withdrawn list kept from before stays.

Both apply to an update already offered or prepared (`tool_install_confirm` refuses it). The app keeps the last answer with the installed tool, so they hold while the catalogue cannot be reached; the next answer replaces them. An installed version that is withdrawn stays installed. Before preparing an update the app asks the catalogue again.

## Hosted monitors

SDK (`tw.hosted`), permission `hosted.monitors`. The app calls TekWorks with the member's sign-in; the page never sees a token. Signed out rejects with `signed_out`.

- `tw.hosted.list()` → `{monitors: HostedMonitor[], limit, used, minIntervalSec}`
- `tw.hosted.put(monitor)` → `HostedMonitor` (creates or replaces by `id`)
- `tw.hosted.delete(id)` → `{ok: true}`
- `id` is a UUID, and the app drops the read-only fields from what `put` is given and sends the id in its lower-case hyphenated form. While the server has no such routes, or when it answers 503 `unavailable`, calls reject with `unavailable`.
- `tw.hosted.results(id, {from, to, maxPoints})` → `{points: [{time, up: 0..1, latencyMs|null, lossPct, worker: string|null}]}`

Server API (`/api/app/v1`, bearer): `GET /hosted-monitors`, `PUT /hosted-monitors/{id}`, `DELETE /hosted-monitors/{id}`, `GET /hosted-monitors/{id}/results?from=&to=&maxPoints=` with those bodies.

```
HostedMonitor = {
  id: uuid, name: 1..60, enabled: boolean,
  target: { host: 1..253 (public name or address), port: 1..65535|null, protocol: "tcp"|"udp"|"icmp" },
  sequence: SequenceRef,
  intervalSec: integer, timeoutMs: 100..30000,
  // read only
  state: "up"|"down"|"degraded"|"unknown", lastCheckedAt: ISO|null, lastLatencyMs: number|null
}
SequenceRef = { builtin: id, params?: { string: string } } | { custom: { transport: "tcp"|"udp"|"tls", steps: Step[] } }
```

`Step` is the engine's sequence step (the tool's own documentation). The server limits: at most 8 steps, 1400 bytes of payload in all, delays totalling 5 s, public addresses only, a minimum interval (`minIntervalSec`) and a monitor count (`limit`) that depend on the account. Over the limit is 403 `limit`.

How the server behaves:

- `PUT`: the body's `id` must match the path's. An unknown built-in sequence id is refused. The minimum interval is checked only when `enabled` is true.
- A monitor an administrator has switched off is reported with `enabled: false`; trying to enable it is 403 `forbidden`.
- `DELETE` is idempotent: it answers `{ok: true}` whether or not the monitor was there.
- Results: without `from` and `to`, the last 24 hours; `maxPoints` is 1..5000, 400 when left out.
- 503 `unavailable`: hosted monitoring cannot be used at the moment.
- Saving or enabling can be refused with 403 `forbidden` (the host is blocked), 403 `limit` (the account's monitor count, or too many monitors on that host across all members), or 400 `invalid_request`: ports 25, 135, 137-139, 445, 465, 587, 2525, 6667 and 6697 refuse custom sequences and built-ins given parameters, and the `expect` timeouts of a custom sequence may total 30 s at most.

The `message` of a refusal is written for the member: the app passes `code` and `message` to the tool unchanged, and a tool should show the message.
