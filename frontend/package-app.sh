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
pnpm tauri build

echo "App packaging complete! Check src-tauri/target/release/bundle for the packaged app."