#!/usr/bin/env bash
# Exercises the hviske (Danish) engine from Swift on the host (Mac), through the same UniFFI calls the app
# uses. Without arguments it needs no weights: the capability, the status, the plain refusals and that a
# failed choice saves nothing. With the model folder and an audio file it also imports through hviske.
# The weights are CC BY-NC 4.0 and gated: they are only READ, never downloaded or copied.
#
#   scripts/test-swift-hviske.sh
#   scripts/test-swift-hviske.sh <hviske model folder> <audio file>
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MODEL="${1:-}"
AUDIO="${2:-}"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
TARGET_DIR="$CARGO_TARGET_DIR"

SHERPA_VERSION="$(awk '/^\[dependencies\.sherpa-onnx\]/{f=1;next} /^\[/{f=0} f && /^version *=/{gsub(/.*= *"|".*/,"");print;exit}' "$ROOT/skjald-core/Cargo.toml")"
case "$(uname -m)" in arm64) PLAT=osx-arm64 ;; *) PLAT=osx-x64 ;; esac
LIB="$TARGET_DIR/sherpa-onnx-prebuilt/sherpa-onnx-v$SHERPA_VERSION-$PLAT-static-lib/lib"
[ -f "$LIB/libonnxruntime.a" ] && export ORT_LIB_LOCATION="$LIB"

cargo build -p skjald-ffi
LIBFFI="$TARGET_DIR/debug/libskjald_ffi.dylib"
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate \
    --library "$LIBFFI" --language swift --out-dir "$OUT"
cp "$OUT/skjald_ffiFFI.modulemap" "$OUT/module.modulemap"

mkdir -p "$OUT/src" "$OUT/data"
cp skjald-ffi/harness/hviske.swift "$OUT/src/main.swift"
swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    "$OUT/src/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/harness"

if [ -n "$MODEL" ] && [ -n "$AUDIO" ]; then
    "$OUT/harness" "$OUT/data/test.sqlite" "$MODEL" "$AUDIO" | tee "$OUT/result.txt"
else
    "$OUT/harness" "$OUT/data/test.sqlite" | tee "$OUT/result.txt"
fi
grep -q "^OK$" "$OUT/result.txt"
