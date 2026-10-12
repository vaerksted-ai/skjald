#!/usr/bin/env bash
# Parakeet gives its memory back when it is freed for a write-up: choose it, transcribe a spoken clip, free it
# (speech_engine_release), check the process's footprint fell, then transcribe again. Real Parakeet model (only READ, from the
# desktop app's models folder, symlinked), real audio (made with `say`).
#
#   scripts/test-swift-release.sh [app data dir with models/]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DATA="${1:-$HOME/Library/Application Support/skjald.vaerksted.ai}"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
TARGET_DIR="$CARGO_TARGET_DIR"

SHERPA_VERSION="$(grep -E '^sherpa-onnx = ' "$ROOT/frontend/src-tauri/Cargo.toml" | sed -E 's/.*version = "([^"]+)".*/\1/')"
case "$(uname -m)" in arm64) PLAT=osx-arm64 ;; *) PLAT=osx-x64 ;; esac
LIB="$TARGET_DIR/sherpa-onnx-prebuilt/sherpa-onnx-v$SHERPA_VERSION-$PLAT-static-lib/lib"
[ -f "$LIB/libonnxruntime.a" ] && export ORT_LIB_LOCATION="$LIB"

cargo build -p skjald-ffi
LIBFFI="$TARGET_DIR/debug/libskjald_ffi.dylib"
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate \
    --library "$LIBFFI" --language swift --out-dir "$OUT"
cp "$OUT/skjald_ffiFFI.modulemap" "$OUT/module.modulemap"

mkdir -p "$OUT/src" "$OUT/data"
cp skjald-ffi/harness/engines_release.swift "$OUT/src/main.swift"
swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    "$OUT/src/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/harness"

# A spoken clip: about twenty seconds, 16 kHz mono.
say -v Samantha -o "$OUT/clip.aiff" "The quarterly review starts with the budget. Marketing asked for more time, and engineering will ship the release on Friday. We agreed to meet again next week to look at the numbers, and Anna will send the notes to everyone afterwards."
afconvert -f WAVE -d LEI16@16000 -c 1 "$OUT/clip.aiff" "$OUT/clip.wav"
mkdir -p "$OUT/data"
ln -s "$DATA/models" "$OUT/data/models"

"$OUT/harness" "$OUT/data/test.sqlite" "$OUT/clip.wav" | tee "$OUT/result.txt"
grep -q "^OK$" "$OUT/result.txt"
