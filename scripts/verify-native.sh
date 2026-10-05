#!/usr/bin/env bash
# Integration check for the native app: the desktop crate still compiles (tests included), the FFI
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

# The Tauri crate declares a sidecar it needs at build time; an empty placeholder is enough to type-check.
mkdir -p frontend/src-tauri/binaries
for t in x86_64-apple-darwin aarch64-apple-darwin; do
  [ -e "frontend/src-tauri/binaries/llama-helper-$t" ] || : > "frontend/src-tauri/binaries/llama-helper-$t"
done

cargo check -p skjald --lib --tests > "$LOG-tauri.log" 2>&1
echo "tauri check exit: $?"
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
