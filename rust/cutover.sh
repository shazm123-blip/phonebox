#!/usr/bin/env bash
# PhoneBox macOS Cutover & Rollback Helper (Pure Rust arm64 <-> .NET 10)
#
# By default, this script prints the recommended cutover / rollback steps without modifying
# /Applications or ~/Library/LaunchAgents. Pass an explicit subcommand to apply:
#
#   ./rust/cutover.sh plan          # show current install state & recommended steps (default, read-only)
#   ./rust/cutover.sh install-app   # copy rust/dist/PhoneBox.app -> /Applications/PhoneBox.app (backs up old .app)
#   ./rust/cutover.sh rollback-app  # restore /Applications/PhoneBox.app.dotnet-backup -> /Applications/PhoneBox.app
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
rust_app="$root/rust/dist/PhoneBox.app"
version="$("$root/rust/release-version.sh")"
rust_dmg="$root/rust/dist/PhoneBoxRust-$version-osx-arm64.dmg"
rust_bin="$root/rust/dist/publish/PhoneBoxAgent"
target_app="/Applications/PhoneBox.app"
backup_app="/Applications/PhoneBox.app.dotnet-backup"
cmd="${1:-plan}"

case "$cmd" in
  plan)
    echo "=== PhoneBox Rust macOS Cutover Plan (Read-Only) ==="
    echo "Packaged Rust artifacts:"
    echo "  App bundle : $rust_app ($( [ -d "$rust_app" ] && du -sh "$rust_app" | cut -f1 || echo "missing — run rust/package-macos.sh" ))"
    echo "  Disk image : $rust_dmg ($( [ -f "$rust_dmg" ] && ls -lh "$rust_dmg" | awk '{print $5}' || echo "missing" ))"
    echo "  CLI binary : $rust_bin ($( [ -x "$rust_bin" ] && ls -lh "$rust_bin" | awk '{print $5}' || echo "missing" ))"
    echo ""
    echo "Current host state:"
    echo "  /Applications/PhoneBox.app : $( [ -d "$target_app" ] && echo "present" || echo "not installed" )"
    echo "  Backup (.dotnet-backup)    : $( [ -d "$backup_app" ] && echo "present" || echo "none" )"
    echo "  LaunchAgent (app)          : $( [ -f "$HOME/Library/LaunchAgents/net.oxog.phonebox.app.plist" ] && echo "enabled" || echo "not enabled" )"
    echo "  LaunchAgent (setup.sh)     : $( [ -f "$HOME/Library/LaunchAgents/net.oxog.phonebox.agent.plist" ] && echo "enabled" || echo "not enabled" )"
    echo ""
    echo "Recommended cutover steps (no user data is touched; config remains at ~/Library/Application Support/PhoneBox/):"
    echo "  1. Stop any running PhoneBox instance (Menu Bar -> Quit PhoneBox, or: pkill -TERM PhoneBoxAgent)"
    echo "  2. Install the verified Rust PhoneBox.app:"
    echo "       ./rust/cutover.sh install-app"
    echo "     (or open $rust_dmg and drag PhoneBox.app into Applications)"
    echo "  3. Launch /Applications/PhoneBox.app and grant Accessibility permission if prompted (for shortcuts/trackpad)."
    echo "  4. Rollback anytime:"
    echo "       ./rust/cutover.sh rollback-app"
    ;;
  install-app)
    [ -d "$rust_app" ] || { echo "Missing $rust_app; run ./rust/package-macos.sh first." >&2; exit 1; }
    if pgrep -x PhoneBoxAgent >/dev/null 2>&1; then
      echo "Stopping running PhoneBoxAgent..."
      pkill -TERM -x PhoneBoxAgent || true
      sleep 1
    fi
    if [ -d "$target_app" ] && [ ! -d "$backup_app" ]; then
      echo "Backing up existing $target_app -> $backup_app"
      mv "$target_app" "$backup_app"
    elif [ -d "$target_app" ]; then
      rm -rf "$target_app"
    fi
    cp -R "$rust_app" "$target_app"
    echo "Installed Rust PhoneBox.app to $target_app."
    echo "Run: open -a PhoneBox"
    ;;
  rollback-app)
    [ -d "$backup_app" ] || { echo "No backup found at $backup_app." >&2; exit 1; }
    if pgrep -x PhoneBoxAgent >/dev/null 2>&1; then
      pkill -TERM -x PhoneBoxAgent || true
      sleep 1
    fi
    rm -rf "$target_app"
    mv "$backup_app" "$target_app"
    echo "Restored $backup_app -> $target_app."
    ;;
  *)
    echo "Usage: $0 [plan|install-app|rollback-app]" >&2
    exit 2
    ;;
esac
