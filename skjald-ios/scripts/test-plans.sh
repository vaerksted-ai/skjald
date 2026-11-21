#!/usr/bin/env bash
# Runs the Skjald Cloud plan rules (Sources/Features/Plans/PlanLogic.swift, MeetingLedger.swift, PlanCopy.swift): plan
# from entitlements, purchase outcomes, the account token, conflicts, the paywall's wording, and the free-meeting and
# entry-plan meeting counter and gate. Host (Mac) only; needs no Rust, no StoreKit
# and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

PLANS="$HERE/Sources/Features/Plans"
swiftc -swift-version 5 "$PLANS/PlanLogic.swift" "$PLANS/PlanConfig.swift" "$PLANS/MeetingLedger.swift" "$PLANS/PlanCopy.swift" "$HERE/Tests/Plans/main.swift" -o "$OUT/plans-tests"
# A few checks read the card wording in the host's own language (the app picks the phone's), so the host's language is pinned to
# English: a Danish or Swedish Mac would otherwise fail them.
SKJALD_IOS_DIR="$HERE" LC_ALL=en_US.UTF-8 LANGUAGE=en "$OUT/plans-tests" -AppleLanguages "(en)"

# The plan card's allowance line and its VoiceOver text, in all three languages.
swiftc -swift-version 5 "$PLANS/PlanLogic.swift" "$PLANS/PlanConfig.swift" "$PLANS/MeetingLedger.swift" "$PLANS/PlanCopy.swift" "$HERE/Tests/PlanAllowance/main.swift" -o "$OUT/allowance-tests"
"$OUT/allowance-tests"
