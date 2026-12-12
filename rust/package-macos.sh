#!/usr/bin/env bash
# Builds the standalone pure-Rust PhoneBox agent for macOS (arm64), wraps it into
# PhoneBox.app and PhoneBoxRust-<version>-osx-arm64.dmg using the upstream tools/make-macos-dmg.sh,
# signs both artifacts, and verifies the disk image with tools/check-macos-dmg.sh.
#
# Output lands in rust/dist/ (does not modify /Applications or ~/Library/LaunchAgents):
#   rust/dist/publish/PhoneBoxAgent          — stripped standalone CLI/LaunchAgent binary
#   rust/dist/PhoneBox.app                   — macOS menu bar app bundle (LSUIElement)
#   rust/dist/PhoneBoxRust-<version>-osx-arm64.dmg   — verified HFS+/UDZO disk image
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dist="$root/rust/dist"
pub="$dist/publish"
version="$("$root/rust/release-version.sh")"
ident="net.oxog.phonebox.agent"
sign_id="${PHONEBOX_SIGN_IDENTITY:--}"

echo "==> [1/5] Building Rust Release binary (aarch64-apple-darwin)..."
stage="$(mktemp -d "${TMPDIR:-/tmp}/phonebox-release.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
"$root/rust/build-agent.sh" "$stage/publish"

echo "==> [2/5] Staging standalone PhoneBoxAgent..."
mkdir -p "$dist"
rm -rf "$pub"
mv "$stage/publish" "$pub"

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

dmg="$dist/PhoneBoxRust-$version-osx-arm64.dmg"
zip="$dist/PhoneBoxAgentRust-$version-osx-arm64.zip"
echo "==> [5/5] Creating and verifying $dmg..."
"$root/tools/make-macos-dmg.sh" dmg "$dist/PhoneBox.app" "$version" "$dmg"
"$root/tools/check-macos-dmg.sh" "$dmg" "$pub/PhoneBoxAgent" "$version"

(cd "$pub" && /usr/bin/zip -q "$stage/agent.zip" PhoneBoxAgent)
mv "$stage/agent.zip" "$zip"
(cd "$dist" && shasum -a 256 "$(basename "$dmg")" "$(basename "$zip")" > "SHA256SUMS-$version.txt" &&
    shasum -a 256 -c "SHA256SUMS-$version.txt")
echo ""
echo "Packaged artifacts:"
ls -lh "$pub/PhoneBoxAgent" "$dmg" "$zip" "$dist/SHA256SUMS-$version.txt"
du -sh "$dist/PhoneBox.app"
