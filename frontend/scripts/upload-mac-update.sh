#!/usr/bin/env bash
# Publishes the auto-update for a Mac build: the signed updater archive and the manifest the app reads
# (https://downloads.vaerksted.ai/updates/latest.json, the endpoint in tauri.conf.json).
#
#   frontend/scripts/upload-mac-update.sh <skjald.app.tar.gz> <version> <darwin-x86_64|darwin-aarch64> ["release notes"]
#
# The archive's .sig sits next to it (the Tauri build writes it when TAURI_SIGNING_PRIVATE_KEY is set). The manifest
# lists every architecture published so far: this reads the current latest.json and replaces only this platform.
# Credentials come from the keychain (service "skjald-r2"), as in upload-mac-release.sh.
set -euo pipefail

ARCHIVE="${1:?usage: upload-mac-update.sh <skjald.app.tar.gz> <version> <platform> [notes]}"
VERSION="${2:?}"; PLATFORM="${3:?}"; NOTES="${4:-Skjald $VERSION}"
SIG_FILE="$ARCHIVE.sig"
[ -f "$ARCHIVE" ] && [ -f "$SIG_FILE" ] || { echo "need $ARCHIVE and $SIG_FILE" >&2; exit 1; }
BUCKET="skjald-downloads"; BASE="https://downloads.vaerksted.ai"

kc() { security find-generic-password -s skjald-r2 -a "$1" -w; }
AK="$(kc access-key-id)"; SK="$(kc secret-access-key)"; EP="$(kc endpoint)"
put() { curl --fail --silent --show-error --aws-sigv4 "aws:amz:auto:s3" --user "$AK:$SK" -H "Cache-Control: $3" -H "Content-Type: $4" -T "$1" "$EP/$BUCKET/$2"; echo "uploaded $2"; }

KEY="updates/$VERSION/skjald-$PLATFORM.app.tar.gz"
put "$ARCHIVE" "$KEY" "public, max-age=31536000, immutable" "application/gzip"

NEW="$(mktemp)"; trap 'rm -f "$NEW"' EXIT
python3 - "$BASE/updates/latest.json" "$VERSION" "$PLATFORM" "$BASE/$KEY" "$SIG_FILE" "$NOTES" > "$NEW" <<'PY'
import json, sys, urllib.request, datetime
url, version, platform, archive_url, sig_file, notes = sys.argv[1:7]
try:
    current = json.load(urllib.request.urlopen(url, timeout=20))
except Exception:
    current = {}
platforms = current.get("platforms", {}) if current.get("version") == version else {}
platforms[platform] = {"signature": open(sig_file).read().strip(), "url": archive_url}
print(json.dumps({"version": version, "notes": notes, "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"), "platforms": platforms}, indent=2))
PY
put "$NEW" "updates/latest.json" "no-cache" "application/json"
