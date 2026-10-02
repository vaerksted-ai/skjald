#!/bin/bash
# Run the app with Skjald Cloud switched on, for internal testing (docs/CLOUD_INTERNAL_TESTING.md).
#
#   ./dev-cloud.sh                                 # service on this Mac, http://localhost:8787
#   SKJALD_CLOUD_URL=https://cloud.example.com ./dev-cloud.sh
#
# Three build-time variables, all read when the app is compiled and bundled:
#   NEXT_PUBLIC_SKJALD_CLOUD=1      shows the Skjald Cloud settings (otherwise hidden)
#   NEXT_PUBLIC_SKJALD_CLOUD_DEV=1  adds the "Developer: test service" panel to them
#   SKJALD_CLOUD_URL                where the app registers and uploads (https://, or http://localhost)
# A release build takes the same variables: NEXT_PUBLIC_SKJALD_CLOUD=1 SKJALD_CLOUD_URL=... ./build-gpu.sh
set -e
cd "$(dirname "$0")"
export NEXT_PUBLIC_SKJALD_CLOUD=1
export NEXT_PUBLIC_SKJALD_CLOUD_DEV=1
export SKJALD_CLOUD_URL="${SKJALD_CLOUD_URL:-http://localhost:8787}"
echo "Skjald Cloud on, service: $SKJALD_CLOUD_URL"
exec ./dev-gpu.sh "$@"
