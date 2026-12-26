#!/usr/bin/env bash
# Compiles the memory / heat / Low Power rules with a small harness and runs it on the host. No device, no Rust core.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -o "$OUT/rules" "$HERE/Sources/Features/Recording/RecordingRules.swift" "$HERE/Sources/Features/Session/RuntimeSafeguards.swift" "$HERE/Tests/RuntimeSafeguards/main.swift"
"$OUT/rules"
