#!/usr/bin/env bash
# Runs the watch's pure-logic checks on the Mac (no watchOS SDK, no Rust, no Xcode project):
#   1. the watch app's rules: routing, consent steps, interruption policy, the recording screen's
#      controls (Watch/*.swift)
#   2. the phone's rules: inbox and chunk checks, Settings > Apple Watch copy, the card tally
#   3. that the two wire vocabularies (the phone's copy and the watch's) have not drifted
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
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
grep -q '!categories.contains(category) || showReminders' "$HERE/Watch/Launcher.swift"
grep -q 'static let categories = \["meeting-reminder-call", "meeting-reminder-room"\]' "$HERE/Watch/Launcher.swift"
swiftc -parse-as-library -o "$OUT/logic" "$HERE/Watch/Routing.swift" "$HERE/Watch/Consent.swift" "$HERE/Watch/InterruptionPolicy.swift" "$HERE/Watch/RecordingRules.swift" "$HERE/WatchShared/WatchCopy.swift" "$OUT/Stand.swift" "$HERE/WatchTests/logic.swift"
"$OUT/logic"

swiftc -o "$OUT/phone" "$HERE/Sources/Features/Watch/WatchRules.swift" "$HERE/Tests/WatchRules/main.swift"
"$OUT/phone"

python3 - "$HERE" <<'PY'
import re, sys
here = sys.argv[1]
phone = open(f"{here}/Sources/Features/Watch/WatchRules.swift").read()
watch = open(f"{here}/Watch/Wire.swift").read()
keys = lambda s: set(re.findall(r'static let \w+ = "([^"]+)"', s))
missing = keys(watch) - keys(phone)
if missing:
    print("wire keys on the watch the phone does not know:", sorted(missing)); sys.exit(1)
print("wire keys: the phone knows every key the watch sends")
PY

# Every WatchCopy.t("...") on the wrist has a Danish line (the Swift checks above cover the texts that come from the rules).
python3 - "$HERE" <<'PY'
import glob, re, sys
here = sys.argv[1]
table = open(f"{here}/WatchShared/WatchCopy.swift").read()
lit = r'"((?:[^"\\]|\\.)*)"'
known = set(re.findall(r'^\s*' + lit + r'\s*:', table, re.M)) | set(re.findall(r'^\s*' + lit + r':\s*$', table, re.M))
used = set()
for path in glob.glob(f"{here}/Watch/*.swift") + glob.glob(f"{here}/WatchComplication/*.swift"):
    src = open(path).read()
    for m in re.finditer(r'WatchCopy\.t\(', src):
        depth, i = 1, m.end()
        while depth and i < len(src):
            depth += {'(': 1, ')': -1}.get(src[i], 0)
            i += 1
        used |= set(re.findall(lit, src[m.end():i - 1]))
missing = sorted(used - known)
if missing:
    print("WatchCopy.t texts with no Danish line:", missing); sys.exit(1)
print(f"watch copy: all {len(used)} texts used on the wrist have a Danish line")
PY
