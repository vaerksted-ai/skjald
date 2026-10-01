#!/usr/bin/env bash
# Drives the recording engine from Swift against the real Rust core (host build): consent hold,
# pushed audio, live transcription through a Swift TranscriptionEngine, stop, save, discard.
# See skjald-ffi/harness/recording/main.swift.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
cd "$ROOT"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

cargo build -p skjald-ffi
LIB="$TARGET_DIR/debug/libskjald_ffi.dylib"
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate \
    --library "$LIB" --language swift --out-dir "$OUT"
cp "$OUT/skjald_ffiFFI.modulemap" "$OUT/module.modulemap"

swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    skjald-ffi/harness/recording/main.swift "$OUT/skjald_ffi.swift" -o "$OUT/harness"

"$OUT/harness" "$OUT/recording.sqlite"
