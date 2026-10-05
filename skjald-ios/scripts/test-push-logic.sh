#!/usr/bin/env bash
# Runs the push registration's pure logic (Sources/Features/CloudUpload/PushLogic.swift): the token as
# hex, the APNs environment from a provisioning profile, the job id in a push. Host (Mac) only; needs
# no Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/CloudUpload/PushLogic.swift" "$HERE/Tests/PushLogicTests.swift" -o "$OUT/push-logic-tests"
"$OUT/push-logic-tests"
