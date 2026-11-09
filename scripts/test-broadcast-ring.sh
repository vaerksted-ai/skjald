#!/usr/bin/env bash
# Checks the iOS broadcast hand-off format across languages on the Mac: the Swift writer the
# extension uses (frontend/src-tauri/gen/apple/SkjaldBroadcast/BroadcastRingWriter.swift) writes a
# ring, and the Rust reader the app uses (skjald-core/src/recording/broadcast_ring.rs) reads it
# back. Needs no device, no ReplayKit and no App Group. See docs/IOS_SYSTEM_AUDIO.md.
#
#   scripts/test-broadcast-ring.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
WRITER="$ROOT/frontend/src-tauri/gen/apple/SkjaldBroadcast/BroadcastRingWriter.swift"

cat > "$OUT/main.swift" <<'EOF'
import Foundation
// main.swift: args = ring path.
let path = CommandLine.arguments[1]
// A small capacity so the ramp below does not wrap: 1000 samples into 4096.
guard let w = BroadcastRingWriter(url: URL(fileURLWithPath: path), capacity: 4096, session: 4242) else {
  FileHandle.standardError.write(Data("cannot create ring\n".utf8)); exit(1)
}
let ramp = (0..<1000).map { Int16($0) }
ramp.withUnsafeBufferPointer { w.append($0, nowMs: UInt64(Date().timeIntervalSince1970 * 1000)) }
precondition(!w.stopRequested)
EOF

swiftc -O -o "$OUT/writer" "$WRITER" "$OUT/main.swift"
"$OUT/writer" "$OUT/ring.pcm"

cd "$ROOT"
SKJALD_BROADCAST_RING="$OUT/ring.pcm" cargo test -p skjald-core --lib broadcast_ring::tests::reads_what_the_swift_writer_wrote -- --ignored --nocapture
echo "ok: the Rust reader reads the Swift writer's ring"
