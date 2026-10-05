#!/bin/bash

# Exit on error
set -e

# Add log level selector with default to INFO
LOG_LEVEL=${1:-info}

case $LOG_LEVEL in
    info|debug|trace)
        export RUST_LOG=$LOG_LEVEL
        ;;
    *)
        echo "Invalid log level: $LOG_LEVEL. Valid options: info, debug, trace"
        exit 1
        ;;
esac

# Clean up previous builds
echo "Cleaning up previous builds..."
#rm -rf target/
#rm -rf src-tauri/target
#rm -rf src-tauri/gen

# Clean up npm, pnp and next
echo "Cleaning up npm, pnp and next..."
rm -rf node_modules
rm -rf .next
rm -rf .pnp.cjs
rm -rf out

echo "Installing dependencies..."
pnpm install

# Build the Next.js application first
echo "Building Next.js application..."
pnpm run build

# Set environment variables for the build
echo "Setting up build environment..."

# The Tauri build declares binaries/llama-helper as an externalBin and fails without it,
# so the sidecar has to be built and installed before `tauri dev` runs.
SCRIPT_DIR="$( cd "$( dirname "${BASH_SOURCE[0]}" )" && pwd )"
"$SCRIPT_DIR/scripts/build-llama-helper.sh" debug

echo "Building Tauri app..."
source "$SCRIPT_DIR/scripts/dev-log.sh"
# One ONNX Runtime for ort and sherpa-onnx (macOS and Linux); see scripts/stage-desktop-onnx.sh
if [ "$(uname -s)" != "Windows_NT" ]; then eval "$(./scripts/stage-desktop-onnx.sh | tail -2)"; fi
run_logged pnpm run tauri dev
sleep

