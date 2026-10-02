#!/usr/bin/env bash
# Proves Swift can drive the calendar surface of the Rust core (Google and Outlook sign-in URLs, the CSRF check,
# connection and upcoming events): builds skjald-ffi, generates the Swift bindings, compiles
# skjald-ffi/harness/calendar_main.swift against them and runs it on a temporary database.
# Host (Mac) only; needs no account and no network. Prints "ok <check>" per check and "DONE" at the end.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
cd "$ROOT"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

# Several worktrees can share one target folder, and each build overwrites the same libskjald_ffi.dylib: take
# a private copy right after building and check it is this tree's (it has the calendar functions), else retry.
has_calendar() { [ "$(nm -gU "$OUT/libskjald_ffi.dylib" | grep -c skjaldcore_calendar_begin_sign_in)" -gt 0 ]; }
for attempt in 1 2 3; do
    cargo build -p skjald-ffi
    cp "$TARGET_DIR/debug/libskjald_ffi.dylib" "$OUT/libskjald_ffi.dylib"
    has_calendar && break
    echo "the shared library is another tree's; building again ($attempt)"
done
has_calendar
LIB="$OUT/libskjald_ffi.dylib"
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate \
    --library "$LIB" --language swift --out-dir "$OUT"
cp "$OUT/skjald_ffiFFI.modulemap" "$OUT/module.modulemap"

# Top-level code needs a file called main.swift.
cp skjald-ffi/harness/calendar_main.swift "$OUT/main.swift"
swiftc -swift-version 5 -I "$OUT" -L "$OUT" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$OUT" \
    "$OUT/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/calendar-harness"

mkdir -p "$OUT/data"
"$OUT/calendar-harness" "$OUT/data/test.sqlite" | tee "$OUT/result.txt"
grep -q "^DONE$" "$OUT/result.txt"
echo "OK"
