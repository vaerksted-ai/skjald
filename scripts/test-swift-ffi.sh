#!/usr/bin/env bash
# Proves Swift can call the Rust core: builds skjald-ffi, generates the Swift bindings, compiles
# skjald-ffi/harness/main.swift against them, and checks what it reads from a real database.
# Host (Mac) only; for the iPhone use `cargo build -p skjald-ffi --lib --target aarch64-apple-ios`.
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
    skjald-ffi/harness/main.swift "$OUT/skjald_ffi.swift" -o "$OUT/harness"

DB="$OUT/test.sqlite"
echo "== empty database"
"$OUT/harness" "$DB" | tee "$OUT/empty.txt"
grep -q "^sessions: 0$" "$OUT/empty.txt"

sqlite3 "$DB" "INSERT INTO meetings (id,title,created_at,updated_at,started_at,ended_at,source) VALUES
  ('m1','Budget review','2026-09-30T09:00:00Z','2026-09-30T10:00:00Z','2026-09-30T09:00:00Z','2026-09-30T09:48:00Z','recording'),
  ('m2','Standup','2026-10-01T08:00:00Z','2026-10-01T08:15:00Z','2026-10-01T08:00:00Z','2026-10-01T08:15:00Z','import');"

sqlite3 "$DB" "INSERT INTO transcripts (id,meeting_id,transcript,timestamp,audio_start_time) VALUES ('l1','m1','The budget is approved','t',12);"

echo "== two sessions"
"$OUT/harness" "$DB" | tee "$OUT/two.txt"
grep -q "^sessions: 2$" "$OUT/two.txt"
grep -q "^- m2 | Standup .*duration=900.0 | status=imported$" "$OUT/two.txt"   # newest first
grep -q "^- m1 | Budget review .*duration=2880.0 | status=none$" "$OUT/two.txt"
grep -q "Session not found" "$OUT/two.txt"
grep -q "^search: 1$" "$OUT/two.txt"
grep -q "^hit m1 l1 The budget is approved$" "$OUT/two.txt"
grep -q "^search empty: 0$" "$OUT/two.txt"
grep -q "^share destinations: 0$" "$OUT/two.txt"
grep -q "^share copy: Standup$" "$OUT/two.txt"
grep -q "^share md: 1 file, starts=# Standup$" "$OUT/two.txt"
grep -q "^share pdf: %PDF-1.4$" "$OUT/two.txt"
grep -q "^share email: subject=Standup mailto=true$" "$OUT/two.txt"
echo "OK"
