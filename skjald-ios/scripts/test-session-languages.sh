#!/usr/bin/env bash
# Runs the "Transcribe again" language order and starting language (Sources/Features/Session/SessionLanguages.swift).
# Host (Mac) only; needs no Rust and no Xcode project.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -swift-version 5 "$HERE/Sources/Features/Session/SessionLanguages.swift" "$HERE/Tests/SessionLanguages/main.swift" -o "$OUT/session-languages-tests"
"$OUT/session-languages-tests"
