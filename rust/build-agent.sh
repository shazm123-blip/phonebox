#!/usr/bin/env bash
# Build the macOS arm64 release binary. The caller signs it before distribution.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="${1:?expected a staging directory}"
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "Requires native macOS arm64" >&2; exit 1; }
manifest="$root/rust/app/Cargo.toml"
cargo build --locked --release --manifest-path "$manifest"
target="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "$manifest" |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
mkdir -p "$out"
cp "$target/release/phoneboxagent" "$out/PhoneBoxAgent"
chmod +x "$out/PhoneBoxAgent"
/usr/bin/strip "$out/PhoneBoxAgent"
/usr/bin/lipo -verify_arch arm64 "$out/PhoneBoxAgent"
