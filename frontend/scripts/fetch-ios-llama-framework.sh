#!/bin/bash
# Fetches llama.cpp's prebuilt Apple framework for the iOS on-device outcome model and
# stages its device slice at `frontend/src-tauri/gen/apple/Frameworks/llama.framework`.
#
# Why this exists
# ---------------
# iOS cannot spawn the desktop's llama-helper sidecar, so on iOS the app target's
# SkjaldLlamaGenerator (gen/apple/Sources/skjald) runs llama.cpp in-process. It has to be
# llama.cpp's *dynamic* framework rather than a llama-cpp crate: a static llama.cpp brings
# a second copy of ggml into libapp.a next to the one the Whisper engine links statically
# (whisper-rs, or transcribe.cpp after its migration), and the duplicate symbols do not
# link. A dynamic framework keeps its ggml private.
#
# Upstream publishes `llama-<build>-xcframework.zip` with each release. It is pinned here by
# build number and sha256; bump both together.
#
# Only the `ios-arm64` (device) slice is staged. The release has no iOS Simulator slice, so
# Simulator builds do not link llama at all (see project.yml) and have no on-device model.
#
# The framework is built for iOS 16.4 while the app deploys to 15.1, so it is weak-linked
# and SkjaldLlamaGenerator checks `#available(iOS 16.4, *)` before calling it.
#
# Usage: fetch-ios-llama-framework.sh        (idempotent; the Xcode prebuild phase runs it)

set -e

LLAMA_BUILD="b11242"
LLAMA_SHA256="dc9fdfb9e864a43f5abf429c8415e3736fc771b562a50ac204c6d3f02feabce1"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRONTEND_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
WORKSPACE_ROOT="$(cd "$FRONTEND_DIR/.." && pwd)"
CACHE_DIR="$WORKSPACE_ROOT/target/ios-llama-cache"
DEST_PARENT="$FRONTEND_DIR/src-tauri/gen/apple/Frameworks"
DEST="$DEST_PARENT/llama.framework"
STAMP="$DEST_PARENT/.llama-build"

if [ -d "$DEST" ] && [ "$(cat "$STAMP" 2>/dev/null)" = "$LLAMA_BUILD" ]; then
    echo "✓ llama.framework $LLAMA_BUILD already staged"
    exit 0
fi

ARCHIVE_NAME="llama-${LLAMA_BUILD}-xcframework.zip"
ARCHIVE_URL="https://github.com/ggml-org/llama.cpp/releases/download/${LLAMA_BUILD}/${ARCHIVE_NAME}"
ARCHIVE_PATH="$CACHE_DIR/$ARCHIVE_NAME"

mkdir -p "$CACHE_DIR"
if [ ! -f "$ARCHIVE_PATH" ]; then
    echo "📥 Downloading $ARCHIVE_URL"
    if ! curl -fSL --progress-bar -o "$ARCHIVE_PATH.partial" "$ARCHIVE_URL"; then
        rm -f "$ARCHIVE_PATH.partial"
        echo "❌ Download failed: $ARCHIVE_URL" >&2
        exit 1
    fi
    mv "$ARCHIVE_PATH.partial" "$ARCHIVE_PATH"
fi

ACTUAL_SHA256=$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')
if [ "$ACTUAL_SHA256" != "$LLAMA_SHA256" ]; then
    rm -f "$ARCHIVE_PATH"
    echo "❌ Checksum mismatch for $ARCHIVE_NAME" >&2
    echo "   expected $LLAMA_SHA256" >&2
    echo "   got      $ACTUAL_SHA256" >&2
    exit 1
fi

EXTRACT_DIR="$CACHE_DIR/$LLAMA_BUILD"
rm -rf "$EXTRACT_DIR"
mkdir -p "$EXTRACT_DIR"
unzip -q "$ARCHIVE_PATH" -d "$EXTRACT_DIR"

SOURCE=$(find "$EXTRACT_DIR" -path '*llama.xcframework/ios-arm64/llama.framework' -type d | head -1)
if [ -z "$SOURCE" ]; then
    echo "❌ No ios-arm64/llama.framework in $ARCHIVE_NAME" >&2
    exit 1
fi

mkdir -p "$DEST_PARENT"
rm -rf "$DEST"
cp -R "$SOURCE" "$DEST"
echo "$LLAMA_BUILD" > "$STAMP"
rm -rf "$EXTRACT_DIR"
echo "✓ Staged llama.framework $LLAMA_BUILD at $DEST"
