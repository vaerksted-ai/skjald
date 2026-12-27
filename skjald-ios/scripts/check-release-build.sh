#!/usr/bin/env bash
# Pre-archive checks for an iPhone release build, then the on-device checks to run from TestFlight.
# Run on the release Mac from a clean checkout of main, BEFORE archiving:
#   BUILD=<yyMMddHHmm> bash skjald-ios/scripts/check-release-build.sh [expected-version]
# BUILD is the build number you will pass to xcodebuild as CURRENT_PROJECT_VERSION (a UTC timestamp, always higher
# than the last upload; the last one was 2612031120 on 3 Dec 2026). Expected version defaults to 1.1.
# Run it a second time after archiving, with ARCHIVE=<path>/Skjald.xcarchive, to check what is inside the archive.
# Exit 0 only if every static check passes. The device checks at the end are for a person; they cannot be scripted.
set -uo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
WANT="${1:-1.1}"
LAST_BUILD="${LAST_BUILD:-2612031120}"
FAILS=0
ok()   { echo "  ok    $*"; }
bad()  { echo "  FAIL  $*"; FAILS=$((FAILS + 1)); }
warn() { echo "  warn  $*"; }

echo "Static checks (version $WANT)"

# 1. The version is typed in four places and they must all match (release routine, "bump all four").
count_ver() { grep -cE "$1: *\"?$WANT\"?\s*$" "$2" || true; }
n=$(count_ver 'MARKETING_VERSION' "$HERE/project.yml")
[ "$n" = 2 ] && ok "project.yml: MARKETING_VERSION is $WANT for the app and the Live Activity" \
             || bad "project.yml: expected 2 lines MARKETING_VERSION $WANT, found $n"
n=$(count_ver 'CFBundleShortVersionString' "$HERE/watch.yml")
[ "$n" = 2 ] && ok "watch.yml: CFBundleShortVersionString is $WANT for the Watch app and the complication" \
             || bad "watch.yml: expected 2 lines CFBundleShortVersionString $WANT, found $n"

# 2. The build number must be new and higher than the last upload, or App Store Connect refuses it.
if [[ "${BUILD:-}" =~ ^[0-9]{10}$ ]] && [ "$BUILD" -gt "$LAST_BUILD" ]; then
  ok "BUILD $BUILD is a 10-digit number above the last upload ($LAST_BUILD)"
else
  bad "set BUILD=<yyMMddHHmm> above $LAST_BUILD (got '${BUILD:-unset}'); pass the same value as CURRENT_PROJECT_VERSION"
fi

# 3. Switches that must be off in 1.1 (plans cannot be bought: Apple products 3005 to 3008 had no metadata on 27 Dec).
grep -qE 'static let sheetSellsPlans = false' "$HERE/Sources/Features/Plans/PlanConfig.swift" \
  && ok "PlanConfig.sheetSellsPlans is false (no plan sheet, no See plans)" || bad "PlanConfig.sheetSellsPlans is not false: plans would be on sale with no Apple product metadata"
grep -qE 'static let cloudPlansForSale = false' "$HERE/Sources/Features/Plans/PlanConfig.swift" \
  && ok "PlanConfig.cloudPlansForSale is false" || bad "PlanConfig.cloudPlansForSale is not false"
grep -qE 'static let trialCardOn = false' "$HERE/Sources/Features/Plans/PlanConfig.swift" \
  && ok "PlanConfig.trialCardOn is false" || bad "PlanConfig.trialCardOn is not false (PR 436)"

# 4. The CC BY-NC Danish model must never be inside a public build.
[ "${SKJALD_BUNDLE_HVISKE:-NO}" = YES ] \
  && bad "SKJALD_BUNDLE_HVISKE=YES in this shell: that bundles CC BY-NC weights. Unset it." \
  || ok "SKJALD_BUNDLE_HVISKE is not YES"

# 5. The tree is the commit you mean to ship.
if git -C "$HERE" rev-parse --git-dir >/dev/null 2>&1; then
  [ -z "$(git -C "$HERE" status --porcelain)" ] && ok "working tree is clean" || bad "working tree has uncommitted changes"
  git -C "$HERE" fetch -q origin main 2>/dev/null || true
  if [ "$(git -C "$HERE" rev-parse HEAD)" = "$(git -C "$HERE" rev-parse origin/main 2>/dev/null)" ]; then
    ok "HEAD $(git -C "$HERE" rev-parse --short HEAD) is origin/main"
  else
    warn "HEAD is not origin/main: say which commit you archived on the task"
  fi
fi

# 6. Watch embed is a founder decision; just show it so nobody archives with it flipped by accident.
grep -qE 'SKJALD_EMBED_WATCH: "YES"' "$HERE/watch.yml" && ok "Watch app is embedded (SKJALD_EMBED_WATCH YES)" \
  || warn "Watch app is NOT embedded; the wrist-down decision says YES"

# 7. After archiving: the app inside the archive must carry no Danish model (CC BY-NC) and the version and build must be the intended ones.
if [ -n "${ARCHIVE:-}" ]; then
  APP="$ARCHIVE/Products/Applications/Skjald Native.app"
  if [ ! -d "$APP" ]; then bad "no app at $APP"; else
    [ -d "$APP/hviske-v5-tiny" ] && bad "the archive contains hviske-v5-tiny (CC BY-NC). Rebuild without SKJALD_BUNDLE_HVISKE." || ok "archive has no hviske-v5-tiny folder"
    if command -v plutil >/dev/null 2>&1; then
      v=$(plutil -extract CFBundleShortVersionString raw "$APP/Info.plist" 2>/dev/null); b=$(plutil -extract CFBundleVersion raw "$APP/Info.plist" 2>/dev/null)
      [ "$v" = "$WANT" ] && ok "archive version is $v" || bad "archive version is '$v', expected $WANT"
      [ "$b" = "${BUILD:-}" ] && ok "archive build is $b" || bad "archive build is '$b', expected ${BUILD:-unset}"
    fi
    [ -d "$APP/Watch/SkjaldWatch.app" ] && ok "Watch app is inside the archive" || warn "no Watch app inside the archive"
  fi
fi

echo
if [ "$FAILS" -ne 0 ]; then echo "$FAILS static check(s) failed. Do not archive."; exit 1; fi
echo "Static checks passed. Archive with the recipe in the knowledge page \"Skjald iOS: archive locally and upload to TestFlight (CLI)\","
echo "passing CURRENT_PROJECT_VERSION=$BUILD. Then run the device checks below from TestFlight and post the results on the task."

cat <<'CHECKS'

Device checks (run from the TestFlight build, record PASS or FAIL and one line each on the task)

Phones: an iPhone 13 (reports about 4 GB, so it gets the small speech model) and a 6 GB phone (above the small-model line).
Use a fresh install on each, not an update from 1.0, and then once more as an update from the App Store 1.0 on one of them.

A. First run (both phones)
  1. First run shows only "On this phone". No Cloud card, no price, no plan name anywhere.
  2. Models page: the iPhone 13 default is the small model, with the plain memory warning on the large one. The 6 GB phone shows its own default.
  3. Home shows no card offering a Cloud trial (PR 436).
B. Recording (both phones)
  4. Record 10 minutes of two people talking, phone on the table. Live words appear.
  5. Lock the screen mid-take (side button). Wait 2 minutes, unlock: the take is still running and the live words did not stop.
  6. Stop. The write-up finishes. Switch to another app during the write-up: a banner says it is waiting, and it finishes when you return.
  7. Kill the app mid-take, reopen: the take and the live transcript so far are kept.
C. No meeting limit (one phone)
  8. Record, stop and write up 4 short meetings in a row. The 4th starts normally. No meeting counter, no gate, no upgrade prompt.
D. Danish (one phone, a native Danish speaker scores it)
  9. Record 5 minutes of Danish. The transcript reads as Danish, and the summary and to-dos are in Danish. Score 1 to 5 and note which model ran.
 10. Add a saved word, record a sentence with it: the write-up spells it as saved.
E. Plans are really off (both phones)
 11. Settings > Account has no "See plans", no buy button, no dead end. Webhooks and Maskin connect: if they ask for a Cloud plan, the text must not point to a plan screen that does not exist. Write down what is shown.
 12. Send by Mail and as a PDF both work. A failed send (airplane mode) shows a plain line, not raw error text.
F. Watch (the phone with a paired Watch)
 13. Start from the Watch, wrist down, 30 minutes: the take arrives on the phone complete. (The wrist-down test is still open from the 1.0 work.)
G. Before you submit
 14. Settings > Diagnostics: no crash or error lines from the session.
 15. Build number in Settings > About equals BUILD, and the version reads 1.1.
CHECKS
