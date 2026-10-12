#!/usr/bin/env bash
# Runs the words and rules for a take waiting for Skjald Cloud (Sources/Features/CloudUpload/CloudWaitCopy.swift) and
# how Home's meta line shows it (Timeline.swift). Host (Mac) only; needs no Rust and no Xcode project.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -swift-version 5 "$HERE/Sources/Features/CloudUpload/CloudWaitCopy.swift" "$HERE/Sources/Features/Home/Timeline.swift" \
    "$HERE/Tests/CloudWaiting/main.swift" -o "$OUT/cloud-waiting-tests"
"$OUT/cloud-waiting-tests"
