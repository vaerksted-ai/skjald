#!/usr/bin/env bash
# Runs the duplicate rule for calendar events (Sources/Features/Calendars/EventMerger.swift, a port of
# the web's mergeDuplicateEvents) on the Mac. Foundation only: needs no Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

cp "$HERE/Tests/EventMerger/main.swift" "$OUT/main.swift"
swiftc -swift-version 5 "$HERE/Sources/Features/Home/Timeline.swift" "$HERE/Sources/Features/CloudUpload/CloudWaitCopy.swift" "$HERE/Sources/Features/Calendars/EventMerger.swift" "$OUT/main.swift" -o "$OUT/event-merger-tests"
"$OUT/event-merger-tests"
