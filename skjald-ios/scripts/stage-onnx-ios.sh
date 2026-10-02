#!/usr/bin/env bash
# Stages the native ONNX libraries (ONNX Runtime for Parakeet, sherpa-onnx for diarization and voice
# prints) for an iOS slice and prints the two environment lines the Rust build needs, one per line:
#
#   ORT_LIB_LOCATION=<dir>
#   SHERPA_ONNX_LIB_DIR=<dir>
#
#   stage-onnx-ios.sh <device|simulator> <rust target triple>
#
# Both -sys crates check those variables BEFORE their download path, and neither publishes an iOS
# build, so without them `cargo build --target aarch64-apple-ios` dies in a build script. The real
# work (download of the upstream sherpa-onnx iOS release, thinning of the Mach-O universal archives
# that rustc cannot read, the one bundled ONNX Runtime, the empty stand-in archives) is
# frontend/scripts/fetch-ios-onnx-libs.sh, shared with the Tauri iOS build; read its header.
#
# The variables must be given to cargo on the command line (see build-core.sh): Xcode script phases
# and the environment they inherit do not carry arbitrary exports into a nested build, and they must
# NOT leak into the host build that generates the Swift bindings, which wants the macOS libraries.
set -euo pipefail

SLICE="${1:?slice: device or simulator}"
TRIPLE="${2:?rust target triple}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"

ARCH=arm64
case "$TRIPLE" in
  x86_64-apple-ios) ARCH=x86_64 ;;
  aarch64-apple-ios|aarch64-apple-ios-sim) ARCH=arm64 ;;
  *) echo "unsupported target $TRIPLE" >&2; exit 2 ;;
esac

# The fetch script prints its progress (to stdout, with the export lines last); keep ours clean.
OUT="$("$ROOT/frontend/scripts/fetch-ios-onnx-libs.sh" "$SLICE" "$ARCH" 2>&1)" || { echo "$OUT" >&2; exit 1; }
echo "$OUT" | grep -E '^export (ORT_LIB_LOCATION|SHERPA_ONNX_LIB_DIR)=' | sed -E 's/^export //; s/"//g'
