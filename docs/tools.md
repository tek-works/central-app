# Writing a tool

The rules are in [tools-contract.md](tools-contract.md). This is how to build, pack and sign one. `examples/sample-tool`, `examples/sample-addon` and `examples/sample-wasm` (logic in Rust, compiled to WebAssembly) are small working examples; `sdk/tekworks.d.ts` types the API.

## Layout

```
my-tool/
  tool.json
  icon.png        optional, PNG, at most 256 KiB
  ui/
    index.html
    ...           your scripts, styles, images, fonts
```

Only these three go into a package; anything else in the folder (sources, `node_modules`, `engine-dev`) is left out. Build whatever you like into `ui/`.

```json
{
    "manifestVersion": 1,
    "id": "my-tool",
    "name": "My tool",
    "version": "1.0.0",
    "summary": "One line.",
    "author": "You",
    "minAppVersion": "0.1.0",
    "entry": "ui/index.html",
    "category": "network/diagnostics",
    "permissions": ["net.http"],
    "data": {
        "declarationVersion": 1,
        "web": false,
        "types": [{ "id": "results", "name": "Results", "description": "Exactly what each record holds." }]
    },
    "extensionPoints": [],
    "addon": null
}
```

- Unknown fields are refused.
- `category` (optional) is where the tool appears in the sidebar: `group` or `group/sub-group`, in lower case, digits and `-`. Names and icons the app knows are in `src/lib/tools/categories.ts`; use one of those where it fits. Without it the tool is under **Other**.
- `version` is plain `MAJOR.MINOR.PATCH`. A lower version is never installed over a higher one.
- At most 18 data types. `alerts` and `monitor-results` are reserved. A tool with the `monitors` permission gets a `monitor-results` type from the app, with the app's own description.
- With `web: true` the member may turn on web sync per data type, and alerts. Raise `declarationVersion` whenever what a type holds changes.
- File names are printable ASCII without `< > : " | ? * \ % #`, no component starts with a space or ends with a space or dot, no Windows device names, and no two names differ only in case. At most 200 characters and 12 levels.
- 20 MiB packed, 60 MiB unpacked, 2000 entries.

## The page

TekWorks frames `entry` and adds the SDK (`window.tw`) before your first script. Do not bundle `sdk/tekworks.js`.

The page's policy allows only its own files:

- no inline `<script>`, no `eval` (WebAssembly compiles, see below), no inline event handlers (`onclick="..."`); inline styles are fine;
- no network of any kind: use `tw.net`;
- no cookies, `localStorage`, IndexedDB or service workers: use `tw.storage`;
- no form submission, popups, `alert`/`confirm`, downloads or navigation: use buttons and `tw.files.save`;
- relative URLs for your own files; module scripts work.

Follow the theme with `:root[data-theme="dark"]` and size in `rem`: the SDK sets the attribute and the root font size from the app's settings. Treat everything that came from the network as text, never as HTML.

## Functions

Every call returns a promise; a failure rejects with `{ code, message }`. Permissions are checked by the app on each call.

| Function | Needs |
| --- | --- |
| `tw.app.info()` | |
| `tw.storage.put/query/delete`, `tw.storage.kv.get/set/delete` | |
| `tw.net.resolve` | `net.dns` |
| `tw.net.tcpConnect` | `net.tcp` |
| `tw.net.tcpScan` | `net.tcp` and `net.scan` |
| `tw.net.http` (GET and HEAD) | `net.http` |
| `tw.alerts.raise` | `notifications` |
| `tw.monitors.set/list/remove` | `monitors`, plus the net permission of the kind |
| `tw.files.save` | `files.save` |
| `tw.sync.status/request` | |
| `tw.wasm.bytes/instantiate` | |

Limits:

- Net operations (all but `tcpScan`): 8 at once, bursts of 60 then 10 a second; timeout 100 ms to 30 s; response body 256 KiB (`truncated`). Redirects are returned, not followed. `Host`, `User-Agent` and connection headers cannot be set.
- A name is resolved once and the connection goes to that answer. Without `net.private`, a name with any local address is refused (`blocked_address`). Multicast and broadcast are never reachable.
- Storage: a record is an object of at most 4 KiB, series at most 120 characters; 200 000 records per tool (oldest go first); 500 keys of at most 16 KiB.
- Alerts: bursts of 10, then one every 6 seconds. Monitors: 50, every 30 s at most. Saved files: 10 MiB.

Monitors run while TekWorks runs, whether or not the tool is open. They never turn on background running.

### `tcpConnect` and `tcpScan`

`tcpConnect({ host, port, timeoutMs })` answers `{ open, reason, latencyMs, address, error }`. `reason` is `open`, `refused`, `timeout`, `unreachable` or `error`; use it, not the text of `error`. `latencyMs` is given for `open` and `refused`.

For more than a handful of ports use `tcpScan`, which runs in the app:

```js
const stop = new AbortController();
const scan = await tw.net.tcpScan({
    host: "192.0.2.10",
    ports: [22, 80, 443], // tried in this order
    timeoutMs: 1000, // 100 to 30000
    signal: stop.signal,
    onProgress: ({ done, total, results }) => {}, // results since the last call
});
// { address, total, done, cancelled, error, durationMs, results: [{ port, reason, latencyMs }] }
```

- The name is resolved once (IPv4 preferred) and the whole scan goes to that one address, under the rules above.
- Up to 65,535 ports in one call, repeats ignored. One scan per tool at a time; a second fails with `limit`.
- 200 connections a second after a first burst of 100, at most 128 waiting at once in the whole app. So 1,000 ports take about 5 seconds and all 65,535 about 5.5 minutes; many ports that never answer make it slower.
- Aborting `signal` stops the connects; the call still resolves, with `cancelled: true` and what was found. Closing the tool stops them too.
- The final `results` are in ascending port order and hold every port tried.

The manifest needs `"minAppVersion": "0.2.0"` or later for `tcpScan`, `net.scan` and WebAssembly.

## WebAssembly

Put the `.wasm` under `ui/` and load it with the SDK; the page cannot `fetch` it:

```js
const { instance } = await tw.wasm.instantiate("logic.wasm", imports);
const bytes = await tw.wasm.bytes("logic.wasm"); // a fresh Uint8Array
```

Paths are relative to the page and must be the tool's own `.wasm` files. `WebAssembly.instantiateStreaming` does not work, and loaders that `fetch` their module (the default of many binding generators) must be given the bytes instead; with `wasm-bindgen --target web`, `await init({ module_or_path: await tw.wasm.bytes("pkg/x_bg.wasm") })`. There are no workers or shared memory: a long call blocks the window, so split long work into pieces.

The policy's `'wasm-unsafe-eval'` allows compiling any bytes the page holds, not only packaged ones. WebAssembly can do nothing the page's script cannot: it reaches the app and the network only through the functions the page hands it.

`examples/sample-wasm` is a Rust crate with no dependencies: `rustup target add wasm32-unknown-unknown`, then `examples/sample-wasm/build.sh` writes `ui/checksum.wasm`. Run it before loading or packing the folder; the crate itself is not packaged.

## Engines

A tool that needs what a sandboxed page cannot do (packet capture, raw sockets, a database, running while the app is closed) may bring a native program. [engine-contract.md](engine-contract.md) is the specification; in short:

```json
"repository": "you/my-tool",
"engine": {
    "protocol": 1,
    "capture": false,
    "targets": {
        "linux-x86_64": { "asset": "my-tool-linux-x86_64", "sha256": "…", "size": 4812345 }
    }
},
"permissions": ["engine"]
```

- The engine is not sandboxed, and the member is told so. Only signed packages are installed, and the signed manifest names the hash of each engine.
- Publish each `asset` in the GitHub release tagged `v<version>` of `repository`, at most 64 MiB each. Build them first, put their hashes and sizes in `tool.json`, then pack and sign.
- It is started as `<engine> serve --data-dir <dir> --endpoint <socket or pipe> --token-file <file> [--exit-with-stdin]` and speaks newline-delimited JSON: `hello`, `shutdown`, `status`, and `sync.config` / `sync.take` / `sync.ack` for web sync. Keep nothing outside `<dir>`.
- The page talks to it with `tw.engine.status()`, `tw.engine.call(method, params)`, `tw.engine.on(event, listener)`, `tw.engine.restart()` and `tw.engine.captureSetup()`.
- An `alert` event is listed by the app (permission `notifications`). When no client is connected, show desktop notifications yourself.
- Whether it runs in the background, how it updates and whether it may capture packets are the member's settings; the tool cannot change them.

## Updates from GitHub

With `repository` set, publishing a release is enough to update members: the app looks at the repository's latest release (not a draft or pre-release), tagged `v<version>`, for the assets `<id>-<version>.twtool` and `<id>-<version>.twtool.sig`. They must be signed with the tools key and name the same `repository`, or they are not offered. The newest of that and the catalogue wins. Members update from the tool's page, its settings, or **Settings → Updates**; each tool can be set to off, notify (default) or install. A premium tool updates this way only for a signed-in member who is entitled to it.

To take a release back, withdraw that version in the catalogue (deleting the GitHub release alone does not reach members who already saw it), or remove the tool.

## Hosted monitors

With the `hosted.monitors` permission, `tw.hosted.list/put/delete/results` manage monitors that TekWorks' servers run for the signed-in member. Signed out, they reject with `signed_out`.

## Add-ons

An add-on has `addon` and no `entry`, with `data.types` and `extensionPoints` empty or left out:

```json
"addon": {
    "target": "my-tool",
    "targetVersions": { "min": "1.0.0", "below": "2.0.0" },
    "entry": "ui/addon.js",
    "uses": ["result-details"]
}
```

Its script runs in the target's page after the target's scripts, shares its data, and while enabled both have both permission sets. It may ask for `monitors` only if the target does. The tool offers points and the add-on contributes to them; either may run first:

```js
// tool
tw.extensions.on("result-details", (contribution) => { ... });
// add-on
tw.extensions.add("result-details", { ... });
```

## Developer mode

Debug builds of the app only (`npm run desktop`): load the unpacked folder from the app (`dev_tool_load`), approve its permissions, and use reload after editing. Reload refuses added permissions; load the folder again to approve them. Release builds have no unsigned path and drop developer-mode tools.

For a tool with an engine, put the built program at `engine-dev/<asset>` (the asset name of this computer's target) and give the target a `sha256` of 64 zeros and a `size` of 1 until you release. Reload copies it again. `TEKWORKS_DEV_TOOLS=/path/to/my-tool npm run desktop` loads the folder at start without the picker.

## Packing and signing

```sh
node scripts/pack-tool.mjs path/to/my-tool            # writes tool-packages/
node scripts/pack-tool.mjs path/to/my-tool --out dir --key file
```

It writes `<id>-<version>.twtool` and `.twtool.sig`: upload both on the website to publish. The signature is minisign's, as `tauri signer sign` produces, made with the TekWorks **tools** key (default `~/.tauri/tekworks-tools.key`, or `TEKWORKS_TOOLS_KEY`; password in `TEKWORKS_TOOLS_KEY_PASSWORD`). The app verifies it against `src-tauri/tools.pub` before reading the package, so a package signed with any other key does not install. The key stays off servers and out of repositories.

For your own builds, make a key with `npx tauri signer generate` and build the app with `TEKWORKS_TOOLS_PUBKEY` set to its public half.

Check what you packed against the app's own rules:

```sh
cd src-tauri && TEKWORKS_PACKED="$PWD/../tool-packages" cargo test -p tekworks-core packed -- --ignored
```

## The sandbox

A tool page is an `<iframe sandbox="allow-scripts">` on the `twtool:` protocol. What keeps it there (`src-tauri/src/frames.rs`):

1. An opaque origin, from the attribute and again from the response's CSP.
2. A CSP whose only sources are the session's own folder, with `connect-src 'none'`; `'wasm-unsafe-eval'` is its one addition, for WebAssembly. The folder's name is random per opening.
3. The app's CSP `frame-src`, so the frame cannot navigate anywhere else.
4. Tauri's invoke key, which only the top frame is given.
5. Linux: Tauri's `ipc` message handler, which WebKitGTK offers to every frame, is removed.
6. Linux: link preconnect, preload, prefetch and WebRTC are switched off. If preconnect cannot be, no tool opens.
7. Linux: a tool page is refused as the top document.

`scripts/frame-probe.sh` checks this on the real webview (Linux, `xvfb-run`): a hostile tool, told the invoke key, tries IPC, the network, other tools, the app and the disk. A control run with the app's own protections off must leak, and the real run must not. Run it after changing Tauri, wry, the CSPs or the protocol.

**Open gap.** A `<link rel="dns-prefetch">` added by script makes WebKit resolve the name. Nothing is connected or sent to it, but the name itself reaches DNS, so a tool could pass data out in host names. The probe fails on this unless run with `PROBE_ALLOW_DNS_GAP=1`. WebKit skips DNS prefetch when the system's proxy resolver reports a proxy; the app does not rely on that.

**Not verified.** Windows and macOS have not been probed; steps 5 to 7 are Linux only.

A tool shares the app's web process: one that loops forever freezes the window.
