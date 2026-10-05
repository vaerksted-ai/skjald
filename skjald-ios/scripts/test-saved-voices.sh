#!/usr/bin/env bash
# Runs the rules for which saved people the naming dialog offers (Sources/Features/Session/SavedVoices.swift).
# Host (Mac) only; needs no Rust and no Xcode project.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -swift-version 5 "$HERE/Sources/Features/Session/SavedVoices.swift" "$HERE/Tests/SavedVoices/main.swift" -o "$OUT/saved-voices-tests"
"$OUT/saved-voices-tests"
