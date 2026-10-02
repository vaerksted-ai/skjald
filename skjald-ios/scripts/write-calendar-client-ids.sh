#!/usr/bin/env bash
# Writes the Google and Outlook OAuth client ids into the BUILT app's Info.plist (keys
# SkjaldGoogleClientId, SkjaldMicrosoftClientId), so no id is ever in source or in git.
#
# Where the ids come from is the same place the Tauri app's iOS build reads them:
#   frontend/src-tauri/ios-secrets.env   (gitignored, one per deployment / dev machine)
#       SKJALD_GOOGLE_IOS_CLIENT_ID=<id>.apps.googleusercontent.com   Google's "iOS" OAuth client type
#       SKJALD_MICROSOFT_CLIENT_ID=<application (client) id>          Entra "Mobile and desktop" app
# or from the environment of the build (which wins), or from the file named by SKJALD_IOS_SECRETS.
# With neither, the keys are left out and Settings shows Google / Outlook as "isn't available in this
# version of Skjald", as the Tauri app does.
#
# Run by the target's post-build phase (project.yml), before code signing.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
SECRETS="${SKJALD_IOS_SECRETS:-$HERE/../frontend/src-tauri/ios-secrets.env}"

# Environment first: remember what the build was started with, then let the file fill the gaps.
ENV_GOOGLE="${SKJALD_GOOGLE_IOS_CLIENT_ID:-}"
ENV_MICROSOFT="${SKJALD_MICROSOFT_CLIENT_ID:-}"
if [ -f "$SECRETS" ]; then
  set -a
  # shellcheck disable=SC1090
  source "$SECRETS"
  set +a
fi
GOOGLE="${ENV_GOOGLE:-${SKJALD_GOOGLE_IOS_CLIENT_ID:-}}"
MICROSOFT="${ENV_MICROSOFT:-${SKJALD_MICROSOFT_CLIENT_ID:-}}"

PLIST="${TARGET_BUILD_DIR:?}/${INFOPLIST_PATH:?}"
[ -f "$PLIST" ] || { echo "warning: $PLIST not found; calendar client ids not written" >&2; exit 0; }

set_key() {
  /usr/libexec/PlistBuddy -c "Delete :$1" "$PLIST" >/dev/null 2>&1 || true
  if [ -n "$2" ]; then /usr/libexec/PlistBuddy -c "Add :$1 string $2" "$PLIST"; fi
}
set_key SkjaldGoogleClientId "$GOOGLE"
set_key SkjaldMicrosoftClientId "$MICROSOFT"

# Names only, never the values.
echo "calendar client ids: google=$([ -n "$GOOGLE" ] && echo set || echo missing) microsoft=$([ -n "$MICROSOFT" ] && echo set || echo missing)"
