#!/usr/bin/env bash
# Compiles the reminder planner (and the notification copy) with a small harness and runs it on the
# host. No device, no Rust core, no iOS SDK needed.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
swiftc -o "$OUT/reminders" "$HERE/Sources/Features/System/SystemReminderPlanner.swift" "$HERE/Tests/SystemReminders/main.swift"
"$OUT/reminders"
