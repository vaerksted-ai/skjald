#!/usr/bin/env bash
# Builds the Mac App Store version of Skjald (sandboxed, no private API, no dictation).
#
# tauri-build checks the `tauri` dependency's feature list in Cargo.toml against
# tauri.conf.json's macOSPrivateApi, statically. So this script removes `macos-private-api` from
# Cargo.toml for the duration of the build and restores it afterwards (also on failure).
set -euo pipefail
TAURI_DIR="$(cd "$(dirname "$0")/../src-tauri" && pwd)"
cd "$TAURI_DIR"

cp Cargo.toml Cargo.toml.mas-backup
restore() { mv -f "$TAURI_DIR/Cargo.toml.mas-backup" "$TAURI_DIR/Cargo.toml"; }
trap restore EXIT

sed -i '' 's/"macos-private-api", //g' Cargo.toml
if grep -q '"macos-private-api"' Cargo.toml; then
  echo "macos-private-api is still in Cargo.toml - aborting" >&2; exit 1
fi

cd ..
pnpm tauri build --bundles app --config src-tauri/tauri.mas.conf.json \
  -- --no-default-features --features mas "$@"
