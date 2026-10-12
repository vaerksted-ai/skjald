#!/usr/bin/env bash
# T-08: proves the tokens folded into Design/Theme.swift kept every value of the old SessionStyle /
# RecordingTokens / ShareStyle (Tests/StyleTokens/old-*.txt are the pre-merge sources). Host (Mac) only.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 -parse-as-library "$HERE/Tests/StyleTokens/StyleTokensTests.swift" -o "$OUT/style-tokens-tests"
"$OUT/style-tokens-tests" "$HERE/Sources/Design/Theme.swift" "$HERE/Tests/StyleTokens"
