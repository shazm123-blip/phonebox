#!/usr/bin/env bash
# Builds the standalone pure-Rust PhoneBox agent for macOS (arm64), wraps it into
# PhoneBox.app and PhoneBox-<version>-arm64.dmg using the upstream tools/make-macos-dmg.sh,
# signs both artifacts, and verifies the disk image with tools/check-macos-dmg.sh.
#
# Output lands in rust/dist/ (does not modify /Applications or ~/Library/LaunchAgents):
#   rust/dist/publish/PhoneBoxAgent          — stripped standalone CLI/LaunchAgent binary
#   rust/dist/PhoneBox.app                   — macOS menu bar app bundle (LSUIElement)
#   rust/dist/PhoneBox-<version>-arm64.dmg   — verified HFS+/UDZO disk image
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dist="$root/rust/dist"
pub="$dist/publish"
version="0.11.0"
ident="net.oxog.phonebox.agent"
sign_id="${PHONEBOX_SIGN_IDENTITY:--}"

echo "==> [1/5] Building Rust Release binary (aarch64-apple-darwin)..."
cargo build --release --manifest-path "$root/rust/app/Cargo.toml"

src_bin="$root/rust/app/target/release/phoneboxagent"
[ -x "$src_bin" ] || { echo "Missing built binary: $src_bin" >&2; exit 1; }

echo "==> [2/5] Staging and stripping standalone PhoneBoxAgent..."
rm -rf "$pub" "$dist/PhoneBox.app"
mkdir -p "$pub"
cp "$src_bin" "$pub/PhoneBoxAgent"
chmod +x "$pub/PhoneBoxAgent"
/usr/bin/strip "$pub/PhoneBoxAgent"

echo "==> [3/5] Wrapping PhoneBox.app via tools/make-macos-dmg.sh..."
"$root/tools/make-macos-dmg.sh" app "$pub" "$version" "$dist/PhoneBox.app"

echo "==> [4/5] Signing standalone binary and PhoneBox.app (identity: $sign_id)..."
sign_artifact() {
  local target="$1"
  if [ "$sign_id" = "-" ]; then
    codesign --force --deep --sign - \
      --identifier "$ident" \
      -r="designated => identifier \"$ident\"" \
      "$target"
  else
    codesign --force --deep --sign "$sign_id" \
      --identifier "$ident" \
      --timestamp=none \
      "$target"
  fi
}

sign_artifact "$pub/PhoneBoxAgent"
sign_artifact "$dist/PhoneBox.app"

dmg="$dist/PhoneBox-$version-arm64.dmg"
echo "==> [5/5] Creating and verifying $dmg..."
"$root/tools/make-macos-dmg.sh" dmg "$dist/PhoneBox.app" "$version" "$dmg"
"$root/tools/check-macos-dmg.sh" "$dmg" "$pub/PhoneBoxAgent" "$version"

echo ""
echo "Packaged artifacts:"
ls -lh "$pub/PhoneBoxAgent" "$dmg"
du -sh "$dist/PhoneBox.app"
