# TekWorks app

The TekWorks desktop app: Tauri 2, React 19, TypeScript, Tailwind 4.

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
of production builds.

## Layout

| Path | What |
| --- | --- |
| `src/lib/ipc` | The only place that calls Rust; every reply is parsed with zod |
| `src/lib/{auth,settings,update,account}` | State and its rules |
| `src/components`, `src/routes` | Shell and screens |
| `src/tools/registry.ts` | The tools; adding one is one entry |
| `src-tauri` | The Rust shell |
| `src-tauri/core/src/data` | Local tool storage, web-sync consent, queue and notifications |

## Data

Everything a tool records stays on the computer unless the member turns on web
sync for that tool and data type. Local alerts only run while the app is
running; running in the background is opt-in.

## Licence

Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE). The TekWorks name and
logos are not covered by that licence.
