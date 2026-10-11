#!/usr/bin/env bash
# The download rules, then BackgroundModelDownloader against a local server: whole file, 404, cancel, no space, waiting for
# Wi-Fi, stop and continue. Needs python3 and the Swift toolchain.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'kill "${SERVER:-0}" 2>/dev/null || true; rm -rf "$WORK"' EXIT
mkdir -p "$WORK/www" "$WORK/out" "$WORK/build"
python3 -c "import os; open('$WORK/www/big.bin','wb').write(b'GGUF' + os.urandom(30*1024*1024))"
PORT=$((20000 + RANDOM % 20000))
(cd "$WORK/www" && exec python3 -m http.server "$PORT" >/dev/null 2>&1) &
SERVER=$!
sleep 1
swiftc -swift-version 5 "$HERE/Sources/Features/ModelDownload/ModelDownloadRules.swift" \
  "$HERE/Tests/ModelDownloadRules/main.swift" -o "$WORK/build/rules"
"$WORK/build/rules"
swiftc -swift-version 5 "$HERE/Sources/Features/ModelDownload/ModelDownloadRules.swift" "$HERE/Tests/BackgroundModelDownload/stubs.swift" "$HERE/Sources/Features/ModelDownload/BackgroundModelDownloader.swift" \
  "$HERE/Tests/BackgroundModelDownload/main.swift" -o "$WORK/build/test"
for mode in ok 404 cancel nospace wifi resume; do
  perl -e 'alarm 60; exec @ARGV' "$WORK/build/test" "$PORT" "$WORK/out" "$mode"
done
