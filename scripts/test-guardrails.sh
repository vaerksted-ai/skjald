#!/usr/bin/env bash
# Runs the automated cases of docs/GUARDRAIL_TEST_SET.md and prints one PASS or FAIL per case group.
# The recorded cases (R1 to R8) need a real device and a person; this script does not touch them.
#
#   scripts/test-guardrails.sh
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0

run() {
  local name="$1"; shift
  if "$@" >/tmp/guardrail.log 2>&1; then echo "PASS  $name"; else echo "FAIL  $name (see /tmp/guardrail.log)"; tail -20 /tmp/guardrail.log; fail=1; fi
}

run "A1-A4 text filter (skjald-core)"       cargo test -p skjald-core --lib whisper::text
run "A5 import hint (skjald-core)"           cargo test -p skjald-core --lib --features whisper whisper::service
run "A6 two meetings (skjald-core)"          cargo test -p skjald-core --lib outcome::tests::two_meetings_in_a_row
run "A7 written times (skjald-core)"         cargo test -p skjald-core --lib llm::traceable
run "A1-A4, A7 Cloud filters and times"      bash -c 'cd cloud && npx vitest run test/clean.test.ts'
run "A8 Draft or Reviewed mark (skjald-core)" cargo test -p skjald-core --lib professional

echo "Recorded cases R1 to R8: NOT RUN by this script."
exit $fail
