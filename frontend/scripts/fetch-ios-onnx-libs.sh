#!/bin/bash
# Fetches the iOS ONNX Runtime / sherpa-onnx static libraries the Rust build needs, and
# lays them out under `frontend/src-tauri/ios-libs/<slice>/` in the shape the -sys crates
# expect.
#
# Why this exists
# ---------------
# `ort-sys` and `sherpa-onnx-sys` both download prebuilt native libraries at build time,
# and neither publishes an iOS build. Left alone they abort the whole compile with
#     ort-sys:         downloaded binaries not available for target aarch64-apple-ios
#     sherpa-onnx-sys: Unsupported target for sherpa-onnx prebuilt libs: os=ios, arch=...
# The error text suggests compiling ONNX Runtime from source. That isn't necessary: both
# crates consult an environment variable *before* their download path -
#     ORT_LIB_LOCATION      (ort-sys, prepare_libort_dir)
#     SHERPA_ONNX_LIB_DIR   (sherpa-onnx-sys, resolve_lib_dir)
# - so pointing them at prebuilt iOS libraries is enough. Upstream sherpa-onnx publishes an
# iOS release per version, and it bundles a matching ONNX Runtime, so one download covers
# both crates.
#
# Two shims are applied, both of which are worked around here rather than upstream:
#
#   1. Library naming. sherpa-onnx-sys emits `-l` flags for twelve component archives
#      (libsherpa-onnx-core.a, libkaldi-decoder-core.a, ...), but the iOS release ships a
#      single merged libsherpa-onnx.a. Each expected name is symlinked to that one archive.
#      This is safe for static archives: the linker pulls each member once and ignores the
#      repeats.
#   2. ONNX Runtime version. ort-sys targets ONNX Runtime 1.22.0 while sherpa's iOS release
#      bundles a newer one. The ONNX C API is backward compatible, so the bundled copy
#      serves both and only one libonnxruntime.a ends up in the link - which also avoids
#      duplicate symbols from linking two different ONNX Runtime builds.
#
# Usage: fetch-ios-onnx-libs.sh [device|simulator]        (default: device)
#
#   device      arm64, for real iPhones/iPads
#   simulator   arm64 + x86_64 fat archive; x86_64 is the slice an Intel Mac's
#               Simulator needs
#
# On success it prints the two `export` lines to feed the build. They must be set for
# `cargo build`/`cargo check`/`tauri ios` runs targeting iOS, e.g.
#     eval "$(./frontend/scripts/fetch-ios-onnx-libs.sh device | tail -2)"

set -e

SLICE_ARG="${1:-device}"
case "$SLICE_ARG" in
    device)    XC_SLICE="ios-arm64" ;;
    simulator) XC_SLICE="ios-arm64_x86_64-simulator" ;;
    *)
        echo "❌ Invalid slice: $SLICE_ARG (expected 'device' or 'simulator')" >&2
        exit 1
        ;;
esac

# Resolve every path from this script's own location rather than the caller's working
# directory, so it behaves the same whether invoked from the repo root or frontend/.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRONTEND_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
WORKSPACE_ROOT="$(cd "$FRONTEND_DIR/.." && pwd)"
CARGO_TOML="$FRONTEND_DIR/src-tauri/Cargo.toml"
CACHE_DIR="$WORKSPACE_ROOT/target/ios-onnx-cache"
DEST_DIR="$FRONTEND_DIR/src-tauri/ios-libs/$SLICE_ARG"

# Track the crate version rather than hardcoding one: sherpa-onnx-sys looks for an archive
# matching its own CARGO_PKG_VERSION, so a bumped dependency needs the matching release.
if [ ! -f "$CARGO_TOML" ]; then
    echo "❌ Could not find Cargo.toml at $CARGO_TOML" >&2
    exit 1
fi
SHERPA_VERSION=$(grep -E '^sherpa-onnx = ' "$CARGO_TOML" | sed -E 's/.*version = "([^"]+)".*/\1/')
if [ -z "$SHERPA_VERSION" ]; then
    echo "❌ Could not parse the sherpa-onnx version from $CARGO_TOML" >&2
    exit 1
fi

ARCHIVE_NAME="sherpa-onnx-v${SHERPA_VERSION}-ios.tar.bz2"
ARCHIVE_URL="https://github.com/k2-fsa/sherpa-onnx/releases/download/v${SHERPA_VERSION}/${ARCHIVE_NAME}"
ARCHIVE_PATH="$CACHE_DIR/$ARCHIVE_NAME"
EXTRACT_DIR="$CACHE_DIR/v${SHERPA_VERSION}"

echo "📦 sherpa-onnx v${SHERPA_VERSION}, slice: ${SLICE_ARG} (${XC_SLICE})"

mkdir -p "$CACHE_DIR"
if [ ! -f "$ARCHIVE_PATH" ]; then
    echo "⬇️  Downloading $ARCHIVE_NAME"
    # Download to a temp path first so an interrupted transfer can't leave a truncated
    # archive behind that later runs would treat as cached.
    if ! curl -fSL --progress-bar -o "$ARCHIVE_PATH.partial" "$ARCHIVE_URL"; then
        rm -f "$ARCHIVE_PATH.partial"
        echo "❌ Download failed: $ARCHIVE_URL" >&2
        echo "   Check that an iOS release exists for v${SHERPA_VERSION} at" >&2
        echo "   https://github.com/k2-fsa/sherpa-onnx/releases" >&2
        exit 1
    fi
    mv "$ARCHIVE_PATH.partial" "$ARCHIVE_PATH"
else
    echo "🔍 Using cached archive: $ARCHIVE_PATH"
fi

if [ ! -d "$EXTRACT_DIR/build-ios" ]; then
    echo "📂 Extracting..."
    mkdir -p "$EXTRACT_DIR"
    tar xjf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"
fi

MERGED_LIB="$EXTRACT_DIR/build-ios/sherpa-onnx.xcframework/$XC_SLICE/libsherpa-onnx.a"
if [ ! -f "$MERGED_LIB" ]; then
    echo "❌ Expected merged library not found: $MERGED_LIB" >&2
    echo "   The archive layout may have changed upstream." >&2
    exit 1
fi

# The bundled ONNX Runtime sits under a version-named directory; glob it rather than
# pinning a version, since it tracks whatever sherpa built against.
ORT_FRAMEWORK_BIN=$(echo "$EXTRACT_DIR"/build-ios/ios-onnxruntime/*/onnxruntime.xcframework/"$XC_SLICE"/onnxruntime.framework/onnxruntime)
if [ ! -f "$ORT_FRAMEWORK_BIN" ]; then
    echo "❌ Expected bundled ONNX Runtime not found under $EXTRACT_DIR/build-ios/ios-onnxruntime" >&2
    exit 1
fi
ORT_BUNDLED_VERSION=$(basename "$(dirname "$(dirname "$(dirname "$(dirname "$ORT_FRAMEWORK_BIN")")")")")

# Must stay in sync with SHERPA_ONNX_STATIC_LIBS in sherpa-onnx-sys/build.rs. `onnxruntime`
# is in that list too but is handled separately below, since it is a genuinely distinct
# archive rather than another alias of the merged one.
SHERPA_COMPONENT_LIBS=(
    sherpa-onnx-c-api
    sherpa-onnx-core
    kaldi-decoder-core
    sherpa-onnx-kaldifst-core
    sherpa-onnx-fstfar
    sherpa-onnx-fst
    kaldi-native-fbank-core
    kissfft-float
    piper_phonemize
    espeak-ng
    ucd
    ssentencepiece_core
)

rm -rf "$DEST_DIR"
mkdir -p "$DEST_DIR"
for lib in "${SHERPA_COMPONENT_LIBS[@]}"; do
    ln -sf "$MERGED_LIB" "$DEST_DIR/lib${lib}.a"
done
ln -sf "$ORT_FRAMEWORK_BIN" "$DEST_DIR/libonnxruntime.a"

echo "✅ Staged $(( ${#SHERPA_COMPONENT_LIBS[@]} + 1 )) libraries in $DEST_DIR"
echo "   sherpa-onnx v${SHERPA_VERSION} + bundled ONNX Runtime ${ORT_BUNDLED_VERSION}"
echo "   architectures: $(lipo -info "$MERGED_LIB" 2>/dev/null | sed -E 's/.*(are|is architecture): //')"
echo ""
echo "export ORT_LIB_LOCATION=\"$DEST_DIR\""
echo "export SHERPA_ONNX_LIB_DIR=\"$DEST_DIR\""
