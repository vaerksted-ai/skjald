#!/usr/bin/env bash
# Runs Parakeet, speaker diarization and voice prints for real on this Mac, against models that are
# already downloaded (the app data dir is only READ; the database and meeting folders are a temp dir).
#
#   scripts/test-engines-real.sh <audio file> [app data dir]
#
# Make a two-voice test clip with macOS `say` (two voices, joined):
#   say -v Daniel -o d.aiff "..."; say -v Samantha -o s.aiff "..."; then join with ffmpeg.
#
# Why ORT_LIB_LOCATION: `ort` (Parakeet) and sherpa-onnx (diarization) each ship an ONNX Runtime and
# a binary can only have one. Left alone the Mac build links ort's 1.22 first and sherpa then aborts
# with "The requested API version [27] is not available, only API versions [1, 22]". Pointing ort at
# the runtime inside sherpa's prebuilt archive gives one, newer runtime (the C API is backward
# compatible): the same arrangement skjald-ios/scripts/fetch-ios-onnx-libs.sh makes for iOS.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
AUDIO="${1:?usage: test-engines-real.sh <audio file> [app data dir]}"
DATA="${2:-$HOME/Library/Application Support/skjald.vaerksted.ai}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

SHERPA_VERSION="$(awk '/^\[dependencies\.sherpa-onnx\]/{f=1;next} /^\[/{f=0} f && /^version *=/{gsub(/.*= *"|".*/,"");print;exit}' "$ROOT/skjald-core/Cargo.toml")"
case "$(uname -m)" in arm64) PLAT=osx-arm64 ;; *) PLAT=osx-x64 ;; esac
LIB="$CARGO_TARGET_DIR/sherpa-onnx-prebuilt/sherpa-onnx-v$SHERPA_VERSION-$PLAT-static-lib/lib"
if [ -f "$LIB/libonnxruntime.a" ]; then
  export ORT_LIB_LOCATION="$LIB"
else
  echo "note: $LIB not found yet (sherpa-onnx's build script downloads it); building once without it" >&2
fi

cd "$ROOT"
cargo run -p skjald-core --example engines_real --features parakeet,diarization ${RELEASE:+--release} -- "$AUDIO" "$DATA"
