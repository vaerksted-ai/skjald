#!/usr/bin/env bash
# Integration check for the native app: the core compiles (tests included), the FFI
# crate builds, and the SwiftUI app builds for an iPhone (unsigned).
#
#   scripts/verify-native.sh [tag]        logs go to /tmp/skjald-verify-<tag>-*.log
#
# Honours CARGO_TARGET_DIR (parallel worktrees share one build folder).
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TAG="${1:-run}"
LOG="/tmp/skjald-verify-$TAG"
cd "$ROOT"

cargo check -p skjald-core --tests > "$LOG-core.log" 2>&1
echo "core check exit: $?"
cargo build -p skjald-ffi > "$LOG-ffi.log" 2>&1
echo "ffi build exit: $?"
cd skjald-ios
xcodegen generate > /dev/null 2>&1
xcodebuild -project SkjaldNative.xcodeproj -scheme SkjaldNative -configuration Debug -sdk iphoneos \
  -destination 'generic/platform=iOS' -derivedDataPath "/tmp/skjald-native-dd-verify-$TAG" CODE_SIGNING_ALLOWED=NO build \
  > "$LOG-xcb.log" 2>&1
echo "xcodebuild exit: $?"

echo "--- rust errors"
grep -hE "^error" -A7 "$LOG-tauri.log" "$LOG-ffi.log" | head -60
echo "--- swift errors"
grep -E "error:|BUILD (SUCCEEDED|FAILED)" "$LOG-xcb.log" | sort | uniq | head -40
