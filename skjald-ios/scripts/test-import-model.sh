#!/usr/bin/env bash
# Runs the Import sheet's model-choice rules (Sources/Features/Import/ImportModelChoice.swift).
# Host (Mac) only; needs no Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/Import/ImportModelChoice.swift" "$HERE/Tests/ImportModel/main.swift" -o "$OUT/import-model-tests"
"$OUT/import-model-tests"
