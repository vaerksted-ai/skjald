#!/bin/bash
# Fetches the iOS ONNX Runtime / sherpa-onnx static libraries the Rust build needs, and
# lays them out under `skjald-ios/ios-libs/<slice>-<arch>/` in the shape the -sys
# crates expect.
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
# Three shims are applied, all worked around here rather than upstream:
#
#   1. Library naming. sherpa-onnx-sys emits `-l` flags for twelve component archives
#      (libsherpa-onnx-core.a, libkaldi-decoder-core.a, ...), but the iOS release ships a
#      single merged libsherpa-onnx.a. One expected name carries the merged archive; the
#      other eleven are *empty* archives (the 8-byte `!<arch>` magic, which rustc and ld64
#      both accept).
#
#      Pointing all twelve names at the merged archive also links, but only because a
#      linker pulls each archive member once. That reasoning does not carry over to
#      `crate-type = ["staticlib"]`: rustc *bundles* every `+bundle` native static lib into
#      libapp.a by copying all of its members unconditionally, so twelve aliases meant
#      twelve copies of all 314 objects - ~240 MB of duplicates in the archive Xcode links.
#      Empty stand-ins keep the -l flags satisfied without the duplication.
#   2. Archive format. Three of the four upstream archives are Mach-O *universal* wrappers
#      (`cafebabe`) rather than plain `!<arch>` archives - including the device ONNX
#      Runtime, which is universal despite holding a single arm64 slice. rustc's archive
#      reader rejects those outright:
#          error: failed to add native library ...: Unsupported archive identifier
#      so each is thinned to the target architecture with `lipo -thin`. This is invisible
#      to `cargo check`, which never builds the staticlib.
#   3. ONNX Runtime version. ort-sys targets ONNX Runtime 1.22.0 while sherpa's iOS release
#      bundles a newer one. The ONNX C API is backward compatible, so the bundled copy
#      serves both and only one libonnxruntime.a ends up in the link - which also avoids
#      duplicate symbols from linking two different ONNX Runtime builds. The merged sherpa
#      archive carries no ONNX Runtime objects of its own, so the two do not overlap.
#
# Usage: fetch-ios-onnx-libs.sh [device|simulator] [arch]   (default: device, arch auto)
#
#   device      real iPhones/iPads; always arm64
#   simulator   the Simulator; arm64 on Apple Silicon, x86_64 on Intel. Defaults to the
#               host architecture, which is the slice this Mac's Simulator needs; pass an
#               explicit arch to override.
#
# Because the libraries are thinned, a staging directory serves exactly one architecture,
# and is named `<slice>-<arch>` accordingly.
#
# On success it prints the two `export` lines to feed the build. They must be set for
# `cargo build`/`cargo check`/`tauri ios` runs targeting iOS, e.g.
#     eval "$(./skjald-ios/scripts/fetch-ios-onnx-libs.sh device | tail -2)"

set -e

SLICE_ARG="${1:-device}"
case "$SLICE_ARG" in
    device)    XC_SLICE="ios-arm64";                  DEFAULT_ARCH="arm64" ;;
    simulator) XC_SLICE="ios-arm64_x86_64-simulator"; DEFAULT_ARCH="$(uname -m)" ;;
    *)
        echo "❌ Invalid slice: $SLICE_ARG (expected 'device' or 'simulator')" >&2
        exit 1
        ;;
esac

ARCH="${2:-$DEFAULT_ARCH}"
if [ "$SLICE_ARG" = "device" ] && [ "$ARCH" != "arm64" ]; then
    echo "❌ The device slice is arm64 only (requested: $ARCH)" >&2
    exit 1
fi
case "$ARCH" in
    arm64|x86_64) ;;
    *)
        echo "❌ Invalid arch: $ARCH (expected 'arm64' or 'x86_64')" >&2
        exit 1
        ;;
esac

# Resolve every path from this script's own location rather than the caller's working
# directory, so it behaves the same whether invoked from the repo root or skjald-ios/.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
WORKSPACE_ROOT="$(cd "$IOS_DIR/.." && pwd)"
CARGO_TOML="$WORKSPACE_ROOT/skjald-core/Cargo.toml"
CACHE_DIR="${CARGO_TARGET_DIR:-$WORKSPACE_ROOT/target}/ios-onnx-cache"
DEST_DIR="$IOS_DIR/ios-libs/$SLICE_ARG-$ARCH"

# Track the crate version rather than hardcoding one: sherpa-onnx-sys looks for an archive
# matching its own CARGO_PKG_VERSION, so a bumped dependency needs the matching release.
if [ ! -f "$CARGO_TOML" ]; then
    echo "❌ Could not find Cargo.toml at $CARGO_TOML" >&2
    exit 1
fi
SHERPA_VERSION=$(awk '/^\[dependencies\.sherpa-onnx\]/{f=1;next} /^\[/{f=0} f && /^version *=/{gsub(/.*= *"|".*/,"");print;exit}' "$CARGO_TOML")
if [ -z "$SHERPA_VERSION" ]; then
    echo "❌ Could not parse the sherpa-onnx version from $CARGO_TOML" >&2
    exit 1
fi

ARCHIVE_NAME="sherpa-onnx-v${SHERPA_VERSION}-ios.tar.bz2"
ARCHIVE_URL="https://github.com/k2-fsa/sherpa-onnx/releases/download/v${SHERPA_VERSION}/${ARCHIVE_NAME}"
ARCHIVE_PATH="$CACHE_DIR/$ARCHIVE_NAME"
EXTRACT_DIR="$CACHE_DIR/v${SHERPA_VERSION}"

echo "📦 sherpa-onnx v${SHERPA_VERSION}, slice: ${SLICE_ARG}/${ARCH} (${XC_SLICE})"

# The Xcode "Build Rust Code" phase calls this on every build, so skip the work when the
# staged copy is already current. Keyed on the stamp matching the requested version+arch;
# the staging step below is otherwise a ~60 MB re-lipo each time.
STAMP="$DEST_DIR/.stamp"
if [ -f "$STAMP" ] && [ "$(cat "$STAMP" 2>/dev/null)" = "v${SHERPA_VERSION} ${XC_SLICE} ${ARCH}" ]; then
    echo "✅ Already staged in $DEST_DIR"
    echo ""
    echo "export ORT_LIB_LOCATION=\"$DEST_DIR\""
    echo "export SHERPA_ONNX_LIB_DIR=\"$DEST_DIR\""
    exit 0
fi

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

MERGED_LIB="$EXTRACT_DIR/build-ios/sherpa-onnx.xcframework/$XC_SLICE/libsherpa-onnx.a"

# Key extraction on the file we need, not on the directory: an interrupted extraction, or a
# restored CI cache that kept only the directory skeleton, leaves build-ios/ behind with
# nothing in it, and a directory check would then skip extracting for good.
if [ ! -f "$MERGED_LIB" ]; then
    echo "📂 Extracting..."
    mkdir -p "$EXTRACT_DIR"
    tar xjf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"
fi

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

# Copy `src` to `dst` as a plain `!<arch>` archive holding exactly $ARCH. Upstream ships
# some of these as Mach-O universal wrappers, which rustc refuses to read ("Unsupported
# archive identifier") even when they wrap a single slice, so anything universal is thinned.
stage_thin_archive() {
    local src="$1" dst="$2"
    if lipo -info "$src" 2>/dev/null | grep -q '^Architectures in the fat file'; then
        lipo -thin "$ARCH" -output "$dst" "$src" || {
            echo "❌ $src has no $ARCH slice (has: $(lipo -archs "$src"))" >&2
            exit 1
        }
    else
        local have
        have=$(lipo -archs "$src" 2>/dev/null || echo unknown)
        if [ "$have" != "$ARCH" ]; then
            echo "❌ $src is a thin $have archive, but $ARCH was requested" >&2
            exit 1
        fi
        cp "$src" "$dst"
    fi
}

rm -rf "$DEST_DIR"
mkdir -p "$DEST_DIR"

# The merged archive carries every sherpa component, so it is staged once under the first
# expected name. The remaining names exist only to satisfy sherpa-onnx-sys's `-l` flags and
# are empty archives - see shim 1 in the header for why they are not aliases of the merged
# one. `!<arch>` alone is a well-formed archive with no members.
stage_thin_archive "$MERGED_LIB" "$DEST_DIR/lib${SHERPA_COMPONENT_LIBS[0]}.a"
for lib in "${SHERPA_COMPONENT_LIBS[@]:1}"; do
    printf '!<arch>\n' > "$DEST_DIR/lib${lib}.a"
done
stage_thin_archive "$ORT_FRAMEWORK_BIN" "$DEST_DIR/libonnxruntime.a"
echo "v${SHERPA_VERSION} ${XC_SLICE} ${ARCH}" > "$STAMP"

echo "✅ Staged $(( ${#SHERPA_COMPONENT_LIBS[@]} + 1 )) libraries in $DEST_DIR"
echo "   sherpa-onnx v${SHERPA_VERSION} + bundled ONNX Runtime ${ORT_BUNDLED_VERSION}"
echo "   architecture: $ARCH ($(du -h "$DEST_DIR/lib${SHERPA_COMPONENT_LIBS[0]}.a" | cut -f1) sherpa + $(du -h "$DEST_DIR/libonnxruntime.a" | cut -f1) onnxruntime)"
echo ""
echo "export ORT_LIB_LOCATION=\"$DEST_DIR\""
echo "export SHERPA_ONNX_LIB_DIR=\"$DEST_DIR\""
