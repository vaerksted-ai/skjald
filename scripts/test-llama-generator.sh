#!/usr/bin/env bash
# Runs the REAL on-device generator (skjald-ios/Sources/Features/Ask/SkjaldLlmGenerator.swift, i.e.
# llama.cpp via llama.framework's macOS slice, CPU only: Metal on Intel Macs gives garbage) on this
# Mac, against a small GGUF that is already downloaded. Reports tokens per second.
#   1. the missing model file: the message must point to Settings
#   2. generate() directly, and cancel semantics (no core)
#   3. the core's write_outcome with the built-in provider on a seeded transcript
# Usage: test-llama-generator.sh [path/to/model.gguf] (default: the Qwen3.5 4B in the Tauri app's
# models folder, linked read-only into a temp data dir). Host only; nothing here runs on a device.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
cd "$ROOT"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
MODEL="${1:-$HOME/Library/Application Support/skjald.vaerksted.ai/models/summary/Qwen3.5-4B-Q4_K_M.gguf}"
[ -f "$MODEL" ] || { echo "no model at $MODEL" >&2; exit 1; }

skjald-ios/scripts/stage-llama-framework.sh macos
FW="$ROOT/skjald-ios/Frameworks-macos"

cargo build -p skjald-ffi
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate \
    --library "$TARGET_DIR/debug/libskjald_ffi.dylib" --language swift --out-dir "$OUT"
cp "$OUT/skjald_ffiFFI.modulemap" "$OUT/module.modulemap"
cp skjald-ffi/harness/llama.swift "$OUT/main.swift"
# A private copy of the library: with a shared CARGO_TARGET_DIR another build may replace it mid-run.
mkdir -p "$OUT/lib"
cp "$TARGET_DIR/debug/libskjald_ffi.dylib" "$OUT/lib/"
install_name_tool -id "@rpath/libskjald_ffi.dylib" "$OUT/lib/libskjald_ffi.dylib"

swiftc -swift-version 5 -I "$OUT" -L "$OUT/lib" -lskjald_ffi -F "$FW" -framework llama \
    -Xlinker -rpath -Xlinker "$OUT/lib" -Xlinker -rpath -Xlinker "$FW" \
    "$OUT/main.swift" "$OUT/skjald_ffi.swift" skjald-ios/Sources/Features/Ask/SkjaldLlmGenerator.swift \
    -o "$OUT/harness"

DB="$OUT/data/test.sqlite"
mkdir -p "$OUT/data/models/summary"
"$OUT/harness" "$DB" init   # creates and migrates the database

NOW="2026-07-28T14:02:00Z"
sqlite3 "$DB" "
INSERT INTO meetings (id,title,created_at,updated_at,started_at,ended_at,source) VALUES
  ('m1','Launch sync','$NOW','$NOW','$NOW','2026-07-28T14:30:00Z','recording');
INSERT INTO speakers (id,display_name,created_at,updated_at) VALUES ('s1','Mette','$NOW','$NOW'),('s2','Jonas','$NOW','$NOW');
INSERT INTO transcripts (id,meeting_id,transcript,timestamp,audio_start_time,speaker_id) VALUES
  ('a','m1','Thanks for joining. The goal today is to settle the launch date and who owns what.','t',1,'s1'),
  ('b','m1','The App Store review came back clean, so we can move the launch to the 13th of August.','t',14,'s2'),
  ('c','m1','Good. Jonas, can you finish the onboarding copy by Friday?','t',29,'s1'),
  ('d','m1','Yes, I will have the onboarding copy done by Friday and send it to legal.','t',38,'s2'),
  ('e','m1','Then I will book the press call for the 12th and tell the partners about the new date.','t',47,'s1'),
  ('f','m1','One risk: the Danish consent wording is still pending legal sign off. If that slips, the launch slips.','t',60,'s2'),
  ('g','m1','Agreed. We decide on the 8th whether the date holds. Anything else? No. Thanks everyone.','t',75,'s1');
INSERT INTO settings (id,provider,model,whisperModel,customOpenAIConfig) VALUES ('1','builtin-ai','qwen3.5:4b','large-v3',NULL);
"

echo "== missing model: plain message pointing to Settings"
"$OUT/harness" "$DB" missing | tee "$OUT/missing.txt"
grep -q "^DONE$" "$OUT/missing.txt"

echo "== generator directly (real model, CPU)"
"$OUT/harness" "$DB" direct "$MODEL" | tee "$OUT/direct.txt"
grep -q "^DONE$" "$OUT/direct.txt"

echo "== write_outcome through the core (real model, CPU)"
ln -s "$MODEL" "$OUT/data/models/summary/$(basename "$MODEL")"
"$OUT/harness" "$DB" outcome | tee "$OUT/outcome.txt"
grep -q "^DONE$" "$OUT/outcome.txt"
echo "OK"
