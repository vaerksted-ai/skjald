#!/usr/bin/env bash
# Runs the sync key vault rules (Sources/Features/Sync/SyncKeyVault.swift): the stored format, "the current key",
# put/get/remove over an in-memory store. Host (Mac) only; needs no Keychain, no Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

cp "$HERE/Tests/Sync/keys-main.swift" "$OUT/main.swift"
swiftc -swift-version 5 "$HERE/Sources/Features/Sync/SyncKeyVault.swift" "$OUT/main.swift" -o "$OUT/sync-keys-tests"
"$OUT/sync-keys-tests"
