#!/usr/bin/env bash
# Makes the desktop app (macOS and Linux) link ONE ONNX Runtime.
#
# `ort` (Parakeet, Silero VAD) and `sherpa-onnx` (speaker diarization) each ship an ONNX Runtime, and
# a binary can only have one. Left alone, ort's own 1.22 is linked first and sherpa's first call then
# aborts with "The requested API version [27] is not available, only API versions [1, 22]" - the app
# dies when speaker separation starts. Pointing ort at the runtime inside sherpa's prebuilt archive
# gives one, newer runtime that serves both (the ONNX Runtime C API is backward compatible). This is
# the arrangement fetch-ios-onnx-libs.sh makes for iOS.
#
# Windows is not affected: there ort loads onnxruntime.dll at run time (`load-dynamic`), separate
# from the runtime sherpa links statically.
#
#   eval "$(frontend/scripts/stage-desktop-onnx.sh | tail -2)"     # then cargo / pnpm tauri:*
#
# It downloads the archive (once) into the same cache sherpa-onnx-sys uses, so sherpa then finds it and
# downloads nothing, and prints two lines to export:
#
#   export ORT_LIB_LOCATION=<dir>
#   export SHERPA_ONNX_LIB_DIR=<dir>
#
# Honours CARGO_TARGET_DIR. SHERPA_ONNX_ARCHIVE_DIR may name a folder that already holds the archive.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORKSPACE_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
CARGO_TOML="$WORKSPACE_ROOT/frontend/src-tauri/Cargo.toml"
TARGET_DIR="${CARGO_TARGET_DIR:-$WORKSPACE_ROOT/target}"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64)  PLAT=osx-arm64 ;;
  Darwin-x86_64) PLAT=osx-x64 ;;
  Linux-x86_64)  PLAT=linux-x64 ;;
  Linux-aarch64|Linux-arm64) PLAT=linux-aarch64 ;;
  *) echo "not needed or unsupported on $(uname -s)-$(uname -m) (Windows links ort dynamically)" >&2; exit 0 ;;
esac

# The crate version decides which archive sherpa-onnx-sys wants, so read it rather than repeat it.
VERSION="$(grep -E '^sherpa-onnx = ' "$CARGO_TOML" | sed -E 's/.*version = "([^"]+)".*/\1/')"
[ -n "$VERSION" ] || { echo "could not read the sherpa-onnx version from $CARGO_TOML" >&2; exit 1; }

STEM="sherpa-onnx-v$VERSION-$PLAT-static-lib"
CACHE="$TARGET_DIR/sherpa-onnx-prebuilt"
LIB="$CACHE/$STEM/lib"

# A restored CI cache can hold an extracted lib folder that is missing libonnxruntime.a (seen on
# 27 Dec 2026). Trust the folder only when the file is in it; otherwise unpack the archive again,
# and fetch a fresh archive if the cached one is damaged.
if [ ! -f "$LIB/libonnxruntime.a" ]; then
  mkdir -p "$CACHE"
  ARCHIVE="$CACHE/$STEM.tar.bz2"
  for attempt in cached fresh; do
    if [ "$attempt" = fresh ]; then rm -f "$ARCHIVE"; fi
    if [ ! -f "$ARCHIVE" ]; then
      if [ -n "${SHERPA_ONNX_ARCHIVE_DIR:-}" ] && [ -f "$SHERPA_ONNX_ARCHIVE_DIR/$STEM.tar.bz2" ]; then
        cp "$SHERPA_ONNX_ARCHIVE_DIR/$STEM.tar.bz2" "$ARCHIVE.part"
      else
        echo "Downloading $STEM.tar.bz2" >&2
        curl -fL --retry 3 -o "$ARCHIVE.part" \
          "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$VERSION/$STEM.tar.bz2"
      fi
      mv "$ARCHIVE.part" "$ARCHIVE"
    fi
    rm -rf "$CACHE/$STEM"
    if tar -xjf "$ARCHIVE" -C "$CACHE" && [ -f "$LIB/libonnxruntime.a" ]; then break; fi
    echo "unpacking $STEM.tar.bz2 did not give $LIB/libonnxruntime.a ($attempt archive)" >&2
  done
fi

if [ ! -f "$LIB/libonnxruntime.a" ]; then
  echo "error: $LIB has no libonnxruntime.a; ort cannot be pointed at it" >&2
  exit 1
fi

echo "ONNX Runtime for ort and sherpa-onnx: $LIB" >&2
echo "export ORT_LIB_LOCATION=\"$LIB\""
echo "export SHERPA_ONNX_LIB_DIR=\"$LIB\""
