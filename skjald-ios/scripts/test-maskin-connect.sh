#!/usr/bin/env bash
# Runs the pure rules of "Connect with Maskin" on the Mac (PKCE, the sign-in URL, the callback checks).
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -o "$OUT/t" "$HERE/Sources/Features/Settings/MaskinConnectRules.swift" "$HERE/Tests/MaskinConnect/main.swift"
"$OUT/t"
