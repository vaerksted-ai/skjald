#!/usr/bin/env bash
# Exercises the ONNX engines from Swift on the host (Mac), through the same UniFFI calls the app
# uses: Parakeet, the diarization that follows an import, naming a voice, and the name coming back
# in the next meeting. Real models (only READ), real audio.
#
#   scripts/test-swift-engines.sh <audio file> [app data dir with models/]
#
# The app data dir defaults to the desktop app's. Its models are symlinked into a temp dir, so the
# database and meeting folders never touch it. See scripts/test-engines-real.sh for why one ONNX
# Runtime (ORT_LIB_LOCATION) has to serve both engines.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
AUDIO="${1:?usage: test-swift-engines.sh <audio file> [app data dir]}"
DATA="${2:-$HOME/Library/Application Support/skjald.vaerksted.ai}"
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
cp skjald-ffi/harness/engines.swift "$OUT/src/main.swift"
ln -s "$DATA/models" "$OUT/data/models"
swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    "$OUT/src/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/harness"

"$OUT/harness" "$OUT/data/test.sqlite" "$AUDIO" | tee "$OUT/result.txt"
grep -q "^OK$" "$OUT/result.txt"
