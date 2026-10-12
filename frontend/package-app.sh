#!/bin/bash

# Exit on error
set -e

echo "Cleaning up previous builds..."
rm -rf .next
rm -rf out
rm -rf src-tauri/target/release

echo "Installing dependencies..."
pnpm install

echo "Building Next.js app..."
pnpm build

# The Tauri build declares binaries/llama-helper as an externalBin and fails without it,
# so the sidecar has to be built and installed before `tauri build` runs.
SCRIPT_DIR="$( cd "$( dirname "${BASH_SOURCE[0]}" )" && pwd )"
"$SCRIPT_DIR/scripts/build-llama-helper.sh" release

echo "Building Tauri app..."
# The Skjald Cloud address is compiled into the core (skjald-core DEFAULT_SERVICE_URL, read with option_env!).
# A build without it has no address: "Email me a code" then fails before any request leaves the machine.
# SKJALD_CLOUD_URL=<https address> in the environment points a build elsewhere; SKJALD_CLOUD_URL= (empty) builds with none.
export SKJALD_CLOUD_URL="${SKJALD_CLOUD_URL-https://cloud.skjald.app}"
echo "SKJALD_CLOUD_URL=${SKJALD_CLOUD_URL:-<not set: Email me a code will fail>}"
# One ONNX Runtime for ort and sherpa-onnx (macOS and Linux); see scripts/stage-desktop-onnx.sh
if [ "$(uname -s)" != "Windows_NT" ]; then eval "$(./scripts/stage-desktop-onnx.sh | tail -2)"; fi
pnpm tauri build

echo "App packaging complete! Check src-tauri/target/release/bundle for the packaged app."