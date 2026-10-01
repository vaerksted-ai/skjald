#!/usr/bin/env bash
# Runs the background reminder planner's pure-logic checks (port of planReminders, ids, copy and
# the add/cancel ownership rules) on the Mac. No iOS SDK needed.
set -euo pipefail
PLUGIN="$(cd "$(dirname "$0")/../src-tauri/plugins/tauri-plugin-eventkit/ios/Sources" && pwd)"
TESTS="$(cd "$(dirname "$0")/../src-tauri/gen/apple/SkjaldReminderTests" && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -parse-as-library -o "$OUT/logic" "$PLUGIN/ReminderPlanner.swift" "$TESTS/logic.swift"
"$OUT/logic"
