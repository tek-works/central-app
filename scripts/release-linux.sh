#!/usr/bin/env bash
#
# Build a signed Linux release (AppImage and .deb) and collect it, with its
# manifests, into one directory to publish on the server.
#
#   scripts/release-linux.sh [--out DIR] [--notes TEXT]
#
# Environment:
#   TEKWORKS_API_BASE               Central to build for (default https://central.tekworks.net)
#   TAURI_SIGNING_PRIVATE_KEY_PATH  default ~/.tauri/tekworks-release.key
#   TAURI_SIGNING_PRIVATE_KEY_PASSWORD  the key's password, if it has one
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

out=""
notes=""
while [ $# -gt 0 ]; do
    case "$1" in
        --out) out="${2:?--out needs a directory}"; shift ;;
        --notes) notes="${2:?--notes needs text}"; shift ;;
        -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done

version="$(node scripts/check-version.mjs)"
out="${out:-$root/src-tauri/target/app-releases/$version}"

key="${TAURI_SIGNING_PRIVATE_KEY_PATH:-$HOME/.tauri/tekworks-release.key}"
[ -f "$key" ] || { echo "No signing key at $key (see docs/releasing.md)." >&2; exit 1; }
TAURI_SIGNING_PRIVATE_KEY="$(cat "$key")"
export TAURI_SIGNING_PRIVATE_KEY
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}"
unset TAURI_SIGNING_PRIVATE_KEY_PATH

command -v patchelf >/dev/null || { echo "patchelf is missing (apt install patchelf)." >&2; exit 1; }
# linuxdeploy is itself an AppImage and needs libfuse2 to mount; without it,
# have it unpack instead.
if ! /sbin/ldconfig -p 2>/dev/null | grep -q 'libfuse\.so\.2'; then
    export APPIMAGE_EXTRACT_AND_RUN=1
fi

rm -rf src-tauri/target/release/bundle
npx --no-install tauri build --bundles appimage,deb \
    --config "$(node scripts/tauri-release-config.mjs)"

node scripts/collect-bundles.mjs --target src-tauri/target/release --out "$out"
node scripts/updater-manifest.mjs --dir "$out" --notes "$notes"

echo
echo "Release $version is in $out"
echo "Publish its contents, bundles first, manifests last."
