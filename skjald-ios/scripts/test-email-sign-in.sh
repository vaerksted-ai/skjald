#!/usr/bin/env bash
# Runs the email sign-in rules (Sources/Features/CloudAccount/EmailSignInLogic.swift): the address check, the
# code field, how a failure is worded. Host (Mac) only; needs no Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/CloudAccount/EmailSignInLogic.swift" "$HERE/Tests/CloudAccount/main.swift" -o "$OUT/email-sign-in-tests"
"$OUT/email-sign-in-tests"
