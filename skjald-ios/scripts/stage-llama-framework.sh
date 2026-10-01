#!/usr/bin/env bash
# Stages llama.cpp's prebuilt iOS framework (device slice) at skjald-ios/Frameworks/llama.framework,
# for the built-in on-device model (Sources/Features/Ask/SkjaldLlmGenerator.swift).
#
# NOT run by the build. The framework is a ~100 MB download, and linking it changes how the app
# resolves ggml (see below), so it is an explicit step until the recording workstream's engines are
# merged and the combination has been tried on a device.
#
# To turn the on-device model on, after running this script add to project.yml (target settings):
#   FRAMEWORK_SEARCH_PATHS[sdk=iphoneos*]: $(inherited) $(SRCROOT)/Frameworks
#   OTHER_LDFLAGS[sdk=iphoneos*]: $(inherited) -lskjald_ffi -lc++ -framework llama
# and an "Embed llama.framework" post-build phase copying + codesigning it into the app, exactly as
# frontend/src-tauri/gen/apple/project.yml does (LOCAL MODIFICATION 8). There is no Simulator slice
# upstream, so Simulator builds have no on-device model (`canImport(llama)` is false there).
#
# ggml: whisper-rs statically links its own ggml; llama.framework carries a different one. The Tauri
# project orders libapp.a BEFORE -framework llama so ld64 binds whisper's ggml symbols to its own copy
# (see its OTHER_LDFLAGS comment). Keep that ordering if both are linked here.
#
# Build number and sha256 are the same pins as frontend/scripts/fetch-ios-llama-framework.sh.
set -euo pipefail

LLAMA_BUILD="b11242"
LLAMA_SHA256="dc9fdfb9e864a43f5abf429c8415e3736fc771b562a50ac204c6d3f02feabce1"

HERE="$(cd "$(dirname "$0")/.." && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
CACHE_DIR="${CARGO_TARGET_DIR:-$ROOT/target}/ios-llama-cache"
DEST_PARENT="$HERE/Frameworks"
DEST="$DEST_PARENT/llama.framework"
STAMP="$DEST_PARENT/.llama-build"

if [ -d "$DEST" ] && [ "$(cat "$STAMP" 2>/dev/null)" = "$LLAMA_BUILD" ]; then
  echo "llama.framework $LLAMA_BUILD already staged"
  exit 0
fi

ARCHIVE_NAME="llama-${LLAMA_BUILD}-xcframework.zip"
ARCHIVE_URL="https://github.com/ggml-org/llama.cpp/releases/download/${LLAMA_BUILD}/${ARCHIVE_NAME}"
ARCHIVE_PATH="$CACHE_DIR/$ARCHIVE_NAME"

mkdir -p "$CACHE_DIR"
if [ ! -f "$ARCHIVE_PATH" ]; then
  echo "Downloading $ARCHIVE_URL"
  curl -fSL --progress-bar -o "$ARCHIVE_PATH.partial" "$ARCHIVE_URL" || { rm -f "$ARCHIVE_PATH.partial"; exit 1; }
  mv "$ARCHIVE_PATH.partial" "$ARCHIVE_PATH"
fi

ACTUAL="$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')"
if [ "$ACTUAL" != "$LLAMA_SHA256" ]; then
  rm -f "$ARCHIVE_PATH"
  echo "Checksum mismatch for $ARCHIVE_NAME (expected $LLAMA_SHA256, got $ACTUAL)" >&2
  exit 1
fi

EXTRACT_DIR="$CACHE_DIR/$LLAMA_BUILD"
rm -rf "$EXTRACT_DIR" && mkdir -p "$EXTRACT_DIR"
unzip -q "$ARCHIVE_PATH" -d "$EXTRACT_DIR"
SOURCE="$(find "$EXTRACT_DIR" -path '*llama.xcframework/ios-arm64/llama.framework' -type d | head -1)"
[ -n "$SOURCE" ] || { echo "No ios-arm64/llama.framework in $ARCHIVE_NAME" >&2; exit 1; }

mkdir -p "$DEST_PARENT"
rm -rf "$DEST"
cp -R "$SOURCE" "$DEST"
echo "$LLAMA_BUILD" > "$STAMP"
echo "Staged $DEST"
