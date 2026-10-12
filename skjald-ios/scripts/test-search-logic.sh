#!/usr/bin/env bash
# Runs Home search's pure rules (Sources/Features/Home/SearchRules.swift): filter chips, date bounds,
# which sessions a filter admits and the matched word. Host (Mac) only; needs no Rust or Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/Home/SearchRules.swift" "$HERE/Tests/SearchRulesTests.swift" -o "$OUT/search-rules-tests"
"$OUT/search-rules-tests"
