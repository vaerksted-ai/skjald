#!/usr/bin/env bash
# Runs the automated cases of docs/GUARDRAIL_TEST_SET.md and prints one PASS or FAIL per case group.
# A line only passes when the command exits 0 AND its output shows at least one test that ran and passed,
# so a wrong test filter (zero tests run) fails instead of printing PASS.
# The recorded cases (R1 to R8) need a real device and a person; this script does not touch them.
#
#   scripts/test-guardrails.sh
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0

CARGO_RAN='test result: ok\. [1-9][0-9]* passed'

# run NAME RAN_PATTERN COMMAND...
run() {
  local name="$1" ran="$2"; shift 2
  if ! "$@" >/tmp/guardrail.log 2>&1; then
    echo "FAIL  $name (see /tmp/guardrail.log)"; tail -20 /tmp/guardrail.log; fail=1
  elif ! grep -Eq "$ran" /tmp/guardrail.log; then
    echo "FAIL  $name (command succeeded but ran 0 tests, check the test filter)"; tail -20 /tmp/guardrail.log; fail=1
  else
    echo "PASS  $name"
  fi
}

run "A1-A4 text filter (skjald-core)"        "$CARGO_RAN"  cargo test -p skjald-core --lib whisper::text
run "A5 import hint (skjald-core)"           "$CARGO_RAN"  cargo test -p skjald-core --lib --features whisper whisper::service
run "A6 two meetings (skjald-core)"          "$CARGO_RAN"  cargo test -p skjald-core --lib outcome::pipeline_tests::two_meetings_in_a_row_do_not_mix_in_the_model_input
run "A7 written times (skjald-core)"         "$CARGO_RAN"  cargo test -p skjald-core --lib llm::traceable
run "A1-A4, A7 Cloud filters and times"      "Tests +[1-9][0-9]* passed" bash -c 'cd cloud && npx vitest run test/clean.test.ts'
run "A8 Draft or Reviewed mark (skjald-core)" "$CARGO_RAN" cargo test -p skjald-core --lib professional

echo "Recorded cases R1 to R8: NOT RUN by this script."
exit $fail
