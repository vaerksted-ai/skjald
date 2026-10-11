#!/usr/bin/env bash
# Runs Ask's pure rules (Sources/Features/Ask/AskRules.swift): suggestions, the cited-line quote and the
# disclosure line. Host (Mac) only; needs no Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/Ask/AskRules.swift" "$HERE/Tests/AskRulesTests.swift" -o "$OUT/ask-rules-tests"
"$OUT/ask-rules-tests"
