#!/usr/bin/env bash
# Compiles the Home list's grouping logic (Foundation only) with its checks and runs them on the Mac.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
cp "$HERE/scripts/home-timeline-tests.swift" "$OUT/main.swift"
swiftc -o "$OUT/home-timeline-tests" "$HERE/Sources/Features/Home/Timeline.swift" "$HERE/Sources/Features/CloudUpload/CloudWaitCopy.swift" "$OUT/main.swift"
"$OUT/home-timeline-tests"
