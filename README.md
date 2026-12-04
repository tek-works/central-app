# TekWorks Central

The TekWorks Central desktop app: Tauri 2, React 19, TypeScript, Tailwind 4.

[docs/contract.md](docs/contract.md) defines the server API, the IPC between the
webview and Rust, the settings and the layout. Change it first, then the code.

## Develop

Node 20.19 or newer; the desktop build also needs Rust and Tauri's system
packages.

```sh
npm ci
npm run desktop        # the app (tauri dev)
npm run dev            # the UI alone on http://localhost:1420, with a mock backend
npm run check          # typecheck, lint, tests
npm run build          # typecheck and bundle to dist/
npm run desktop:build  # installers
```

In a plain browser the mock in `src/dev/mock.ts` answers every command. Query
parameters choose a scenario, for example
`http://localhost:1420/?signedIn&update#/account/licenses`. The mock is not part
of production builds. Discover and tool scenarios (`installed`, `offline`,
`syncreq` and others) are listed in `src/dev/mock-tools.ts`.

## Layout

| Path | What |
| --- | --- |
| `src/lib/ipc` | The only place that calls Rust; every reply is parsed with zod |
| `src/lib/{auth,settings,update,account,data}` | State and its rules |
| `src/lib/tools` | Discover and installed tools; `bridge.ts` is the tool frame's `postMessage` bridge |
| `src/components`, `src/routes` | Shell and screens |
| `src-tauri` | The Rust shell |
| `src-tauri/core/src/data` | Local tool storage, web-sync consent, queue and notifications |

## Tools

Discover lists the tools and articles TekWorks publishes. An installed tool runs
in a sandboxed frame with no network and no access to the app; it asks for
things by message, and Rust checks each request against the permissions you
approved. See [docs/tools-contract.md](docs/tools-contract.md).

## Console

The Console page runs [`twc`](https://github.com/tek-works/central-cli), the
TekWorks Central command line client. The app downloads it on request, checks
its signature against the app's release key and runs only that program: it is
not a shell.

## Data

Everything a tool records stays on the computer unless the member turns on web
sync for that tool and data type. Local alerts only run while the app is
running; running in the background is opt-in.

## Licence

Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE). The TekWorks name and
logos are not covered by that licence.
