#!/usr/bin/env bash
# Compile crate/ to ui/checksum.wasm. Needs, once:
#   rustup target add wasm32-unknown-unknown
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
cargo build --release --locked --target wasm32-unknown-unknown \
    --manifest-path "$here/crate/Cargo.toml" --target-dir "$here/crate/target"
cp "$here/crate/target/wasm32-unknown-unknown/release/sample_wasm.wasm" "$here/ui/checksum.wasm"
