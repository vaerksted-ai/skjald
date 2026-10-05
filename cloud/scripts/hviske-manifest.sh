#!/usr/bin/env bash
# Writes manifest.json for the hviske model folder the service serves (HVISKE_MODEL_DIR; routes/models.ts).
#
#   scripts/hviske-manifest.sh /srv/models/hviske-v5-tiny
#
# The folder holds the seven files the app needs (skjald-core/src/engines/hviske/mod.rs REQUIRED_FILES), copied from
# Hugging Face's gated `syvai/hviske-v5-tiny` repo (its `onnx/` export plus the tokenizer and config files). The
# manifest gives each file's size and SHA-256; the app checks both after downloading, and the service refuses to
# serve a file whose size no longer matches.
set -euo pipefail
DIR="${1:?usage: hviske-manifest.sh DIR}"
REQUIRED=(encoder.onnx encoder.onnx.data decoder.int8.onnx mel_filters.npy tokenizer.json config.json generation_config.json)
for f in "${REQUIRED[@]}"; do [ -f "$DIR/$f" ] || { echo "missing: $DIR/$f" >&2; exit 1; }; done

{
  printf '{\n  "model": "hviske-v5-tiny",\n  "files": [\n'
  n=${#REQUIRED[@]}; i=0
  for f in "${REQUIRED[@]}"; do
    i=$((i + 1))
    bytes=$(wc -c < "$DIR/$f" | tr -d ' ')
    sha=$(shasum -a 256 "$DIR/$f" | cut -d' ' -f1)
    sep=","; [ "$i" = "$n" ] && sep=""
    printf '    {"name": "%s", "bytes": %s, "sha256": "%s"}%s\n' "$f" "$bytes" "$sha" "$sep"
  done
  printf '  ]\n}\n'
} > "$DIR/manifest.json"
echo "wrote $DIR/manifest.json"; cat "$DIR/manifest.json"
