#!/usr/bin/env bash
# Builds skjald-ffi for an iOS slice and generates the Swift bindings the app compiles in.
#
#   build-core.sh [debug|release] [device|simulator]
#
# Writes:
#   Core/<slice>/libskjald_ffi.a        the Rust core, linked into the app
#   Core/include/                       C header + module.modulemap (SWIFT_INCLUDE_PATHS)
#   Sources/Generated/skjald_ffi.swift  the Swift API
# All of these are generated and gitignored.
set -euo pipefail

PROFILE="${1:-debug}"
SLICE="${2:-device}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
# Honour CARGO_TARGET_DIR (parallel worktrees share one build folder); default is <repo>/target.
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

case "$SLICE" in
  device) TRIPLE=aarch64-apple-ios ;;
  simulator)
    if [ "$(uname -m)" = arm64 ]; then TRIPLE=aarch64-apple-ios-sim; else TRIPLE=x86_64-apple-ios; fi ;;
  *) echo "slice must be device or simulator" >&2; exit 2 ;;
esac

CARGO_FLAGS=()
[ "$PROFILE" = release ] && CARGO_FLAGS+=(--release)

# Speech-to-text (whisper.cpp through whisper-rs) is compiled into the library: Metal for the GPU,
# CoreML for the encoder. SKJALD_FFI_FEATURES= (empty) builds the light library with no engine; the
# Swift API is the same either way (the calls then say the engine is not in this build).
FEATURES="${SKJALD_FFI_FEATURES-whisper,metal,coreml}"
FEATURE_FLAGS=()
[ -n "$FEATURES" ] && FEATURE_FLAGS+=(--features "$FEATURES")

cd "$ROOT"
# Same deployment target the Tauri iOS build uses (llama.framework needs 16.4; keep in step).
IPHONEOS_DEPLOYMENT_TARGET=16.4 cargo build -p skjald-ffi --lib --target "$TRIPLE" ${FEATURE_FLAGS[@]+"${FEATURE_FLAGS[@]}"} ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}

mkdir -p "$HERE/Core/$SLICE" "$HERE/Core/include" "$HERE/Sources/Generated"
cp "$TARGET_DIR/$TRIPLE/$PROFILE/libskjald_ffi.a" "$HERE/Core/$SLICE/libskjald_ffi.a"

# Bindings are generated from the host build of the same crate (the iOS static lib cannot be loaded).
cargo build -p skjald-ffi --lib
HOST_LIB="$TARGET_DIR/debug/libskjald_ffi.dylib"
GEN="$(mktemp -d)"
trap 'rm -rf "$GEN"' EXIT
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate --library "$HOST_LIB" --language swift --out-dir "$GEN"
cp "$GEN/skjald_ffi.swift" "$HERE/Sources/Generated/skjald_ffi.swift"
cp "$GEN/skjald_ffiFFI.h" "$HERE/Core/include/skjald_ffiFFI.h"
cp "$GEN/skjald_ffiFFI.modulemap" "$HERE/Core/include/module.modulemap"
echo "core built: $TRIPLE ($PROFILE)"
