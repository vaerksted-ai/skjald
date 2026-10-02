#!/usr/bin/env bash
# Builds the app for the iOS Simulator, installs it on a dedicated simulator and saves a screenshot.
# Lets you SEE a screen (open the PNG with the Read tool) instead of reading its code.
#
#   screenshot.sh <out.png> [launch args...]
#   screenshot.sh /tmp/home.png -skjaldSeed
#   screenshot.sh /tmp/session.png -skjaldSeed -skjaldRoute session:demo-1
#   SIM_NAME=my-sim APPEARANCE=light screenshot.sh /tmp/home-light.png -skjaldSeed
#
# Launch options are in Sources/App/DebugLaunch.swift. Env: SIM_NAME (default skjald-native-sim; use
# your own name when several agents work at once, the simulator is created on first use), APPEARANCE
# (dark|light, default dark), DEVICE_TYPE (default "iPhone 17 Pro"), SETTLE (seconds, default 8),
# SKIP_BUILD=1 to reuse the last build, FRESH=1 to erase the simulator's data first.
set -euo pipefail

OUT="${1:?usage: screenshot.sh <out.png> [launch args...]}"
shift || true
HERE="$(cd "$(dirname "$0")/.." && pwd)"
SIM_NAME="${SIM_NAME:-skjald-native-sim}"
DEVICE_TYPE="${DEVICE_TYPE:-iPhone 17 Pro}"
APPEARANCE="${APPEARANCE:-dark}"
SETTLE="${SETTLE:-8}"
DD="${DERIVED_DATA:-/tmp/skjald-native-dd-sim-$SIM_NAME}"
BUNDLE=skjald.vaerksted.ai.native

UDID="$(xcrun simctl list devices | grep -F "$SIM_NAME (" | head -1 | sed -E 's/.*\(([0-9A-F-]{36})\).*/\1/' || true)"
if [ -z "$UDID" ]; then
  UDID="$(xcrun simctl create "$SIM_NAME" "$DEVICE_TYPE")"
fi
[ "${FRESH:-0}" = 1 ] && { xcrun simctl shutdown "$UDID" 2>/dev/null || true; xcrun simctl erase "$UDID"; }

if [ "${SKIP_BUILD:-0}" != 1 ]; then
  cd "$HERE"
  xcodegen generate > /dev/null
  # The "Build Rust core" phase builds the simulator slice (x86_64-apple-ios on Intel, aarch64-apple-ios-sim on Apple silicon).
  xcodebuild -project SkjaldNative.xcodeproj -scheme SkjaldNative -configuration Debug -sdk iphonesimulator \
    -destination "id=$UDID" -derivedDataPath "$DD" CODE_SIGNING_ALLOWED=NO build > "$DD.log" 2>&1 \
    || { echo "build failed, see $DD.log"; grep -E "error:" "$DD.log" | sort -u | head -20; exit 1; }
fi

xcrun simctl bootstatus "$UDID" -b > /dev/null 2>&1 || xcrun simctl boot "$UDID"
xcrun simctl ui "$UDID" appearance "$APPEARANCE"
APP="$(find "$DD/Build/Products" -maxdepth 2 -name '*.app' | head -1)"
xcrun simctl terminate "$UDID" "$BUNDLE" > /dev/null 2>&1 || true
xcrun simctl install "$UDID" "$APP"
xcrun simctl launch "$UDID" "$BUNDLE" "$@" > /dev/null
sleep "$SETTLE"
xcrun simctl io "$UDID" screenshot "$OUT" > /dev/null 2>&1
echo "saved $OUT ($SIM_NAME $APPEARANCE)"
