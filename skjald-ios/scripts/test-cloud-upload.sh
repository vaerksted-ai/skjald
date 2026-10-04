#!/usr/bin/env bash
# Runs the pure parts of the native Skjald Cloud upload (Sources/Features/CloudUpload): the poll's reading of
# GET /v1/jobs/{id}, the upload state rules, and the multipart body byte for byte. Host (Mac) only; needs no
# Rust and no Xcode project.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$HERE/Sources/Features/CloudUpload"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

swiftc -swift-version 5 "$SRC/CloudJobPollLogic.swift" "$SRC/CloudUploadState.swift" "$SRC/CloudMultipartBody.swift" \
    "$HERE/Tests/CloudUpload/main.swift" -o "$OUT/cloud-upload-tests"
"$OUT/cloud-upload-tests"
