#!/usr/bin/env bash
# End-to-end sync test: the REAL service (cloud/, SYNC_ENABLED=1, DEV_LOGIN=1, embedded Postgres, the same
# setup test/sync.test.ts uses) and two to four independent cores (separate SQLite files, device ids and
# key stores) talking to it through the real HTTP transport. See skjald-core/tests/sync_e2e.rs for the
# scenarios and docs/SYNC_ENGINE.md for what this does and does not prove.
#
#   scripts/test-sync-e2e.sh            # picks free ports, starts the service, runs, stops it
#   CARGO_TARGET_DIR=... scripts/test-sync-e2e.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()'; }
PORT=$(free_port); CTL_PORT=$(free_port); PGPORT=$(free_port)

LOG="${SYNC_E2E_LOG:-$(mktemp -t skjald-sync-e2e.XXXXXX)}"
cd "$ROOT/cloud"
if [ ! -d node_modules ]; then pnpm install --frozen-lockfile; fi
PORT=$PORT CTL_PORT=$CTL_PORT PGPORT=$PGPORT npx tsx scripts/sync-e2e-server.ts >"$LOG" 2>&1 &
SERVER=$!
cleanup() {
  curl -s -XPOST "http://127.0.0.1:$CTL_PORT/ctl/stop" -d '{}' >/dev/null 2>&1 || true
  sleep 1
  kill "$SERVER" >/dev/null 2>&1 || true
}
trap cleanup EXIT

echo "starting the service (log: $LOG) ..."
for _ in $(seq 1 600); do
  if grep -q '^READY' "$LOG" 2>/dev/null; then break; fi
  if ! kill -0 "$SERVER" 2>/dev/null; then echo "the service did not start:"; tail -30 "$LOG"; exit 1; fi
  sleep 1
done
grep -q '^READY' "$LOG" || { echo "the service did not start in time:"; tail -30 "$LOG"; exit 1; }
echo "service up on :$PORT (control :$CTL_PORT)"

cd "$ROOT"
SYNC_E2E_URL="http://127.0.0.1:$PORT" SYNC_E2E_CTL="http://127.0.0.1:$CTL_PORT" \
  cargo test -p skjald-core --test sync_e2e -- --nocapture --test-threads=1
