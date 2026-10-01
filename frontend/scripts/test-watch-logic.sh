#!/usr/bin/env bash
# Runs the watch's pure-logic checks (routing, consent steps, interruption policy) on the Mac. No watchOS SDK needed.
set -euo pipefail
APPLE="$(cd "$(dirname "$0")/../src-tauri/gen/apple" && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
# ReminderNotifications lives in Launcher.swift, which needs watchOS; the check only uses the
# pure rule, so a stand-in with the same static members is compiled here.
cat > "$OUT/Stand.swift" <<'SWIFT'
enum ReminderNotifications {
  static let categories = ["meeting-reminder-call", "meeting-reminder-room"]
  static func shouldShow(category: String, showReminders: Bool) -> Bool { !categories.contains(category) || showReminders }
}
SWIFT
# Keep the stand-in honest: it must match the real rule in Launcher.swift.
grep -q '!categories.contains(category) || showReminders' "$APPLE/SkjaldWatch/Launcher.swift"
grep -q 'static let categories = \["meeting-reminder-call", "meeting-reminder-room"\]' "$APPLE/SkjaldWatch/Launcher.swift"
swiftc -parse-as-library -o "$OUT/logic" "$APPLE/SkjaldWatch/Routing.swift" "$APPLE/SkjaldWatch/Consent.swift" "$APPLE/SkjaldWatch/InterruptionPolicy.swift" "$OUT/Stand.swift" "$APPLE/SkjaldWatchTests/logic.swift"
"$OUT/logic"
