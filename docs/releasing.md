# Releasing

A release is a set of signed bundles plus one or two manifests, published to the
server, which serves them at `/api/app/v1/updates/<file>`. Installed apps look
there.

| File | What |
| --- | --- |
| `TekWorks-Central_<v>_amd64.AppImage` + `.sig` | Linux, any distribution |
| `TekWorks-Central_<v>_amd64.deb` + `.sig` | Debian and Ubuntu |
| `TekWorks-Central_<v>_x64-setup.exe` + `.sig` | Windows (NSIS) |
| `TekWorks-Central_<v>_universal.app.tar.gz` + `.sig` | macOS updates |
| `TekWorks-Central_<v>_universal.dmg` | macOS first install |
| `latest.json` | stable channel (not written for pre-releases) |
| `latest-beta.json` | beta channel (written for every release) |

## The Linux installer

`scripts/install.sh` installs, updates and uninstalls from this repository's
GitHub releases:

```sh
curl -fsSL https://raw.githubusercontent.com/tek-works/central-app/main/scripts/install.sh | sh
```

It takes the `.deb` on Debian and its relatives and the AppImage (under
`~/.local`) elsewhere, checks `SHA256SUMS` and, with `minisign` installed, the
signature and its signed file name and version. It sets up a daily systemd timer
(the user's own for the AppImage, a root one for the `.deb`) that updates to the
latest release, never downgrading, and only with a good signature; without
`minisign` there is no timer.

So a published GitHub release (not a draft or pre-release) reaches these
installs within a day, whether or not it has been deployed to the server. The
app's own updater still asks the server (below), which is separate. The
installer needs release 0.2.0 or newer, whose files have the names below; only
`x86_64` is built.

`scripts/test-install.sh` tests it in a temporary `HOME` against a local release
server (needs `minisign`, `python3` and `npm ci`). Changing the release key means
changing it in the script too.

## The signing key

The app installs an update only if it is signed by the private half of
`src-tauri/updater.pub`, and only if the signature names the same version as the
manifest (`requireSignedVersion`).

- The private key is kept outside the repository by whoever releases. Protect it
  as a secret that can run code on every installed copy.
- Public key: `src-tauri/updater.pub`, committed and compiled into every build.

The same key signs the releases of `twc`, the command line client
(`tek-works/central-cli`), which the app's Console installs. The app tells the
two apart by the file name in the signature's signed comment. Whoever holds the
key can run code on every copy of both.

So the names matter. The app accepts an update only if the signed comment names
an app bundle: `TekWorks Central.app.tar.gz`, or `TekWorks Central_<v>_…` with
the ending of the platform's bundle and the manifest's version (spaces and
hyphens count as the same). `tauri build` and `scripts/sign-bundles.mjs` write
these names; signing a bundle by hand under another name makes it refused, and
renaming `productName` means changing the rule first
(`src-tauri/core/src/updater.rs`).

**Back the private key up.** If it is lost, installed apps can never be updated
again; they have to be reinstalled by hand.

To use a password instead, generate a new pair *before the first release*
(`npx tauri signer generate -w <key file>`), copy the `.pub`
over `src-tauri/updater.pub`, and set `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
After a release has shipped, changing the key strands every installed copy
unless an update signed with the old key carries the new public key first.

## What installed apps do with a release

With automatic installs off (the default) they show a notice and wait. With it
on, they install and **restart by themselves** within about 6 hours of the
manifest being published, so publish only what is ready to run unattended.

- Each app tries a version automatically once. If a release is broken in a way
  that stops it installing, publish a higher version; the same one is not
  retried.
- Linux AppImage and macOS: replaced in place, then restarted.
- `.deb`/`.rpm`: the system asks for the administrator password. Nobody there to
  answer, or a cancel, means that version waits for a manual install.
- Windows: the NSIS installer runs at the restart (per-user, no prompt) and
  starts the app again. An MSI would prompt; only NSIS is released.

## Version

Set the same version in `package.json`, `src-tauri/tauri.conf.json` and
`src-tauri/Cargo.toml` (`[workspace.package]`), then run `cargo check` so
`Cargo.lock` follows. `node scripts/check-version.mjs` verifies they agree.

## From CI

Once, in the GitHub repository settings: add the secret
`TAURI_SIGNING_PRIVATE_KEY` (the contents of the key file) and, only for a key
with a password, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Set the variable
`TEKWORKS_API_BASE` only for a Central other than `https://central.tekworks.net`.

Then push a tag matching the version:

```sh
git tag v0.1.0 && git push origin v0.1.0
```

`.github/workflows/release.yml` builds Linux, Windows and macOS and creates a
GitHub release with every file above. A tag with a hyphen (`v0.2.0-beta.1`) is
a pre-release and writes only `latest-beta.json`.

It runs in three steps, so that the key is out of reach of the build:

1. `build` (one per platform, no secrets) makes the bundles with `--no-sign`.
2. `sign` signs them with `scripts/sign-bundles.mjs`. It compiles nothing,
   installs the locked npm packages without their install scripts, and gives the
   key to the signing step alone. It signs only names of this app's bundles at
   the tagged version.
3. `publish` writes the manifests and creates the release.

The sign job still trusts the bundles themselves: a compromised build can put
anything inside one. What it cannot do is take the key.

Third-party actions are pinned to commit SHAs, with the tag in a comment. To
update one, take the SHA from the action's own repository
(`git ls-remote https://github.com/<owner>/<repo> 'refs/tags/<tag>*'`; for an
annotated tag, the line ending `^{}`).

The workflow then offers the release on the **beta** channel (below).

## Publishing to Central

`.github/workflows/publish.yml` uploads a GitHub release's bundles to Central
and writes the channel's manifest.

1. Pushing a tag publishes to **beta** by itself. Set Settings → Updates →
   Channel to Beta on a test machine, update, and check it.
2. To offer it to everyone: GitHub → Actions → **publish** → Run workflow, with
   the tag (`v0.2.0`) and channel **stable**. Running it with **beta** publishes
   an existing release again.

Once, in the repository settings: add the secret `CENTRAL_PUBLISH_TOKEN`, the
same value as the server's `APP_PUBLISH_TOKEN`. The server also needs
`APP_UPDATE_PUBLIC_KEY`, the contents of `src-tauri/updater.pub`.

The token cannot make members install anything the update key did not sign. A
published bundle is never replaced and a channel never goes back a version.

## Windows: the former name

Version 0.1.0 installed on Windows as `TekWorks`. The installer's hook
(`src-tauri/windows/hooks.nsh`) removes that install after installing
`TekWorks Central`; user data is kept. Check it once on a Windows machine before
publishing a release that changes the hook or `productName`: install 0.1.0, turn
on start at login, update, and see one entry under installed apps, working
shortcuts, and the app starting at login.

## Locally (Linux only)

Needs the Tauri Linux packages, `patchelf`, `npm ci` and the key.

```sh
scripts/release-linux.sh --notes "What changed"
```

The result is in `src-tauri/target/app-releases/<version>/`. Its manifests list
Linux only: copying them over a CI release of the same version removes Windows
and macOS from the update channel.

## Deploying by hand

For a server without publishing set up, or a local build. Copy the bundles and
`.sig` files first and the manifests **last**, so no app is ever pointed at a
file that is not there yet. Keep older bundles until nothing
could still be downloading them.

A channel with no manifest answers 404, which the app reports as "no release
published".

## Build-time settings

| Variable | Default |
| --- | --- |
| `TEKWORKS_API_BASE` | `https://central.tekworks.net` |
| `TEKWORKS_UPDATER_ENDPOINT` | `<base>/api/app/v1/updates/<channel file>`; a trailing `latest.json` or `{{channel}}` follows the channel |
| `TEKWORKS_UPDATER_PUBKEY` | `src-tauri/updater.pub` |

An endpoint override changes where the app looks, not where the manifest's
bundle URLs point; those come from `TEKWORKS_API_BASE` (or `--base` of
`scripts/updater-manifest.mjs`).

## Not set up

- **Windows code signing**: SmartScreen shows "Unknown publisher".
- **macOS signing and notarisation**: Gatekeeper blocks the downloaded app until
  the user allows it in System Settings.

Both are separate from the updater signature, which is always checked.
