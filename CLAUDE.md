# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

**Skjald** is a privacy-first AI meeting assistant that captures, transcribes, and summarizes meetings
on the device. The product is the native SwiftUI app on a shared Rust core. Skjald Cloud is an optional
service for processing off the device.

| Path | What it is |
|---|---|
| `skjald-core/` | The Rust core: recording, transcription engines (Whisper, Parakeet, hviske), diarization, SQLite storage, outcome writing, Ask, calendar, Skjald Cloud client. No UI, no Tauri. |
| `skjald-ffi/` | uniffi bindings over the core. Generates the Swift API the app compiles in. |
| `skjald-ios/` | The SwiftUI app (iPhone, iPad, Mac), its Live Activity and Watch targets, and their build scripts. The Xcode project is generated from `project.yml` with xcodegen. |
| `cloud/` | Skjald Cloud: the optional transcription and outcome service (Node/TypeScript). See `cloud/README.md`. |
| `scripts/` | Host-side checks that drive the core from Swift harnesses (`test-swift-*.sh`). |
| `backend/` | **Archived** Python/FastAPI backend. Unsupported; do not use or extend it. |

The earlier Tauri desktop app (`frontend/`, `llama-helper/`, the vendored Tauri plugin and the installer
workflows) was removed. Its history, and the long iOS-port notes the old version of this file carried,
are in git (`git log -- frontend/`).

## Essential Commands

**Prerequisites**: Rust (rustup, with the `aarch64-apple-ios` target), the full Xcode app (not only
the Command Line Tools), `xcodegen`, CMake.

```bash
# Rust core
cargo test -p skjald-core
cargo check --workspace --all-targets

# The app: build the core for a slice and generate the Swift bindings, then generate the project
cd skjald-ios
./scripts/build-core.sh debug device        # or: simulator; release for a release build
xcodegen generate                            # the .xcodeproj is not tracked
```

- The signing team is per developer and not in version control. Pass it on the command line:
  `xcodebuild ... DEVELOPMENT_TEAM=$APPLE_DEVELOPMENT_TEAM -allowProvisioningUpdates`. Do not put a team in
  `project.yml`. A free Apple ID (Personal Team) is enough for a device build; its provisioning profiles
  expire after 7 days, and the first launch needs the certificate trusted under Settings > General >
  VPN & Device Management.
- `scripts/verify-native.sh [tag]` runs the core check, the FFI build and an unsigned iPhone build.
- Pure Swift logic has host-only tests: `skjald-ios/scripts/test-*.sh` (no Xcode project, no iOS SDK).
  CI runs them all. The Swift-to-core integration checks are `scripts/test-swift-*.sh`.
- Google and Outlook OAuth client ids are never in git: `skjald-ios/scripts/write-calendar-client-ids.sh`
  writes them into the built Info.plist from `skjald-ios/ios-secrets.env` (gitignored) or the environment.

## Architecture notes

- **The core owns behaviour; Swift owns presentation.** A feature is a core function, an FFI wrapper in
  `skjald-ffi/src/`, and a SwiftUI feature under `skjald-ios/Sources/Features/`. Rules that can be pure
  (copy, state, ordering) live in a plain Swift file with a `Tests/<Name>/main.swift` and a
  `scripts/test-<name>.sh`, so they run on the Mac.
- **Platform seams** are traits the app implements and passes in (`skjald-core/src/host.rs`): for
  example the on-device model generator and the Skjald Cloud uploader (a background `URLSession`).
- **Built-in AI runs llama.cpp in-process on iOS** (`llama.framework`, staged by
  `skjald-ios/scripts/stage-llama-framework.sh`). Generation is serialized, because two resident models
  are enough for jetsam.
- **ONNX engines** (Parakeet, diarization, voice prints): the `-sys` crates have no iOS download, so
  `skjald-ios/scripts/fetch-ios-onnx-libs.sh` stages prebuilt libraries and `build-core.sh` hands them to
  that one cargo invocation. rustc cannot read Mach-O universal archives, so the script thins them.
- **The deployment target is iOS 16.4** (`llama.framework` needs it). Keep `project.yml`, the scripts and CI
  in step.
- **hviske (Danish ASR) is dev-only until licensed.** Its weights are CC BY-NC 4.0 and gated. There is no
  download and nothing is bundled; the Danish switch shows only when the files are already on the device.
  Do not add a download, bundle them, or surface the option in a shipped build without syv.ai's permission.
- **Skjald Cloud** is optional and off the device only when the person chooses it. Anything that uploads
  audio or transcripts must be gated on that choice in the core. `backend/` must not be revived.
- Built-in summary templates are JSON in `skjald-core/templates/`, embedded at compile time.

## Conventions

- Rust errors use `anyhow`/`thiserror`; Swift shows user-friendly messages. Log with enough module context
  to diagnose.
- Audio devices are "microphone" and "system", not "input"/"output".
- Never hardcode paths; use the platform's directory APIs.
- Git branches: `main` is stable; `fix/*`, `enhance/*` and `native/*` for work. Open PRs against
  `vaerksted-ai/skjald` only (pass `--repo`), never an upstream fork parent.
