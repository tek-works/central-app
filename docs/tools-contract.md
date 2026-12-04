# Discover and tools contract

Extends [contract.md](contract.md) and [sync-contract.md](sync-contract.md). This repository is public: describe only what the app and tool authors need.

## Scope

Discover (tools and articles), the tool package format, signing, install/update/uninstall, the sandbox, the functions a tool may call, background monitors, add-ons, and the server catalogue. No real tool is part of this work; `examples/` holds a small sample for development and tests.

## Package

A `.twtool` file is a zip: `tool.json` at the root plus `ui/**` (and optionally `icon.png`). Limits: 20 MiB packed, 60 MiB unpacked, 2000 entries. No links, absolute paths, `..`, or names that collide case-insensitively.

`tool.json`:

```
{
  "manifestVersion": 1,
  "id": "^[a-z0-9][a-z0-9-]{1,47}$" (not "heartbeat"),
  "name": 1..60, "version": "MAJOR.MINOR.PATCH", "summary": 1..160, "author": 1..60,
  "minAppVersion": "x.y.z",
  "entry": "ui/index.html",
  "category"?: "group" | "group/sub-group", each part ^[a-z0-9][a-z0-9-]{0,31}$
  "permissions": Permission[],
  "data": { "declarationVersion": int >= 1, "types": DataType[] (as in sync-contract), "web": boolean },
  "extensionPoints": [{ "id", "description" }],
  "addon": null | { "target": toolId, "targetVersions": { "min": "x.y.z", "below": "x.y.z" }, "entry": "ui/addon.js", "uses": extensionPointId[] }
}
```

An add-on has `addon` set and no `entry`.

`category` is where the installed tool is listed in the sidebar, for example `network/diagnostics`. A tool without one is listed under **Other**. The app has its own names and icons for the ids it knows and turns any other id into words; a package never supplies the text of a heading. An add-on may carry one, but is not listed. An update may move its tool.

## Signing

The package bytes are signed with minisign (the format `tauri signer sign` produces) by the TekWorks **tools** key, a different key from the app updater's. The public half is compiled into the app (`src-tauri/tools.pub`, build-time override `TEKWORKS_TOOLS_PUBKEY`). The private half is never on a server or in a repository. The app verifies the signature before reading the zip, then requires the manifest's `id` and `version` to equal what was asked for. It never installs a lower version over a higher one. There is no "unsigned" path in release builds; debug builds may load an unpacked folder (developer mode) for tool authors.

## Install and update

Two steps. `tool_install_prepare` downloads the package, verifies it and returns a plan read from the package itself (version, the full permission list, what is new, data types, add-on effects); nothing is installed. `tool_install_confirm` installs that plan, given exactly the permission ids the member was shown; `tool_install_cancel` drops it. Plans expire after 10 minutes. An update takes the same two steps; the UI skips the dialog only when nothing new is asked for.

## Permissions

| Permission | Allows |
| --- | --- |
| `net.dns` | resolve names |
| `net.tcp` | open TCP connections to public addresses |
| `net.http` | HTTP(S) requests to public addresses |
| `net.private` | lets the net permissions also reach private, loopback and link-local addresses |
| `notifications` | raise local alerts |
| `monitors` | run scheduled checks while the app is running |
| `files.save` | offer a file to save through a system dialog |

Storage in the tool's own namespace needs no permission. The member approves the exact list before install; an update that adds a permission needs approval again. Checks are made in Rust on every call, on the resolved address (no DNS rebinding), with limits on concurrency, rate, response size and timeouts.

## Sandbox

A tool's UI runs in an `<iframe sandbox="allow-scripts">` with an opaque origin, served by the app from a custom protocol that reads only that tool's installed folder, with a CSP allowing its own scripts, styles, images and fonts and **no network** (`connect-src 'none'`). It has no access to Tauri IPC; this must be verified on the real webview, not assumed. Opening a tool (`tool_open`) makes a session with its own random address; every call goes to Rust as `tool_call { sessionId, method, params }`, and Rust derives the tool and its permissions from the session. It talks to the app by `postMessage`; the app page maps the frame's window to the session, never reading an id from the message, and forwards to Rust. Closing the frame ends the session (`tool_close`). The app's CSP lets frames load only from that protocol.

Messages: tool to app `{ tw: 1, id, method, params }`; app to tool `{ tw: 1, id, ok: true, result }` or `{ tw: 1, id, ok: false, error: { code, message } }`; app events `{ tw: 1, event, data }` (`theme`, `monitor-result`, `visibility`).

Methods: `app.info`; `storage.put/query/delete` (data type, series, time range, paged), `storage.kv.get/set/delete`; `net.resolve`, `net.tcpConnect` ({host, port, timeoutMs} → {open, latencyMs, error}), `net.http` ({url, method: GET|HEAD, headers, timeoutMs} → {status, headers, body capped, latencyMs, tls}); `alerts.raise`; `monitors.set/list/remove`; `files.save`; `sync.status`, `sync.request` (opens the app's own consent prompt; a tool can never grant itself anything). A small SDK for tool authors lives in `sdk/`.

## Monitors

Declarative, run by Rust while the app is running (including in the tray), even with the tool's UI closed: `{ id, name, kind: "tcp"|"dns"|"http", target, intervalSec: 30..86400, failuresBeforeAlert: 1..10, enabled }`. Needs `monitors` plus the matching net permission. Results are stored as records, a state change raises a local alert, recovery is reported, time not running is recorded as a gap, and sync applies only per the member's consent. Disabling or uninstalling the tool stops them. A monitor never turns on background running by itself.

## Add-ons

An add-on's script is loaded into the target tool's frame after the tool, and registers only through the extension points the tool declares (SDK `tw.extensions`). It therefore shares the tool's data, and while enabled the frame has both permission sets; the install prompt must say so. An add-on is disabled (not removed) when the tool version is outside its range, the tool is removed, or access lapses; its data stays.

## Uninstall

Removes the files and monitors. Asks whether to delete local data and, separately, the web copy. An access lapse never deletes data.

## Server API (`/api/app/v1`, bearer optional unless stated)

`access` is `"free"` or `"premium"`. For now only members the server considers entitled get premium downloads (admins until a Premium product exists). Premium details are visible to everyone; downloads are not.

| Method, path | Response |
| --- | --- |
| `GET /tools?cursor=&q=` | `{ items: ToolSummary[], nextCursor }`; published tools only |
| `GET /tools/{id}` | `ToolSummary` + `{ description (markdown), versions: Version[] }` newest first |
| `GET /tools/{id}/icon` | the latest published version's `icon.png` (`image/png`), no bearer; 404 when it has none |
| `GET /tools/{id}/versions/{version}/download` | the package bytes; premium needs a bearer and entitlement (401 / 403 `forbidden`) |
| `GET /articles?cursor=` | `{ items: ArticleSummary[], nextCursor }` |
| `GET /articles/{slug}` | `ArticleSummary` + `{ body (markdown), url }` |

`ToolSummary` = `{ id, name, summary, author, access, entitled: boolean, addonFor: toolId|null, iconUrl: string|null, repoUrl: string|null (https), latest: Version }`
`Version` = `{ version, minAppVersion, permissions: string[], size: integer, sha256, signature: string (minisign signature file, base64 as tauri writes it), releasedAt, notes: string }`
`ArticleSummary` = `{ slug, title, summary, author, publishedAt, imageUrl: string|null, tags: string[] }`

Limits the server applies:

- lists are pages of 25, with an opaque `cursor`; `q` is at most 100 characters and matches id, name, summary and author;
- requests are rate limited per client address (429 `rate_limited`);
- a bearer that is sent and not accepted is 401 `unauthorized` on the tool routes, even where none is needed;
- `slug` is opaque: letters, digits, `-` and `_`;
- `iconUrl` and `imageUrl` are on the site's own origin or https. `iconUrl` changes with the version;
- a package is at most 20 MiB (60 MiB unpacked, 2000 entries), `tool.json` at most 64 KiB, `icon.png` at most 256 KiB, a signature file at most 4 KiB, release notes at most 4000 characters, a description at most 20 000;
- version parts have no leading zeros and at most 9 digits.

Admins publish through the website: upload a package and its signature; the server validates the zip and `tool.json`, verifies the signature against its configured public key (`TOOLS_PUBLIC_KEY`) and refuses a version that already exists. Publishing and unpublishing are per version; an unpublished version is not downloadable.

## App UI

Sidebar: **Discover** at the top, then Home, then **Tools** (installed tools, grouped by `category` and sub-category, each group folding and remembering it), with Account at the bottom as before. Discover has Tools (search, detail, permissions, Install / Update / Uninstall / Open, premium marked) and Articles (list and reader, "Open on website"). Browsing works signed out. Markdown is rendered without raw HTML. IPC commands for all of this are added to contract.md by the app side; the webview names ids, never URLs or paths.
