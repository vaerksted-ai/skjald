#!/usr/bin/env bash
# Proves the intelligence surface works from Swift against the real Rust core (host build):
#   * ask() through a provider over HTTP (a local OpenAI-compatible stand-in server)
#   * write_outcome() finishing with an outcome-written event received by a Swift EventListener
#   * ask() through the built-in model, where Rust calls a Swift LlmGenerator
#   * transcribe_rest() refusing plainly while no engine is registered
# Host (Mac) only. It does not load a real model, and it does not run on a device.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
cleanup() { [ -n "${SERVER_PID:-}" ] && kill "$SERVER_PID" 2>/dev/null || true; rm -rf "$OUT"; }
trap cleanup EXIT
cd "$ROOT"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

cargo build -p skjald-ffi
LIB="$TARGET_DIR/debug/libskjald_ffi.dylib"
cargo run -q -p skjald-ffi --bin uniffi-bindgen -- generate \
    --library "$LIB" --language swift --out-dir "$OUT"
cp "$OUT/skjald_ffiFFI.modulemap" "$OUT/module.modulemap"

cp skjald-ffi/harness/intelligence.swift "$OUT/main.swift"
swiftc -swift-version 5 -I "$OUT" -L "$TARGET_DIR/debug" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/debug" \
    "$OUT/main.swift" "$OUT/skjald_ffi.swift" -o "$OUT/harness"

# A stand-in for an OpenAI-compatible chat endpoint: every request gets the same cited answer.
cat > "$OUT/server.py" <<'PY'
import json, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
REPLY = '{"found": true, "answer": "The 13th.", "cited_line_ids": ["L2"]}'
class H(BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("content-length", 0)); self.rfile.read(n)
        body = json.dumps({"choices": [{"message": {"content": REPLY}}]}).encode()
        self.send_response(200); self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass
s = HTTPServer(("127.0.0.1", 0), H)
open(sys.argv[1], "w").write(str(s.server_address[1]))
s.serve_forever()
PY
python3 "$OUT/server.py" "$OUT/port" &
SERVER_PID=$!
for _ in $(seq 1 50); do [ -s "$OUT/port" ] && break; sleep 0.1; done
PORT="$(cat "$OUT/port")"

DB="$OUT/data/test.sqlite"
mkdir -p "$OUT/data"
"$OUT/harness" "$DB" none >/dev/null   # creates and migrates the database

NOW="2026-07-28T14:02:00Z"
sqlite3 "$DB" "
INSERT INTO meetings (id,title,created_at,updated_at,started_at,ended_at,source) VALUES
  ('m1','Launch sync','$NOW','$NOW','$NOW','2026-07-28T14:30:00Z','recording'),
  ('empty','Nothing said','$NOW','$NOW','$NOW','$NOW','recording');
INSERT INTO speakers (id,display_name,created_at,updated_at) VALUES ('s1','Mette','$NOW','$NOW');
INSERT INTO transcripts (id,meeting_id,transcript,timestamp,audio_start_time,speaker_id) VALUES
  ('a','m1','Hello everyone.','t',1,NULL),
  ('b','m1','We move the launch to the 12th.','t',74,'s1');
INSERT INTO transcript_edits (meeting_id,line_id,text,speaker_id,created_at) VALUES
  ('m1','b','We move the launch to the 13th.',NULL,'$NOW');
INSERT INTO settings (id,provider,model,whisperModel,customOpenAIConfig) VALUES
  ('1','custom-openai','m','large-v3','{\"endpoint\":\"http://127.0.0.1:$PORT\",\"model\":\"m\",\"apiKey\":null,\"maxTokens\":null,\"temperature\":null,\"topP\":null}');
"

echo "== provider over HTTP"
"$OUT/harness" "$DB" http | tee "$OUT/http.txt"
grep -q "^DONE$" "$OUT/http.txt"

# The built-in model needs its file to exist (the fake generator never reads it).
MODELS="$OUT/data/models/summary"
mkdir -p "$MODELS"
: > "$MODELS/gemma-3-1b-it-Q8_0.gguf"
sqlite3 "$DB" "UPDATE settings SET provider='builtin-ai', model='gemma3:1b' WHERE id='1';"

echo "== built-in model through a Swift generator"
"$OUT/harness" "$DB" builtin | tee "$OUT/builtin.txt"
grep -q "^DONE$" "$OUT/builtin.txt"
echo "OK"
