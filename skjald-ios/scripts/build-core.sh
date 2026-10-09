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

# SKJALD_SKIP_CORE_BUILD=1: the library and bindings were just built by an earlier run of this
# script (it takes minutes, and queues behind other cargo builds on a shared target folder), so
# Xcode's pre-build phase has nothing to do.
if [ "${SKJALD_SKIP_CORE_BUILD:-0}" = 1 ]; then echo "core build skipped"; exit 0; fi
# SKJALD_SKIP_CORE=1: keep the Core/ and Sources/Generated/ already in place (parallel worktrees share one
# cargo target folder, so the library found there may belong to another branch).
[ -n "${SKJALD_SKIP_CORE:-}" ] && { echo "core: skipped"; exit 0; }

PROFILE="${1:-debug}"
SLICE="${2:-device}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
# The Skjald Cloud address is compiled into the core (skjald-core `DEFAULT_SERVICE_URL`, read with
# option_env!). A build without it has no address: "Email me a code" then fails before any request leaves
# the phone, and the Service field on the Cloud page only exists in Debug builds. So default it here, where
# the core is compiled. SKJALD_CLOUD_URL=<https address> in the environment points a build elsewhere, and
# SKJALD_CLOUD_URL= (empty) builds with none. The address typed in a Debug build still overrides it.
export SKJALD_CLOUD_URL="${SKJALD_CLOUD_URL-https://cloud.skjald.app}"
# Xcode runs this phase with SDKROOT pointing at the iPhone SDK. Cargo also compiles build scripts and their
# dependencies for the Mac, and the C code in those (`ring`, a build dependency of sherpa-onnx-sys) then fails
# against the iPhone SDK with "architecture not supported". Unsetting it is no better: the compiler Xcode puts
# first on PATH has no SDK of its own ("TargetConditionals.h not found"). So point it at the macOS SDK, which
# is what a build from the terminal gets from the `cc` shim. cc-rs ignores an SDKROOT that is not the SDK a
# target needs and asks `xcrun` for the iPhone SDK itself, so the iOS compile is unaffected. Earlier builds
# only got away with it because a shared target folder already held the Mac build; a clean checkout does not.
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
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

# The ONNX engines (Parakeet, diarization, voice prints). Their -sys crates cannot download an iOS
# build, so the libraries are staged first and handed to THIS cargo invocation only (the host build
# below, which generates the bindings, must keep downloading the macOS ones). SKJALD_ONNX=0 builds
# the core without them (faster; the engines then report that they are not part of the build).
ONNX_ENV=()
HOST_FLAGS=()
if [ "${SKJALD_ONNX:-1}" = 0 ]; then
  CARGO_FLAGS+=(--no-default-features)
  HOST_FLAGS+=(--no-default-features)
else
  while IFS= read -r line; do ONNX_ENV+=("$line"); done < <("$HERE/scripts/stage-onnx-ios.sh" "$SLICE" "$TRIPLE")
fi

# Same deployment target the Tauri iOS build uses (llama.framework needs 16.4; keep in step).
# Only the static library is built: the crate also declares a cdylib (the host build for the Swift
# bindings needs it), and linking that for iOS fails once ONNX Runtime is in the graph, because
# ort-sys asks for `-lclang_rt.osx` on every Apple target. The app links libskjald_ffi.a in Xcode.
env ${ONNX_ENV[@]+"${ONNX_ENV[@]}"} IPHONEOS_DEPLOYMENT_TARGET=16.4 cargo rustc -p skjald-ffi --lib --crate-type staticlib --target "$TRIPLE" ${FEATURE_FLAGS[@]+"${FEATURE_FLAGS[@]}"} ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}

mkdir -p "$HERE/Core/$SLICE" "$HERE/Core/include" "$HERE/Sources/Generated"
cp "$TARGET_DIR/$TRIPLE/$PROFILE/libskjald_ffi.a" "$HERE/Core/$SLICE/libskjald_ffi.a"

# Bindings are generated from the host build of the same crate (the iOS static lib cannot be loaded).
cargo build -p skjald-ffi --lib ${HOST_FLAGS[@]+"${HOST_FLAGS[@]}"}
HOST_LIB="$TARGET_DIR/debug/libskjald_ffi.dylib"
GEN="$(mktemp -d)"
trap 'rm -rf "$GEN"' EXIT
cargo run -q -p skjald-ffi ${HOST_FLAGS[@]+"${HOST_FLAGS[@]}"} --bin uniffi-bindgen -- generate --library "$HOST_LIB" --language swift --out-dir "$GEN"
cp "$GEN/skjald_ffi.swift" "$HERE/Sources/Generated/skjald_ffi.swift"
cp "$GEN/skjald_ffiFFI.h" "$HERE/Core/include/skjald_ffiFFI.h"
cp "$GEN/skjald_ffiFFI.modulemap" "$HERE/Core/include/module.modulemap"
echo "core built: $TRIPLE ($PROFILE)"
