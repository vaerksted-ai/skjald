#!/bin/bash
# Builds the `llama-helper` sidecar and installs it where Tauri expects it:
# `frontend/src-tauri/binaries/llama-helper-<target-triple>`.
#
# `tauri.conf.json` declares `binaries/llama-helper` under `externalBin`, so a build
# that skips this step fails with
#     resource path `binaries/llama-helper-<triple>` doesn't exist
# *after* compiling the entire Rust tree. Every script that runs `tauri build` or
# `tauri dev` must call this first.
#
# Usage: build-llama-helper.sh [debug|release]      (default: release)
#
# Honours TAURI_GPU_FEATURE when set, mapping `coreml` to `metal`: whisper.cpp has a
# CoreML backend but llama-cpp-2 does not, so the feature name that's correct for the
# main app is not always correct here.

set -e

PROFILE="${1:-release}"
if [ "$PROFILE" != "debug" ] && [ "$PROFILE" != "release" ]; then
    echo "❌ Invalid profile: $PROFILE (expected 'debug' or 'release')" >&2
    exit 1
fi

# Resolve every path from this script's own location rather than the caller's working
# directory, so it behaves the same whether invoked from the repo root or frontend/.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRONTEND_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
WORKSPACE_ROOT="$(cd "$FRONTEND_DIR/.." && pwd)"
HELPER_DIR="$WORKSPACE_ROOT/llama-helper"
BINARIES_DIR="$FRONTEND_DIR/src-tauri/binaries"

if [ ! -d "$HELPER_DIR" ]; then
    echo "❌ Could not find llama-helper directory at $HELPER_DIR" >&2
    exit 1
fi

HELPER_FEATURES=""
if [ -n "$TAURI_GPU_FEATURE" ] && [ "$TAURI_GPU_FEATURE" != "none" ]; then
    LLAMA_FEATURE="$TAURI_GPU_FEATURE"
    if [ "$LLAMA_FEATURE" = "coreml" ]; then
        LLAMA_FEATURE="metal"
        echo "   Note: llama-cpp-2 doesn't support CoreML, using Metal instead"
    fi
    HELPER_FEATURES="--features $LLAMA_FEATURE"
fi

CARGO_PROFILE_FLAG=""
if [ "$PROFILE" = "release" ]; then
    CARGO_PROFILE_FLAG="--release"
fi

echo "🦙 Building llama-helper sidecar ($PROFILE) with features: ${HELPER_FEATURES:-none}"
(cd "$HELPER_DIR" && cargo build $CARGO_PROFILE_FLAG $HELPER_FEATURES)

TARGET_TRIPLE=$(rustc -vV | grep "host:" | awk '{print $2}')
if [ -z "$TARGET_TRIPLE" ]; then
    echo "❌ Could not determine target triple from 'rustc -vV'" >&2
    exit 1
fi

BASE_BINARY="llama-helper"
SIDECAR_BINARY="llama-helper-$TARGET_TRIPLE"
if [[ "$OSTYPE" == "msys" || "$OSTYPE" == "win32" ]]; then
    BASE_BINARY="llama-helper.exe"
    SIDECAR_BINARY="llama-helper-$TARGET_TRIPLE.exe"
fi

SRC_PATH="$WORKSPACE_ROOT/target/$PROFILE/$BASE_BINARY"
DEST_PATH="$BINARIES_DIR/$SIDECAR_BINARY"

if [ ! -f "$SRC_PATH" ]; then
    echo "❌ Built binary not found at $SRC_PATH" >&2
    echo "Contents of $WORKSPACE_ROOT/target/$PROFILE:" >&2
    ls -la "$WORKSPACE_ROOT/target/$PROFILE" >&2 || true
    exit 1
fi

mkdir -p "$BINARIES_DIR"
# Drop sidecars from previous builds so a stale triple (or a stale profile's binary)
# can't be picked up instead of what was just built.
find "$BINARIES_DIR" -name "llama-helper*" -delete

cp "$SRC_PATH" "$DEST_PATH"
chmod +x "$DEST_PATH"
echo "✅ Installed sidecar: $DEST_PATH"
