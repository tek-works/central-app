The **TekWorks Central** desktop app: your TekWorks account, notifications and
a growing set of small, sandboxed tools for computer users, network engineers
and security engineers. It runs on Linux, Windows and macOS, and is built with
Tauri 2, Rust and React.

[![Latest release](https://img.shields.io/github/v/release/tek-works/central-app?label=release&color=22d3ee)](https://github.com/tek-works/central-app/releases/latest)
[![Licence](https://img.shields.io/badge/licence-Apache--2.0-22d3ee)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20macOS-22d3ee)

[Download](#download) · [Features](#features) · [Screenshots](#screenshots) ·
[Privacy and security](#privacy-and-security) · [Development](#development) ·
[Documentation](#documentation)

![The home screen, with installed tools grouped in the sidebar](docs/screenshots/home.png)

> The screenshots show the current `main` branch with example data. The tool
> system and the Console are newer than release 0.1.0 and arrive with the next
> release.

## Features

| | |
| --- | --- |
| **Account** | Sign in through the website; see your balance, services, licenses and profile |
| **Discover** | Browse TekWorks tools and articles, even signed out |
| **Tools** | Install only what you need; each is signed, sandboxed and asks for permission first |
| **Organised sidebar** | Installed tools are filed by category and sub-category, and groups fold away |
| **Monitors and alerts** | Tools can run scheduled checks and raise alerts on your computer |
| **Console** | Run `twc`, the TekWorks Central command line client, from inside the app |
| **Notifications** | Alerts from your tools and from the website in one list |
| **Updates** | Signed updates, with an optional fully automatic mode |
| **Background use** | Tray, start at login and start minimised are all off until you turn them on |
| **Appearance** | Dark and light themes, interface scaling, the app's own or the native window frame |

## Screenshots

| Discover | Installing a tool |
| :---: | :---: |
| ![The tool catalogue](docs/screenshots/discover.png) | ![The permissions asked for before a tool is installed](docs/screenshots/install.png) |
| **Port Hunt** | **Traffic Watch** |
| ![Port Hunt showing the open ports of an example host](docs/screenshots/port-hunt.png) | ![Traffic Watch listing example monitors](docs/screenshots/traffic-watch.png) |
| **Console** | **Notifications** |
| ![The Console running twc commands](docs/screenshots/console.png) | ![The notification list](docs/screenshots/notifications.png) |
| **Services** | **Settings** |
| ![Services with their status and renewal](docs/screenshots/services.png) | ![The settings screen](docs/screenshots/settings.png) |

## Download

Get the newest version from
[Releases](https://github.com/tek-works/central-app/releases/latest).

| System | File |
| --- | --- |
| Windows, 64-bit | `…-setup.exe` |
| macOS, Apple silicon and Intel | `….dmg` |
| Linux, any distribution | `….AppImage` |
| Debian and Ubuntu | `….deb` |

- The Windows and macOS builds are not yet code signed, so SmartScreen and
  Gatekeeper warn about them or block the first run.
- Linux needs WebKitGTK 2.42 or newer to open tools.
- Coming from 0.1.0 on Windows or macOS, uninstall it first: the app was then
  called "TekWorks".

## Tools

A tool is a small signed package with its own screen. Before it is installed you
see exactly what it may do, for example look up names, open TCP connections or
raise alerts, and where it will appear in the sidebar.

- It runs in a sandboxed frame with no network and no access to the app.
- It asks for things by message, and Rust checks every request against the
  permissions you approved.
- It never gets administrator rights.
- Uninstalling asks separately about its data on this computer and any web copy.

Writing one is described in [docs/tools.md](docs/tools.md), with working samples
in [`examples/`](examples). [Port Hunt](https://github.com/tek-works/port-hunt),
a TCP port scanner, is a complete tool to learn from.

## Console

The Console page runs [`twc`](https://github.com/tek-works/central-cli). The app
downloads it when you ask, checks its signature against the app's release key
and runs only that program: it is not a shell. `twc` signs in as its own device
and can also be used on its own, including over SSH.

## Privacy and security

- **Local first.** What a tool records stays on your computer unless you turn on
  web sync for that tool and that kind of data, after a prompt saying what would
  be sent.
- **No secrets in the interface.** Sign-in tokens and file access live in Rust;
  the web view never receives a token and cannot name a URL or a path.
- **Signed downloads.** Updates, tools and `twc` are checked before they are
  used.
- **Nothing runs unasked.** Background running is opt-in, and local alerts only
  work while the app is running.

## Development

You need Node 20.19 or newer. The desktop build also needs Rust and
[Tauri's system packages](https://tauri.app/start/prerequisites/).

```sh
npm ci
npm run desktop        # the app (tauri dev)
npm run dev            # the interface alone on http://localhost:1420, mock backend
npm run check          # typecheck, lint, tests
npm run build          # typecheck and bundle to dist/
npm run desktop:build  # installers
```

Rust checks run in `src-tauri`:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

In a plain browser the mock in `src/dev/mock.ts` answers every command, and
query parameters choose a scenario, for example
`http://localhost:1420/?signedIn&installed#/account/licenses`. Tool and Console
scenarios are listed in `src/dev/mock-tools.ts` and `src/dev/mock-console.ts`.
The mock is not part of production builds.

### Layout

| Path | What |
| --- | --- |
| `src/components`, `src/routes` | The shell and screens |
| `src/lib/ipc` | The only place that calls Rust; every reply is parsed with zod |
| `src/lib/{auth,settings,update,account,data}` | State and its rules |
| `src/lib/tools` | Discover and installed tools, and the tool frame's message bridge |
| `src-tauri/src` | The Rust shell: windows, tray, commands |
| `src-tauri/core` | The logic that is not windowing, partly shared with `twc` |
| `sdk`, `examples` | For tool authors |

The contracts come first: change the document, then the code.

## Documentation

| Document | Covers |
| --- | --- |
| [contract.md](docs/contract.md) | Server API, the calls between interface and Rust, settings, layout |
| [tools-contract.md](docs/tools-contract.md) | Packages, permissions, the sandbox, the catalogue |
| [tools.md](docs/tools.md) | Writing, trying and packing a tool |
| [sync-contract.md](docs/sync-contract.md) | Web sync and notifications |
| [rust.md](docs/rust.md) | The Rust side and building it |
| [releasing.md](docs/releasing.md) | Cutting a signed release |

## Licence

Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE). The TekWorks name and
logos are not covered by that licence.
