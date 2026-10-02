#!/usr/bin/env bash
# Crash recovery and compact audio from Swift against the real Rust core (host build): an unfinished
# take is found, recovered into a session, encoded to AAC by the app's own AudioCompactor and swapped in
# by the core. See skjald-ffi/harness/recovery/main.swift. Needs macOS (say, afconvert, AVFoundation).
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
    skjald-ffi/harness/recovery/main.swift skjald-ios/Sources/Features/Recording/AudioCompactor.swift \
    "$OUT/skjald_ffi.swift" -o "$OUT/harness"

"$OUT/harness" "$OUT/work"
