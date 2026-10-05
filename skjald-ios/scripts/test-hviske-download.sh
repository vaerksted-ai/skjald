#!/usr/bin/env bash
# Runs the Danish model download's pure logic (Sources/Features/Settings/HviskeDownloadLogic.swift): which
# progress events count, what each outcome tells the person, when the button is live. Host (Mac) only; needs no
# Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/Settings/HviskeDownloadLogic.swift" "$HERE/Tests/HviskeDownloadTests.swift" -o "$OUT/hviske-download-tests"
"$OUT/hviske-download-tests"
