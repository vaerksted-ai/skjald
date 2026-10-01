#!/usr/bin/env bash
# Compiles the recording flow's pure rules with a small harness and runs it on the host. No device,
# no Rust core needed.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -o "$OUT/rules" "$HERE/Sources/Features/Recording/RecordingRules.swift" "$HERE/Tests/RecordingRules/main.swift"
"$OUT/rules"
