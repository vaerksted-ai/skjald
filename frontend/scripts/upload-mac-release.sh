#!/usr/bin/env bash
# Uploads a notarized Mac DMG to the R2 bucket behind downloads.skjald.vaerksted.ai.
#
#   frontend/scripts/upload-mac-release.sh <path-to.dmg> <version>
#
# Uploads three objects: Skjald-<version>.dmg (cached for a year), Skjald-latest.dmg (no-cache) and
# Skjald-<version>.dmg.sha256. Credentials come from the login keychain (service "skjald-r2", accounts
# access-key-id, secret-access-key, endpoint), never from the environment or the command line history.
# Uses curl's built-in AWS signing (curl 7.75+), so the aws CLI is not needed.
set -euo pipefail

DMG="${1:?usage: upload-mac-release.sh <path-to.dmg> <version>}"
VERSION="${2:?usage: upload-mac-release.sh <path-to.dmg> <version>}"
BUCKET="skjald-downloads"
[ -f "$DMG" ] || { echo "no such file: $DMG" >&2; exit 1; }

kc() { security find-generic-password -s skjald-r2 -a "$1" -w; }
AK="$(kc access-key-id)"; SK="$(kc secret-access-key)"; EP="$(kc endpoint)"

# Refuse anything that is not signed and notarized: Gatekeeper would flag it for every visitor.
spctl -a -vv -t open --context context:primary-signature "$DMG" 2>&1 | grep -q "Notarized Developer ID" \
  || { echo "refusing: $DMG is not a notarized Developer ID disk image" >&2; exit 1; }

put() { # put <local file> <key> <cache-control> <content-type>
  curl --fail --silent --show-error --aws-sigv4 "aws:amz:auto:s3" --user "$AK:$SK" \
    -H "Cache-Control: $3" -H "Content-Type: $4" -T "$1" "$EP/$BUCKET/$2"
  echo "uploaded $2"
}

SHA="$(mktemp)"; trap 'rm -f "$SHA"' EXIT
echo "$(shasum -a 256 "$DMG" | awk '{print $1}')  Skjald-$VERSION.dmg" > "$SHA"

put "$DMG" "Skjald-$VERSION.dmg" "public, max-age=31536000, immutable" "application/x-apple-diskimage"
put "$SHA" "Skjald-$VERSION.dmg.sha256" "public, max-age=31536000, immutable" "text/plain"
put "$DMG" "Skjald-latest.dmg" "no-cache" "application/x-apple-diskimage"
