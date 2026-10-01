#!/usr/bin/env bash
# Exercises the onboarding half of the Rust core from Swift on the host (Mac): first-launch status,
# recommendations by RAM, model listings, completing. Same recipe as test-swift-ffi.sh.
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

# The harness has top-level code, so it must be the file named main.swift.
mkdir -p "$OUT/src"
cp skjald-ffi/harness/onboarding.swift "$OUT/src/main.swift"
swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    "$OUT/src/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/harness"

"$OUT/harness" "$OUT/data/test.sqlite" | tee "$OUT/result.txt"
grep -q "^OK$" "$OUT/result.txt"
