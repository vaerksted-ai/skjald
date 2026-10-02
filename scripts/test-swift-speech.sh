#!/usr/bin/env bash
# On-device speech-to-text, from Swift, against the real Rust core on this Mac: makes a spoken clip
# with `say` and `afconvert`, then runs it through the engine as a file, a live take, an import,
# "transcribe the rest" and "transcribe again" (skjald-ffi/harness/speech/main.swift).
#
#   scripts/test-swift-speech.sh [model name]
#
# Needs a Whisper model. It looks in $SKJALD_TEST_MODELS_DIR (a folder holding ggml-<name>.bin),
# else the Tauri app's folder under ~/Library/Application Support/skjald.vaerksted.ai/models, and
# only READS it (the harness gets a temporary app-data directory with a symlink to the model).
# Builds with Metal (`--features whisper,metal`); SKJALD_FFI_FEATURES overrides.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
FEATURES="${SKJALD_FFI_FEATURES-whisper,metal}"
MODEL="${1:-large-v3-turbo}"
SOURCE_MODELS="${SKJALD_TEST_MODELS_DIR:-$HOME/Library/Application Support/skjald.vaerksted.ai/models}"
[ -f "$SOURCE_MODELS/ggml-$MODEL.bin" ] || { echo "no model at $SOURCE_MODELS/ggml-$MODEL.bin" >&2; exit 2; }

WORK="$(mktemp -d /tmp/skjald-speech-XXXXXX)"
trap 'rm -rf "$WORK"' EXIT
CLIPS="$WORK/clips"
APPDATA="$WORK/appdata"
mkdir -p "$CLIPS" "$APPDATA/models"
ln -s "$SOURCE_MODELS/ggml-$MODEL.bin" "$APPDATA/models/ggml-$MODEL.bin"

say -v Samantha -o "$CLIPS/clip.aiff" "The quarterly budget review is scheduled for Thursday at ten thirty. Please send the revised numbers to Maria before the meeting."
afconvert -f WAVE -d LEI16@16000 -c 1 "$CLIPS/clip.aiff" "$CLIPS/clip16k.wav"
afconvert -f m4af -d aac -b 64000 "$CLIPS/clip.aiff" "$CLIPS/clip.m4a"
say -v Samantha -o "$CLIPS/clip2.aiff" "Next, Daniel will present the hiring plan for the engineering team on Friday."
afconvert -f WAVE -d LEI16@16000 -c 1 "$CLIPS/clip2.aiff" "$CLIPS/clip2_16k.wav"
# One sentence, 12 s of quiet, another sentence: a recording longer than its first half's transcript.
# (A different sentence: "transcribe the rest" drops a line that repeats one at the edge of what is covered.)
python3 - "$CLIPS" <<'PY'
import sys, wave
d = sys.argv[1]
first = wave.open(f"{d}/clip16k.wav")
second = wave.open(f"{d}/clip2_16k.wav")
out = wave.open(f"{d}/long16k.wav", "wb")
out.setnchannels(1); out.setsampwidth(2); out.setframerate(16000)
out.writeframes(first.readframes(first.getnframes()) + b"\0\0" * 16000 * 12 + second.readframes(second.getnframes()))
out.close()
PY

if [ -n "$FEATURES" ]; then FF=(--features "$FEATURES"); else FF=(); fi
cargo build -p skjald-ffi --release ${FF[@]+"${FF[@]}"}
LIB="$TARGET_DIR/release/libskjald_ffi.dylib"
# Same features as the build above, or cargo relinks the dylib without the engine.
cargo run -q -p skjald-ffi --release ${FF[@]+"${FF[@]}"} --bin uniffi-bindgen -- generate --library "$LIB" --language swift --out-dir "$WORK/gen"
cp "$WORK/gen/skjald_ffiFFI.modulemap" "$WORK/gen/module.modulemap"

swiftc -O -swift-version 5 -I "$WORK/gen" -L "$TARGET_DIR/release" -lskjald_ffi \
    -Xlinker -rpath -Xlinker "$TARGET_DIR/release" \
    skjald-ffi/harness/speech/main.swift "$WORK/gen/skjald_ffi.swift" -o "$WORK/harness"

# The core's app-data directory is the database's folder, and it finds models in <app data>/models.
"$WORK/harness" "$APPDATA/speech.sqlite" "$APPDATA" "$CLIPS" "$MODEL"
