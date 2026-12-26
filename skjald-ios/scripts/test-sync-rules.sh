#!/usr/bin/env bash
# Runs the sync rules (Sources/Features/Sync/SyncRules.swift, RecoveryCodeInput.swift) and the Home row's FROM tag
# (Features/Home/Timeline.swift): state to copy, the enable flow, the recovery code feedback against the core's
# known-answer code, tag and label rules, debounce, recording guard and backoff. Host (Mac) only.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

cp "$HERE/Tests/Sync/rules-main.swift" "$OUT/main.swift"
swiftc -swift-version 5 \
  "$HERE/Sources/Features/Sync/SyncRules.swift" "$HERE/Sources/Features/Sync/RecoveryCodeInput.swift" \
  "$HERE/Sources/Features/Home/Timeline.swift" "$HERE/Sources/Features/CloudUpload/CloudWaitCopy.swift" "$OUT/main.swift" -o "$OUT/sync-rules-tests"
"$OUT/sync-rules-tests"
