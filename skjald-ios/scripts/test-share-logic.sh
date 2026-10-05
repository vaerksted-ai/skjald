#!/usr/bin/env bash
# Runs the Send rows' pure logic (Sources/Features/Share/ShareRows.swift) against the cases the web's
# shareState.ts defines. Host (Mac) only; needs no Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/Share/ShareRows.swift" "$HERE/Tests/ShareRowsTests.swift" -o "$OUT/share-rows-tests"
"$OUT/share-rows-tests"
