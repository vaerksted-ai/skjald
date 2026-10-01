#!/usr/bin/env bash
# Proves the Session workstream from Swift: builds skjald-ffi, generates the Swift bindings, seeds a
# database the way a recording would leave it, and runs skjald-ffi/harness/session/main.swift
# (FFI calls + the screen's pure rules in skjald-ios/Sources/Features/Session/SessionLogic.swift).
# Host (Mac) only.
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
    skjald-ffi/harness/session/main.swift \
    skjald-ios/Sources/Features/Session/SessionLogic.swift \
    skjald-ios/Sources/Formatting.swift \
    "$OUT/skjald_ffi.swift" -o "$OUT/harness"

DB="$OUT/test.sqlite"
"$OUT/harness" "$DB" init

sqlite3 "$DB" <<'SQL'
INSERT INTO meetings (id,title,created_at,updated_at,started_at,ended_at,source)
  VALUES ('s1','Budget review','2026-09-30T09:00:00Z','2026-09-30T10:00:00Z','2026-09-30T09:00:00Z','2026-09-30T09:48:00Z','recording');
INSERT INTO speakers (id,display_name,created_at,updated_at) VALUES
  ('sp1','Speaker 1','2026-09-30T09:00:00Z','2026-09-30T09:00:00Z'),
  ('sp2','Speaker 2','2026-09-30T09:00:00Z','2026-09-30T09:00:00Z');
INSERT INTO transcripts (id,meeting_id,transcript,timestamp,speaker_id,audio_start_time,audio_end_time,confidence,uncertain_word,uncertain_start,uncertain_end) VALUES
  ('l0','s1','Welcome everyone, let us start.','2026-09-30T09:00:05Z','speaker-me',0,4,0.95,NULL,NULL,NULL),
  ('l1','s1','I spoke with Bergman about the price band.','2026-09-30T09:00:10Z','sp1',5,9,0.31,'Bergman',13,20),
  ('l2','s1','Sounds good.','2026-09-30T09:00:20Z','sp2',130,132,NULL,NULL,NULL,NULL);
INSERT INTO summary_processes (meeting_id,status,created_at,updated_at,result) VALUES
  ('s1','completed','2026-09-30T10:00:00Z','2026-09-30T10:00:00Z',
   '{"markdown":"**Summary**\n\nScope for Q3 was cut to two things.\n\n**Key Decisions**\n\n- [21:14] Launch date moves to 12 September.\n- Danish onboarding ships first.\n\n**Action Items**\n\n1. Re-cut the QA plan - Owner: Mette, Due: Friday\n2. Ask Bergman for the price band"}');
INSERT INTO meeting_typed_notes (id,meeting_id,t,text,created_at) VALUES ('n1','s1',65,'Ask about the budget','2026-09-30T09:01:05Z');
INSERT INTO meeting_markers (id,meeting_id,t,created_at) VALUES ('k1','s1',12,'2026-09-30T09:00:12Z');
INSERT INTO meeting_gaps (id,meeting_id,t,duration,reason,created_at) VALUES ('g1','s1',100,100,'call','2026-09-30T09:01:40Z');
INSERT INTO meeting_consent (meeting_id,announced_at,region,language,wording,created_at,strict,participants) VALUES
  ('s1','2026-09-30T09:00:00Z','DK','da','Jeg optager mødet.','2026-09-30T09:00:00Z',0,'[{"name":"Mette","agreed":true},{"name":"Jonas","agreed":true}]');
UPDATE meetings SET calendar_event_id='evt-1', calendar_source='apple', calendar_attendees='["Mette Hansen"]' WHERE id='s1';
INSERT INTO tags (name,created_at) VALUES ('Finance','2026-09-30T09:00:00Z');
INSERT INTO webhooks (id,url,secret,event_types,enabled,created_at,updated_at,name,auto_tag) VALUES
  ('w1','https://example.invalid/hook','s','["outcome.created"]',1,'2026-09-30T09:00:00Z','2026-09-30T09:00:00Z','Ledger','Finance');
SQL

"$OUT/harness" "$DB" run | tee "$OUT/run.txt"
grep -q "^ALL OK$" "$OUT/run.txt"

# The corrected word went to the vocabulary ("true" asked for it even though the preference is not set).
sqlite3 "$DB" "SELECT term FROM dictionary ORDER BY term;" | tee "$OUT/dictionary.txt"
grep -qi "bergmann" "$OUT/dictionary.txt"
echo "OK"
