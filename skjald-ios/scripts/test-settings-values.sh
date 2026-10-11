#!/usr/bin/env bash
# The Settings list's values (SettingsValues, Foundation only) on the host. No Xcode project or device needed.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -swift-version 5 -o "$OUT/settings-values" \
  "$HERE/Sources/Features/ModelDownload/ModelDownloadRules.swift" \
  "$HERE/Sources/Features/Settings/SettingsValues.swift" \
  "$HERE/Tests/SettingsValues/main.swift"
"$OUT/settings-values"
