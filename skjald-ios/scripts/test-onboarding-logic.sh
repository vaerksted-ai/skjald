#!/usr/bin/env bash
# Compiles the first-run rules and copy (Foundation only) with their checks and runs them on the
# host. No Xcode project or device needed.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -o "$OUT/onboarding-logic" \
  "$HERE/Sources/Features/Onboarding/OnboardingLogic.swift" \
  "$HERE/Sources/Features/ModelDownload/ModelDownloadRules.swift" \
  "$HERE/Tests/OnboardingLogic/main.swift"
"$OUT/onboarding-logic"
