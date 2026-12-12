#!/usr/bin/env bash
# Keep packaging and the runtime on the same version as release.yml.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(sed -n 's:.*<Version>\(.*\)</Version>.*:\1:p' "$root/agent/PhoneBox.Agent/PhoneBox.Agent.csproj")"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid release version" >&2; exit 1; }
printf '%s\n' "$version"
