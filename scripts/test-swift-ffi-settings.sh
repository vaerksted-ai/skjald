#!/usr/bin/env bash
# Proves Swift can drive the Settings surface of the Rust core: builds skjald-ffi, generates the Swift bindings,
# compiles skjald-ffi/harness/settings_main.swift against them and runs it on a temporary database and app data folder.
# Host (Mac) only. Prints "ok <check>" per check and "DONE" at the end.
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

# Top-level code needs a file called main.swift.
cp skjald-ffi/harness/settings_main.swift "$OUT/main.swift"
swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    "$OUT/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/settings-harness"

mkdir -p "$OUT/data"
"$OUT/settings-harness" "$OUT/data/test.sqlite" | tee "$OUT/result.txt"
grep -q "^DONE$" "$OUT/result.txt"
echo "OK"
