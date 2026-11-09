#!/usr/bin/env bash
# Checks the iOS broadcast hand-off format across languages on the Mac: the Swift writer the
# extension uses (frontend/src-tauri/gen/apple/SkjaldBroadcast/BroadcastRingWriter.swift) writes a
# ring, and the Rust reader the app uses (skjald-core/src/recording/broadcast_ring.rs) reads it
# back. It also covers the capture gate: the extension must write nothing unless the app's gate
# file is open and fresh. Needs no device, no ReplayKit and no App Group. See
# docs/IOS_SYSTEM_AUDIO.md.
#
#   scripts/test-broadcast-ring.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
WRITER="$ROOT/frontend/src-tauri/gen/apple/SkjaldBroadcast/BroadcastRingWriter.swift"
RING="$OUT/ring.pcm"
GATE="$OUT/broadcast-recording.gate"

cat > "$OUT/main.swift" <<'EOF2'
import Foundation
// args: ring path, gate path. Writes a 1000 sample ramp, as the extension would on a buffer.
let ring = CommandLine.arguments[1]
let gate = CommandLine.arguments[2]
precondition(URL(fileURLWithPath: gate).lastPathComponent == BroadcastCaptureGate.fileName)
// A small capacity so the ramp below does not wrap: 1000 samples into 4096.
guard let w = BroadcastRingWriter(url: URL(fileURLWithPath: ring), gate: URL(fileURLWithPath: gate), capacity: 4096, session: 4242) else {
  FileHandle.standardError.write(Data("cannot create ring\n".utf8)); exit(1)
}
let ramp = (0..<1000).map { Int16($0) }
let wrote = ramp.withUnsafeBufferPointer { w.append($0, nowMs: UInt64(Date().timeIntervalSince1970 * 1000)) }
print("wrote=\(wrote)")
precondition(!w.stopRequested)
EOF2

swiftc -O -o "$OUT/writer" "$WRITER" "$OUT/main.swift"

cd "$ROOT"
cargo test -p skjald-core --lib broadcast_ring --quiet
# Runs one ignored Rust test by name and fails unless exactly it ran and passed (a filter that
# matches nothing would otherwise "pass" with 0 tests).
run_rust() {
  local name="$1"; shift
  local log; log="$(env SKJALD_BROADCAST_RING="$RING" SKJALD_BROADCAST_GATE="$GATE" "$@" \
    cargo test -p skjald-core --lib --quiet -- --ignored --nocapture "broadcast_ring::tests::$name" 2>&1)" \
    || { echo "$log" | tail -30; exit 1; }
  echo "$log" | grep -q "test result: ok. 1 passed" || { echo "test $name did not run exactly once"; echo "$log" | tail -10; exit 1; }
}
gate() { run_rust gate_action_for_the_swift_harness SKJALD_GATE_ACTION="$1"; }
expect() { run_rust ring_matches_expectation_from_the_swift_harness SKJALD_EXPECT="$1"; }

# 1. No gate file: the extension writes nothing (a broadcast started before consent).
rm -f "$GATE"
"$OUT/writer" "$RING" "$GATE"; expect empty
# 2. A gate the app stopped refreshing (it crashed) is closed.
gate stale
"$OUT/writer" "$RING" "$GATE"; expect empty
# 3. Open gate: the ramp arrives, sample for sample.
gate open
"$OUT/writer" "$RING" "$GATE"; expect ramp
run_rust reads_what_the_swift_writer_wrote
# 4. Closed again (recording stopped): nothing.
gate close
"$OUT/writer" "$RING" "$GATE"; expect empty
echo "ok: the Rust reader reads the Swift writer's ring, and the Swift writer obeys the Rust gate"
