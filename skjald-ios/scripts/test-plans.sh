#!/usr/bin/env bash
# Runs the Skjald Cloud plan rules (Sources/Features/Plans/PlanLogic.swift): plan from entitlements, purchase
# outcomes, the account token, conflicts and the paywall's wording. Host (Mac) only; needs no Rust, no StoreKit
# and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/Plans/PlanLogic.swift" "$HERE/Sources/Features/Plans/PlanConfig.swift" "$HERE/Tests/Plans/main.swift" -o "$OUT/plans-tests"
SKJALD_IOS_DIR="$HERE" "$OUT/plans-tests"
