#!/usr/bin/env bash
# Runs the Dynamic Type size -> text style table (Sources/Design/TypeScale.swift). Host (Mac) only.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 -parse-as-library "$HERE/Sources/Design/TypeScale.swift" "$HERE/Tests/TypeScaleTests.swift" -o "$OUT/type-scale-tests"
"$OUT/type-scale-tests"
