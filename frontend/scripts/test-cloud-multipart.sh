#!/bin/bash
# Builds the Skjald Cloud multipart body with the iOS uploader's own builder
# (CloudMultipartBody.swift, compiled for macOS) and checks it byte for byte
# against an independently built expectation. With CLOUD_URL and CLOUD_TOKEN set it also POSTs
# the body file with curl to a running cloud service, which must answer 202 {jobId}.
#   frontend/scripts/test-cloud-multipart.sh
#   CLOUD_URL=http://127.0.0.1:8787 CLOUD_TOKEN=... frontend/scripts/test-cloud-multipart.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/../src-tauri/plugins/tauri-plugin-recording-session/ios/Sources/CloudMultipartBody.swift"
W="$(mktemp -d)"; trap 'rm -rf "$W"' EXIT

cat > "$W/main.swift" <<'SW'
import Foundation
let a = CommandLine.arguments
let n = try CloudMultipartBody.build(boundary: a[1], metadataJSON: a[2], audioURL: URL(fileURLWithPath: a[3]), bodyURL: URL(fileURLWithPath: a[4]))
print(n)
SW
swiftc -O -o "$W/build" "$SRC" "$W/main.swift"

# 3.5 MB of audio-like bytes: spans several 1 MiB read chunks and contains CRLF and boundary-ish bytes.
head -c 3600000 /dev/urandom > "$W/audio.m4a"
printf '\r\n--b\r\n' >> "$W/audio.m4a"
META='{"language":"auto","vocabulary":["Skjald","Æblegrød"],"markersMs":[1000,2000],"source":"iphone"}'
B="skjald-test-boundary"
LEN=$("$W/build" "$B" "$META" "$W/audio.m4a" "$W/body")

python3 - "$W" "$B" "$META" <<'PY'
import sys
w,b,meta=sys.argv[1:4]
audio=open(w+"/audio.m4a","rb").read()
exp=(f'--{b}\r\nContent-Disposition: form-data; name="metadata"\r\nContent-Type: application/json\r\n\r\n{meta}\r\n'
     f'--{b}\r\nContent-Disposition: form-data; name="audio"; filename="audio"\r\nContent-Type: application/octet-stream\r\n\r\n').encode()+audio+f'\r\n--{b}--\r\n'.encode()
got=open(w+"/body","rb").read()
assert got==exp, "body differs from the expected bytes"
print("body matches the expected bytes:", len(got))
PY
[ "$LEN" = "$(stat -f %z "$W/body")" ] && echo "returned length == file size == $LEN"

if [ -n "${CLOUD_URL:-}" ]; then
  echo "POST $CLOUD_URL/v1/jobs"
  curl -sS -o "$W/resp" -w "HTTP %{http_code}\n" -X POST "$CLOUD_URL/v1/jobs" \
    -H "Authorization: Bearer ${CLOUD_TOKEN:?}" \
    -H "Content-Type: multipart/form-data; boundary=$B" \
    -H "Content-Length: $LEN" --data-binary @"$W/body"
  cat "$W/resp"; echo
fi
