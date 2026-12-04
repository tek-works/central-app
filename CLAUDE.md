# TekWorks app

- `docs/contract.md` is the source of truth for API, IPC, settings and layout. Change it first.
- Credentials and the filesystem live in Rust. No `fetch` in `src/`, no command returns a token, takes a URL or a path.
- Only `src/lib/ipc` imports from `@tauri-apps/api/core`; every reply is zod-parsed.
- No `any`, no native `<select>`. Sizes in rem (interface scale). Colours by role token (`src/styles/app.css`); amber means status.
- `src/dev/mock.ts` must keep matching the contract and must not reach a production build.
- Before finishing: `npm run check && npm run build`.
