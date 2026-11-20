#!/usr/bin/env bash
# Runs the Skjald Cloud plan rules (Sources/Features/Plans/PlanLogic.swift, MeetingLedger.swift, PlanCopy.swift): plan
# from entitlements, purchase outcomes, the account token, conflicts, the paywall's wording, and the free-meeting and
# entry-plan meeting counter and gate. Host (Mac) only; needs no Rust, no StoreKit
# and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$HERE/Sources/Features/Plans/PlanLogic.swift" "$HERE/Sources/Features/Plans/PlanConfig.swift" "$HERE/Sources/Features/Plans/MeetingLedger.swift" "$HERE/Sources/Features/Plans/PlanCopy.swift" "$HERE/Tests/Plans/main.swift" -o "$OUT/plans-tests"
SKJALD_IOS_DIR="$HERE" "$OUT/plans-tests"
