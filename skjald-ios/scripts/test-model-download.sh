#!/usr/bin/env bash
# The download rules, then BackgroundModelDownloader against a local server (Tests/BackgroundModelDownload/rangeserver.py,
# which does HTTP Range, If-Range and ETag like the real model hosts): whole file, 404, cancel, no space, waiting for
# Wi-Fi, stop and continue from the same byte (range_resume), a file that changed meanwhile (range_changed), a server that
# ignores or rejects the Range request (range_ignored, range_403, range_416), a dropped connection (drop) and resume data
# that survives the process (xproc_a, then xproc_b in a new one). Needs python3 and the Swift toolchain.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'kill "${SERVER:-0}" 2>/dev/null || true; rm -rf "$WORK"' EXIT
FAILED=0
mkdir -p "$WORK/www" "$WORK/out" "$WORK/build"
python3 -c "import os; open('$WORK/www/big.bin','wb').write(b'GGUF' + os.urandom(30*1024*1024))"
PORT=$((20000 + RANDOM % 20000))
(exec python3 "$HERE/Tests/BackgroundModelDownload/rangeserver.py" "$PORT" "$WORK/www" >/dev/null 2>&1) &
SERVER=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do curl -fs "http://127.0.0.1:$PORT/ctl/reset" >/dev/null 2>&1 && break; sleep 0.5; done
swiftc -swift-version 5 "$HERE/Sources/Features/ModelDownload/ModelDownloadRules.swift" \
  "$HERE/Tests/ModelDownloadRules/main.swift" -o "$WORK/build/rules"
"$WORK/build/rules"
swiftc -swift-version 5 "$HERE/Sources/Features/ModelDownload/ModelDownloadRules.swift" "$HERE/Tests/BackgroundModelDownload/stubs.swift" "$HERE/Sources/Features/ModelDownload/BackgroundModelDownloader.swift" \
  "$HERE/Tests/BackgroundModelDownload/main.swift" -o "$WORK/build/test"
# MODES="range_changed drop" runs just those.
for mode in ${MODES:-ok 404 cancel nospace wifi resume range_resume range_changed range_ignored range_403 range_416 drop xproc_a xproc_b}; do
  perl -e 'alarm 40; exec @ARGV' "$WORK/build/test" "$PORT" "$WORK/out" "$mode" || { echo "$mode: FAILED (exit $?)"; FAILED=1; }
done
[ "$FAILED" = 0 ] || exit 1
