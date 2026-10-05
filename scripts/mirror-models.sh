#!/usr/bin/env bash
# Fills (and checks) a mirror of the model files the app downloads. See skjald-core/src/mirror.rs and
# docs/MODEL_HOSTING.md.
#
#   scripts/mirror-models.sh [--list]            print every address the app downloads from
#   scripts/mirror-models.sh [DEST_DIR]          download them all into DEST_DIR/<host>/<path> (default ./model-mirror);
#                                                resumable, and a file that is already whole is skipped
#   scripts/mirror-models.sh --verify BASE_URL   check that BASE_URL serves each file with the same size as upstream
#   MIRROR_ONLY=<regex> scripts/mirror-models.sh ...   limit any of the above to matching addresses (see below)
#
# The list comes from the app itself (`cargo run --example model-urls`), so the mirror holds exactly what a
# build asks for. Upload DEST_DIR to your storage with its layout kept, e.g.
#   rclone sync model-mirror remote:bucket      or      rsync -a model-mirror/ host:/srv/models/
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
# MIRROR_ONLY: an extended regex; only matching addresses are listed, downloaded or verified. Everything is
# a lot (Whisper's large models and four write-up models run to many GB), so for design partners:
#   MIRROR_ONLY='parakeet-tdt-0.6b-v3|Qwen3.5-2B|gemma-3-1b|titanet|pyannote|ggml-(base|small|large-v3-turbo)\.bin'
urls() { (cd "$HERE" && cargo run -q -p skjald-core --example model-urls) | grep -E "${MIRROR_ONLY:-.}"; }

# The size the server says the file has, following redirects (Hugging Face sends you to a CDN).
remote_size() { curl -sIL "$1" | tr -d '\r' | awk 'tolower($1)=="content-length:" {n=$2} END {print n+0}'; }

case "${1:-}" in
  --list) urls; exit 0 ;;
  --verify)
    BASE="${2:?usage: mirror-models.sh --verify BASE_URL}"; BASE="${BASE%/}"
    bad=0
    while read -r url; do
      mirrored="$BASE/${url#https://}"
      want="$(remote_size "$url")"; got="$(remote_size "$mirrored")"
      if [ "$got" = "$want" ] && [ "$got" != 0 ]; then echo "ok   $got  ${url#https://}"
      else echo "BAD  mirror=$got upstream=$want  ${url#https://}"; bad=$((bad + 1)); fi
    done < <(urls)
    [ "$bad" = 0 ] && echo "every file is on the mirror" || { echo "$bad file(s) missing or the wrong size"; exit 1; }
    exit 0 ;;
esac

DEST="${1:-model-mirror}"
total=0
while read -r url; do
  out="$DEST/${url#https://}"
  mkdir -p "$(dirname "$out")"
  want="$(remote_size "$url")"
  have="$(wc -c < "$out" 2>/dev/null || echo 0)"
  if [ "$want" != 0 ] && [ "$have" = "$want" ]; then echo "have $have  ${url#https://}"
  else echo "get  $want  ${url#https://}"; curl -fL -C - --retry 3 --retry-delay 5 -o "$out" "$url"; fi
  total=$((total + $(wc -c < "$out")))
done < <(urls)
echo "done: $((total / 1024 / 1024)) MB in $DEST"
