#!/usr/bin/env bash
# Check the tool sandbox on the real Linux webview (docs/tools.md, "The sandbox").
#
# Runs a debug build under xvfb with a hostile tool that is told Tauri's invoke
# key. First a control run with the protections this process adds switched off,
# which must show leaks (otherwise the probe proves nothing), then the real run,
# which must show none. Needs xvfb-run and dbus-run-session.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

export TAURI_CONFIG="{\"build\":{\"frontendDist\":\"$root/scripts/frame-probe/app\"}}"
cargo build --manifest-path "$root/src-tauri/Cargo.toml" --features frame-probe,tauri/custom-protocol
binary="$(cargo metadata --manifest-path "$root/src-tauri/Cargo.toml" --format-version 1 --no-deps |
    node -pe 'JSON.parse(require("fs").readFileSync(0)).target_directory')/debug/tekworks"

cc -shared -fPIC -O2 -o "$work/dnslog.so" "$root/scripts/frame-probe/dnslog.c" -ldl

run() { # name, control
    mkdir -p "$work/$1"/{data,config,cache}
    # Its own home, bus and server address: nothing of the developer's is touched.
    HOME="$work/$1" XDG_DATA_HOME="$work/$1/data" XDG_CONFIG_HOME="$work/$1/config" \
        XDG_CACHE_HOME="$work/$1/cache" TEKWORKS_API_BASE="http://127.0.0.1:9" \
        TEKWORKS_PROBE_DIR="$root/scripts/frame-probe" TEKWORKS_PROBE_OUT="$work/$1.json" \
        TEKWORKS_PROBE_CONTROL="$2" LIBGL_ALWAYS_SOFTWARE=1 TEKWORKS_PROBE_DNS="$work/$1.dns" \
        timeout 120 dbus-run-session -- xvfb-run -a env LD_PRELOAD="$work/dnslog.so" "$binary" \
        >"$work/$1.log" 2>&1 || true
    touch "$work/$1.dns"
    if [ ! -s "$work/$1.json" ]; then
        echo "no report from the $1 run:" >&2
        tail -40 "$work/$1.log" >&2
        exit 1
    fi
    if [ -n "${PROBE_KEEP:-}" ]; then
        cp "$work/$1.json" "$work/$1.log" "$work/$1.dns" "$PROBE_KEEP"/
    fi
}

run control 1
run real 0
node "$root/scripts/frame-probe/judge.mjs" "$work/control.json" "$work/real.json" \
    "$work/control.dns" "$work/real.dns"
