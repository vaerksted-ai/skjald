#!/usr/bin/env bash
# Signs a Skjald.app built by build-mas.sh for the sandbox.
#   scripts/sign-mas.sh <path/to/skjald.app> <signing identity> <provisioning profile> [app entitlements]
# Helper programs (ffmpeg, llama-helper, skjald-mcp) get the "inherit" entitlements, so they run inside the
# app's sandbox; the app gets the full entitlements. Helpers are signed first, the app last.
set -euo pipefail
APP="$1"; IDENTITY="$2"; PROFILE="$3"
DIR="$(cd "$(dirname "$0")/../src-tauri" && pwd)"
ENT="${4:-$DIR/entitlements.mas.plist}"
INHERIT="$DIR/entitlements.mas.inherit.plist"

cp "$PROFILE" "$APP/Contents/embedded.provisionprofile"
for helper in "$APP"/Contents/MacOS/*; do
  [ "$(basename "$helper")" = "skjald" ] && continue
  codesign --force --options runtime --timestamp=none --entitlements "$INHERIT" -s "$IDENTITY" "$helper"
done
codesign --force --timestamp=none --entitlements "$ENT" -s "$IDENTITY" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
