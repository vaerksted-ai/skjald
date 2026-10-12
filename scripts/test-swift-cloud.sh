#!/usr/bin/env bash
# Proves Swift can drive Skjald Cloud through the Rust core: builds skjald-ffi, generates the Swift bindings, starts a
# stand-in service (skjald-ffi/harness/cloud_mock_server.py), compiles skjald-ffi/harness/cloud_main.swift and runs it
# on a temporary database and app data folder: account calls, Process on, a cloud import through the in-process uploader
# and through a Swift CloudUploader. Host (Mac) only. Prints "ok <check>" per check and "DONE" at the end.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
MOCK_PID=""
cleanup() { [ -n "$MOCK_PID" ] && kill "$MOCK_PID" 2>/dev/null || true; rm -rf "$OUT"; }
trap cleanup EXIT
cd "$ROOT"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

cargo build -p skjald-ffi
LIB="$TARGET_DIR/debug/libskjald_ffi.dylib"
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate \
    --library "$LIB" --language swift --out-dir "$OUT"
cp "$OUT/skjald_ffiFFI.modulemap" "$OUT/module.modulemap"

# Top-level code needs a file called main.swift.
cp skjald-ffi/harness/cloud_main.swift "$OUT/main.swift"
swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    "$OUT/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/cloud-harness"

# The stand-in service, on a free port.
python3 skjald-ffi/harness/cloud_mock_server.py "$OUT/port" &
MOCK_PID=$!
for _ in $(seq 1 50); do [ -s "$OUT/port" ] && break; sleep 0.1; done
BASE="http://127.0.0.1:$(cat "$OUT/port")"

# Three seconds of 16 kHz mono silence: the audio the import sends.
python3 - "$OUT/take.wav" <<'EOF'
import struct, sys, wave
w = wave.open(sys.argv[1], "wb")
w.setnchannels(1); w.setsampwidth(2); w.setframerate(16000)
w.writeframes(struct.pack("<h", 0) * 16000 * 3)
w.close()
EOF

mkdir -p "$OUT/data"
"$OUT/cloud-harness" "$OUT/data/test.sqlite" "$BASE" "$OUT/take.wav" | tee "$OUT/result.txt"
grep -q "^DONE$" "$OUT/result.txt"
echo "OK"
