# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

**Skjald** is a privacy-first AI meeting assistant that captures, transcribes, and summarizes meetings entirely on local infrastructure. The product ships as two apps over one Rust core: the Tauri desktop app (the Windows and Linux product, also built for macOS) and the native SwiftUI iPhone/iPad app (`skjald-ios/`, on `skjald-core` and `skjald-ffi`).

1. **Frontend**: Tauri-based desktop application (Rust + Next.js + TypeScript)
2. **Rust Backend**: Tauri commands, audio capture, transcription, storage, and summarization orchestration

### Key Technology Stack
- **Desktop App**: Tauri 2.x (Rust) + Next.js 14 + React 18
- **Audio Processing**: Rust (cpal, whisper-rs, professional audio mixing)
- **Transcription**: Whisper.cpp / whisper-rs and Parakeet paths in the Tauri app
- **App API Surface**: Tauri commands and events, not a separate FastAPI service
- **LLM Integration**: Ollama (local), Claude, Groq, OpenRouter

## Essential Development Commands

### Frontend Development (Tauri Desktop App)

**Location**: `/frontend`

**Prerequisites**: Rust (via rustup), Node.js + pnpm, and CMake. On **macOS the full Xcode
app is required, not just the Command Line Tools** - the `cidre` dependency (ScreenCaptureKit
/ AVFoundation bindings) shells out to `xcodebuild` in its build script, which CLT does not
provide. After installing Xcode:

```bash
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
sudo xcodebuild -runFirstLaunch    # installs the platform SDKs cidre needs
sudo xcodebuild -license accept
```

Symptom if this is missing: `xcode-select: error: tool 'xcodebuild' requires Xcode` during
the `cidre` build script, hundreds of crates into the build.

```bash
# macOS / Linux - preferred: auto-detects GPU and builds the llama-helper sidecar
./dev-gpu.sh                # Development mode
./build-gpu.sh              # Production build

# Also available (each builds the sidecar via scripts/build-llama-helper.sh)
./clean_run.sh              # Clean rebuild + run with info logging
./clean_run.sh debug        # Run with debug logging
./clean_build.sh            # Clean production build (wipes node_modules, .next)
./package-app.sh            # Production build, keeps node_modules

# Windows Development
clean_run_windows.bat       # Clean build and run
clean_build_windows.bat     # Production build

# Manual Commands
pnpm install                # Install dependencies
pnpm run dev                # Next.js dev server (port 3118)
pnpm run tauri:dev          # Full Tauri development mode
pnpm run tauri:build        # Production build

# GPU-Specific Builds (for testing acceleration)
pnpm run tauri:dev:metal    # macOS Metal GPU
pnpm run tauri:dev:cuda     # NVIDIA CUDA
pnpm run tauri:dev:vulkan   # AMD/Intel Vulkan
pnpm run tauri:dev:cpu      # CPU-only (no GPU)
```

**The `pnpm run tauri:*` commands do not build the `llama-helper` sidecar.** `tauri.conf.json`
declares `binaries/llama-helper` under `externalBin`, so invoking them directly fails with
``resource path `binaries/llama-helper-<target-triple>` doesn't exist`` - and only *after*
compiling the whole Rust tree. Either use one of the shell scripts above, or run
`./scripts/build-llama-helper.sh [debug|release]` first. The shell scripts are the supported
entry points; the raw pnpm scripts are for iterating once a sidecar is already in place.

Build output (macOS): `target/release/bundle/macos/Skjald.app` and
`target/release/bundle/dmg/*.dmg`. Note this is the **workspace root** `target/`, not
`frontend/src-tauri/target/`.

Local builds are ad-hoc signed (`signingIdentity: "-"`) and not notarized, so they run on the
building machine but Gatekeeper blocks them elsewhere. Because macOS ties permission grants
(Microphone, Screen Recording, Input Monitoring) to the code signature, **every rebuild
invalidates them** and they may need re-granting in System Settings.

A local build also ends with ``Error A public key has been found, but no private key`` from
the updater. This is expected and harmless: `createUpdaterArtifacts` is on and signing the
updater artifact needs the release pipeline's `TAURI_SIGNING_PRIVATE_KEY`. **The `.app` and
`.dmg` are already fully built and signed when this fires** - it is not a build failure,
though it does make the script exit non-zero.

### iOS Build (In Progress, branch `ios_app`)

The iOS port **builds, signs, installs and launches on a real device.** `tauri ios build`
runs end to end and produces a signed IPA; it has been installed and opened on an iPhone SE
(iOS 17.1.2). What remains is feature work, not build work - see "What does not" below.

**The `.xcodeproj` is not in git** - it is generated from `gen/apple/project.yml`, which is
the tracked source of truth. After cloning, generate it once:

```bash
cd frontend/src-tauri/gen/apple && xcodegen generate
```

It is untracked because it is per-developer state: Xcode writes `DEVELOPMENT_TEAM` into it
as soon as anyone picks a team in Signing & Capabilities, and xcodegen re-randomises a
`TEMP_<uuid>` group name on every run, so it churns and conflicts constantly.
`gen/apple/skjald_iOS/Info.plist` is untracked for the same reason - see the Info.plist
note under "Known gotchas". Everything else in `gen/apple` is tracked.

```bash
cd frontend
npx tauri ios build --debug -t aarch64 --export-method debugging  # signed IPA, real device
npx tauri ios build --debug --no-sign --archive-only -t x86_64    # Simulator on Intel
```

Build **one architecture at a time** (`-t`). The staged native libraries are thinned to a
single arch, so a multi-arch `ARCHS` cannot be served; the Xcode script phase fails fast
with a message saying so rather than building something subtly wrong.

**Installing on a device** - `ios-deploy` is *not* needed; `devicectl` ships with Xcode:

```bash
xcrun devicectl list devices
unzip -q frontend/src-tauri/gen/apple/build/arm64/skjald.ipa -d /tmp/skjald-ipa
xcrun devicectl device install app --device <device-id> /tmp/skjald-ipa/Payload/skjald.app
xcrun devicectl device process launch --device <device-id> skjald.vaerksted.ai
```

`devicectl list devices` reporting `connected (no DDI)` is **not** a problem - the developer
disk image mounts on demand. Check `developerModeStatus` via
`xcrun devicectl device info details --device <id>` before chasing it.

**The signing team is per-developer and deliberately not in version control.** Supply it via
the environment; the tauri CLI forwards it to xcodebuild as `DEVELOPMENT_TEAM`:

```bash
export APPLE_DEVELOPMENT_TEAM=XXXXXXXXXX     # your 10-char team id
```

Find yours with `security find-certificate -a -c "Apple Development" -p | openssl x509
-noout -subject` - it is the `OU` field. **Do not set `bundle > iOS > developmentTeam` in
`tauri.ios.conf.json`, and do not commit `DEVELOPMENT_TEAM` to `gen/apple/project.yml`.**
Xcode writes it into `project.pbxproj` if you pick a team in Signing & Capabilities, but
that file is generated from `project.yml`, so `xcodegen generate` discards it - which is
what keeps it out of git. Re-run xcodegen if Xcode has dirtied the pbxproj.

A **free Apple ID / Personal Team is enough** for on-device development. Consequences:

- **Provisioning profiles expire 7 days after issue.** The app simply stops launching; rebuild
  and reinstall. Max 3 sideloaded apps per device.
- **First launch on a new device is refused** until the certificate is trusted by hand:
  Settings → General → VPN & Device Management → DEVELOPER APP → trust. The device needs
  internet for that check. The error is
  `FBSOpenApplicationErrorDomain error 3 ... profile has not been explicitly trusted`, which
  looks like a signing failure but is not.
- The bundle identifier `skjald.vaerksted.ai` is registered per-team as an explicit App ID.
  Two developers can each register it against their own team without conflict.

**`tauri ios build`/`ios dev` stage the native ONNX libraries themselves** (the Xcode script
phase does it - see the LOCAL MODIFICATION note below). You only need to stage by hand when
invoking **cargo directly**:

```bash
eval "$(./frontend/scripts/fetch-ios-onnx-libs.sh device | tail -2)"            # real devices
eval "$(./frontend/scripts/fetch-ios-onnx-libs.sh simulator | tail -2)"         # Simulator, host arch
eval "$(./frontend/scripts/fetch-ios-onnx-libs.sh simulator arm64 | tail -2)"   # explicit arch
cargo build -p skjald --lib --target aarch64-apple-ios
```

The staged libraries are thinned to one architecture, so each staging directory is named
`ios-libs/<slice>-<arch>`. Prefer `cargo build` over `cargo check` when validating a
change: **`cargo check` never builds the staticlib and never links**, which is why the
whole class of failures below went unnoticed until `tauri ios init` was run.

Without the `ORT_LIB_LOCATION` / `SHERPA_ONNX_LIB_DIR` exports that script prints, the build
dies in a build script:

```
ort-sys:         downloaded binaries not available for target aarch64-apple-ios
sherpa-onnx-sys: Unsupported target for sherpa-onnx prebuilt libs: os=ios, arch=aarch64
```

**ort-sys's suggestion to compile ONNX Runtime from source is a red herring.** Both crates
check an env var *before* their download path, and upstream sherpa-onnx publishes an iOS
release that bundles a matching ONNX Runtime - so one download covers both. See the header
of `frontend/scripts/fetch-ios-onnx-libs.sh` for the three shims it applies (one merged
archive under the first expected name plus eleven empty stand-ins; universal archives
thinned per-arch; a single bundled ONNX Runtime serving both crates).

**Driving xcodebuild without the tauri CLI** (useful to isolate a link problem from the
rest of the pipeline) needs two workarounds:

```bash
eval "$(./frontend/scripts/fetch-ios-onnx-libs.sh device | tail -2)"
export IPHONEOS_DEPLOYMENT_TARGET=16.4
cargo build -p skjald --lib --target aarch64-apple-ios
cp target/aarch64-apple-ios/debug/libapp_lib.a \
   frontend/src-tauri/gen/apple/Externals/arm64/debug/libapp.a
cd frontend/src-tauri/gen/apple
xcodebuild -project skjald.xcodeproj -target skjald_iOS -configuration debug \
  -sdk iphoneos ARCHS=arm64 CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO build
```

Use `-sdk iphoneos`, not `-destination`. And the "Build Rust Code" phase must be neutralised
(pre-stage `libapp.a` as above and stub out the `npm` it invokes): it shells out to
`tauri ios xcode-script`, which panics with `failed to read missing addr file
.../skjald.vaerksted.ai-server-addr` unless a parent `tauri ios dev/build` is serving that
options socket. The phase only produces `libapp.a`, so pre-staging it changes nothing about
the link itself. For anything other than link debugging, prefer `tauri ios build`.

**What works on iOS**: microphone capture (cpal), Whisper with Metal + CoreML, Silero VAD,
Parakeet, and speaker diarization. Nothing had to be `cfg`'d out for ONNX.

**What does not, and why** - these are platform limits, not unfinished work:

| Area | Status |
|---|---|
| System / other-app audio | Impossible as designed. No ScreenCaptureKit equivalent; the nearest option is a ReplayKit Broadcast Upload Extension, a separate architecture rather than a port of `audio/capture/core_audio.rs`. **iOS is mic-only unless the build is generated with `SKJALD_BROADCAST=1`** (scaffolded, never run on a device: extension, ring-file hand-off written only while the app holds a capture gate open past consent, "Capture call audio" control; `docs/IOS_SYSTEM_AUDIO.md`), so by default it records the user's side of a meeting, not remote participants. |
| `llama-helper` / `ffmpeg` sidecars | Forbidden - iOS cannot spawn subprocesses. `tauri.ios.conf.json` clears `externalBin` so the build proceeds. **`llama-helper` is replaced in-process** (see "On-device outcome model" below); nothing replaces `ffmpeg` yet, so recording needs an in-process mux. |
| Tray, global hotkeys, autostart, updater | Gated off via `cfg(not(target_os = "ios"))` in Cargo.toml, plus a desktop-only ACL capability in `tauri.conf.json`. The updater is also against App Store policy. |
| Dictation | Cross-app text insertion is sandbox-forbidden, so `create_hud_window` is a no-op on iOS. |

**On-device outcome model.** On iOS, Built-in AI runs llama.cpp *in-process* instead of
through the `llama-helper` sidecar. `summary_engine::client::generate_with_builtin` builds
the same JSON `generate` request either way; on iOS it hands it to
`tauri-plugin-recording-session`'s `generate`, which calls the app target's
`gen/apple/Sources/skjald/SkjaldLlamaGenerator.swift` by name. That file ports the
sidecar's loop (sampler chain, stop tokens, EOG) against llama.cpp's C API and answers with
the sidecar's JSON response. The request's `context_size` is treated as a ceiling: n_ctx is
sized to prompt + `max_tokens`, and the prompt is decoded in 512-token chunks, because a
32k KV cache and a whole-prompt batch do not fit in an iPhone's memory budget. Cancelling
stops it at the next token.

- **llama.cpp is the upstream dynamic `llama.framework`, not a crate.** A static llama.cpp
  would put a second ggml into `libapp.a` next to whisper-rs's, and the duplicate symbols
  do not link. `frontend/scripts/fetch-ios-llama-framework.sh` downloads the release's
  xcframework (pinned by build number + sha256), and stages its `ios-arm64` slice at
  `gen/apple/Frameworks/llama.framework` (gitignored). The Xcode prebuild phase runs it.
- **There is no Simulator slice upstream**, so the Simulator has no on-device model: the
  framework is linked by sdk-conditional build settings (not an xcodegen dependency), and
  `SkjaldLlamaGenerator.swift` is excluded from Simulator builds.
- **The framework is built for iOS 16.4, so the app deploys to 16.4** (see below). It
  imports Accelerate's new-LAPACK symbols (`cblas_sgemm$NEWLAPACK$ILP64`) non-weakly, and
  those only exist from 16.4: on an older iOS dyld refuses the app at launch, before any
  `#available` check could run. Weak-linking the framework does not help, because the
  file is present. It is linked normally.
- **Generation is serialized, and cancel is per request.** Each call loads its own copy of
  the model, and two resident at once is enough for jetsam, so `SkjaldLlamaGenerator` runs
  one at a time. Rust gives each request an id; `cancel_generate(id)` applies even if it
  arrives before that request starts, and never stops another one.
- **Model choice by device RAM** (`recommend_ios_summary_model`, used by onboarding's
  recommendation): below ~5 GiB reported → `gemma3:1b`, ~6 GB devices → `qwen3.5:2b`,
  8 GB → `qwen3.5:4b`. Devices report less than their marketed RAM, hence MiB thresholds.
- On the Mac, the generator can be exercised against the xcframework's macOS slice with a
  small `swiftc` harness (CPU only - Metal on Intel Macs gives garbage output).

**Native SwiftUI app: speech-to-text (`skjald-core/src/whisper`, `skjald-ffi/src/speech.rs`).** Whisper
inference lives in the Tauri-free core behind the cargo feature `whisper` (GPU features `metal`, `coreml`, `cuda`,
`vulkan`, `hipblas`, `openblas`, `openmp` forward to whisper-rs; the Tauri crate's same-named features forward to the
core). Pure parts (text cleanup, confidence, Symphonia decode, rubato resample, energy speech segments) always compile;
`engine` (model + inference), `service` (`WhisperService`: the live `Transcriber`, the `ImportEngine`) and `rest`
("transcribe the rest", "transcribe again") need the feature. `speech_engine_enable` registers all three; the iOS static
library is built with `whisper,metal,coreml` by `skjald-ios/scripts/build-core.sh` (`SKJALD_FFI_FEATURES=` for none), and
`project.yml` names Accelerate, Metal, MetalKit and CoreML in `OTHER_LDFLAGS` because a staticlib records no autolink
entries. Keep `-lskjald_ffi` before `-framework llama` if llama.framework is linked, so whisper binds its own ggml.
Voice activity is the core's energy segmenter, NOT Silero (Silero needs ONNX Runtime, which the core does not carry; the
Tauri app still uses Silero and Parakeet). Metal is only requested on Apple silicon and real iPhones (`gpu_usable`);
the Simulator and Intel Macs run on the CPU. Test with `scripts/test-swift-speech.sh [model]` (makes a clip with `say`)
and `cargo test -p skjald-core --features whisper,metal,coreml --test whisper_real -- --ignored --nocapture`.

**Native SwiftUI app: hviske (Danish speech-to-text; `skjald-core/src/engines/hviske`, `skjald-ffi/src/engines.rs`).** The
engine of the Tauri app's `hviske_engine`, ported into the core behind the cargo feature `hviske` (ONNX Runtime and
`realfft`; on by default in `skjald-ffi`, like Parakeet). `HviskeEngine` is a `Transcriber` and an `ImportEngine`; the
file layout (`status`, `missing_files`) is always built. **The weights are CC BY-NC 4.0 and gated: there is no download and
nothing is bundled.** Settings > Language shows a Danish switch only when the model folder is already on the device
(`engines_hviske_status`), so a release build never offers it. `engines_choose(provider, model)` applies and then saves a
choice of `localWhisper`, `parakeet` or `hviske` (a model that fails to load saves nothing and the old engine keeps
running), drops the other ONNX model from memory, and `engines_leave_hviske` goes back to the engine chosen before it
(remembered in `app_settings`, else Parakeet's default). `engines_apply_saved_choice` (called at launch) loads a saved
hviske. **`speech_engine_enable` (Whisper) no longer takes over live and import transcription while Parakeet or hviske is loaded** (`register_loaded_onnx_engine`: it puts the loaded engine on that core's recording engine, which is per core, and still registers Whisper's "transcribe the rest"): the app calls it at launch, at every recording start and before "transcribe the rest", and it used to hand the take back to Whisper each time. `engines_choose("localWhisper", ...)` is what switches back. **Memory:** hviske takes well over 1 GB resident on a phone (an iPhone 13 was killed for passing 2 GB, jetsam reason `per-process-limit`, when the 1 GB outcome model loaded next to it), so `speech_engine_release` (which the app calls before every write-up and Ask) also frees hviske's model; the engine stays registered and reloads on the next transcription (a few seconds). The hviske sessions use no ONNX Runtime memory arena and no memory pattern (`with_arena_allocator(false)`, `with_memory_pattern(false)`), because the arena keeps what it grew to for the life of the process and dropping the model would not give the memory back. A write-up that fails with "Unable to create the llama context" says how much memory the app is using (`ProcessMemory`). Parakeet has no unload yet. With hviske loaded the recording screen starts the meeting as Dansk and offers no other language. The processing record names it "hviske (Danish)" and counts it as on-device. The model has no per-token scores, so lines carry
no confidence. The Tauri crate's `hviske_engine` now uses the core's model (`HviskeModel`, `missing_files`, `model_dir`) and keeps only the desktop's shared engine (load lock, idle unload), trace file and status command; the desktop loads it with ONNX Runtime's defaults, the phone with `load_low_memory`. **Not ported**:
re-transcribe and "transcribe the rest" use the Whisper registration. **Verified**: unit tests, the FFI harness without weights
(`scripts/test-swift-hviske.sh`), the Swift app typechecks. **Not verified**: a transcription - no weights were available
here. Run it with `scripts/test-swift-hviske.sh <model folder> <audio file>` or `SKJALD_HVISKE_MODEL_DIR=... SKJALD_HVISKE_WAV=...
cargo test -p skjald-core --features hviske -- --ignored --nocapture`.

**iPhone app shell (top navigation instead of the sidebar).** On iPhone the desktop
sidebar is replaced by the design's top bar; **iPad and desktop keep the sidebar
unchanged**. The switch is one boolean, `useIsIOSPhone()` in
[frontend/src/hooks/usePlatform.ts](frontend/src/hooks/usePlatform.ts), which branches
`MainAppShell` in `app/layout.tsx` between `<IosShell>` and `<Sidebar>` + `<MainContent>`.
Components live in `frontend/src/components/ios/`.

- Detection is **user-agent only** (`/iPhone|iPod/`). `@tauri-apps/plugin-os` is installed
  on the JS side but `tauri-plugin-os` is never registered in Rust, so `platform()` rejects
  and `usePlatform()` already falls back to the UA. iPad is excluded by construction: its
  WKWebView reports `iPad`, or `Macintosh` in the default desktop content mode.
  Set `localStorage['skjald.ios-shell'] = '1'` to force the shell in a desktop browser.
- **The sidebar was the only place to start, pause or stop a recording**, so dropping it
  requires `IosRecordBar` - the floating Record pill - or iOS has no way to record at all.
- Every page root is `h-screen`, which inside the shell's scroll container would be a full
  viewport tall *below* the nav bar. `globals.css` re-points them with
  `.ios-shell .h-screen { height: 100% }` (two classes, so it outweighs Tailwind's own
  utility) rather than editing each page.
- `IosShell` appends `viewport-fit=cover` to the viewport meta on mount; without it
  `env(safe-area-inset-*)` is always 0 and the nav bar sits under the notch.
- **Home is one list** (`components/ios/home/`; v5): the wordmark, search and the settings
  avatar, over a list that scrolls under a scroll-edge fade, padded by the header's measured
  height (`--ios-header-h`, set by `IosShell`). Today (upcoming calendar events, the one within
  15 minutes gets a pink Record pill, plus today's sessions), Yesterday and Last week are open;
  months and "Earlier" start **folded** (`IosHomeContext` persists the `unfolded` set). Rows show
  title, date and a pink "· unfinished" when the transcript is partial. There are no tag chips and
  no row actions on Home: Tag, Delete and Send live on the outcome screen. `HomeList` is shared by
  the phone and the sidebar. Grouping is `lib/timeline.ts` (`tests/lib/timeline.test.mjs`). Search
  is an inline field (`HomeSearchField`) that replaces the title; results (`IosSearchResults`) match
  words, not meaning. Import goes to `/import`; **Record lives only in the floating pill**
  (`IosRecordBar`). Every other route keeps `IosTopNav`, except Settings (own shell).
- Home's "Speech model downloading" card follows **every** transcription engine's download
  events through `lib/speechModelDownload.ts` (`SPEECH_MODEL_DOWNLOAD_EVENTS`; tested by
  `node tests/lib/speechModelDownload.test.mjs`, which also checks the names against the Rust
  emitters). A new engine adds one entry there. Whisper signals a cancel with
  `model-download-cancelled`, not a `status: "cancelled"` progress event like Parakeet, because
  the existing Whisper progress listeners would read that as "downloading, 0%".
- **Design tokens are v5, "Night edition"** (see "Skjald v5 design" below): CSS variables in
  `globals.css`, exposed by name in `tailwind.config.js`. The three fonts (Schibsted Grotesk,
  Source Serif 4, JetBrains Mono) are self-hosted in `public/fonts` (`app/fonts.css`); nothing is
  fetched from Google at runtime.

**iPad and Mac shell (v2, list from v5).** Everything that is not an iPhone renders
`components/desk/DeskShell` (`app/layout.tsx`): the same Home list in a 340 px sidebar
(`DeskSidebar`, Record pill and glass import button at its foot, ⌘R hint on Mac), and the
session, recording or settings as the detail pane. `SidebarProvider` is the source of meetings
and of `handleRecordingToggle`.

- **Home stays mounted on iPhone.** `IosPageTransition` keeps Home's layer under whatever is pushed
  over it (parallax and dim while covered, hidden once settled, follows the finger in an edge swipe),
  so Back does not rebuild the recording page and the swipe has something to reveal. The catch: mount
  effects of `app/page.tsx` no longer re-run on return. The one that mattered, `autoStartRecording` in
  `useRecordingStart`, re-checks on `HOME_ACTIVATED_EVENT` (`lib/homeEvents.ts`), which the transition
  fires when Home becomes current again. Anything else that must happen "on arriving at Home" listens
  for that event instead of relying on mount.
- **hviske (Danish ASR) is dev-only until licensed.** The weights are CC BY-NC 4.0 and the repo is
  gated on Hugging Face; the app has no download for them and Models shows the Danish tier only when
  the files are already on disk (`hviske_status`). Do not add a download, bundle them, or surface the
  option in a shipped build without syv.ai's permission.
- **The phone's sheets are reused as centred dialogs.** `components/ios/presentation.tsx`
  provides `'sheet' | 'dialog'`; `DeskShell` sets `'dialog'`, and `IosSheet` / `ShareSheet` /
  `RecordingDialog` then draw the prototype's centred card instead of a bottom sheet. Tag
  picker, share, correct-a-line and delete are therefore one implementation for all
  three devices.
- **Copy says the device's name.** `deviceWordNow()` in `hooks/usePlatform.ts` gives
  "phone" / "iPad" / "Mac" / "computer" ("The recording stays on this Mac"). The consent
  wording lives in `lib/consentWording.ts` (the prototype's copy for Danmark, Deutschland and
  France, **pending legal sign-off** - every string is marked); the region and whether everyone
  must agree come from the core (`api_get_consent_settings`).
- **Keyboard shortcuts** (`useDeskShortcuts` in `DeskShell`): ⌘R ⌘M ⌘F ⌘E ⌘↩ ⌘T ⌘I ⌘, ⇧⌘S
  (Share) and Space. The shell dispatches `skjald:*` window events (`DESK_EVENTS` in `deskUi.tsx`) and the
  screen that owns the action listens. Ctrl replaces ⌘ off Apple devices.
- **Mac window chrome**: `tauri.macos.conf.json` sets `titleBarStyle: Overlay` (traffic lights
  over the app's own 44 px bar, `data-tauri-drag-region`, needs `core:window:allow-start-dragging`)
  and the prototype's 1240 × 812 size. Windows/Linux keep native decorations.
- After Stop, **every device goes to `/processing?id=…`** (two reels and one italic line, then straight to the outcome).
  If the transcript stopped early (`api_get_processing_info` says `partial`) it shows the
  transcription-failed view with "Transcribe the rest" instead. iPad/Mac write the outcome
  respecting Settings › auto-summary; the iPhone always writes it.
- The pre-v2 desktop meeting page (BlockNote summary editor, template picker, per-meeting model
  choice), the old `Sidebar/index.tsx` and, in v5, the Details panel were removed with the code
  only they used. The outcome screen's overflow keeps "Write it up again", Tag, Show in Finder
  and Delete. The pre-recording permission warning is the sidebar's `PermissionCard`.
- The outcome is written in the meeting's summary language: `sessionService.writeOutcome`
  resolves it like the old page did (the meeting's override, else the detected transcript
  language) and passes it to `api_write_outcome`.

**Skjald v5 design** ("Night edition", handoff in `design_handoff_skjald_v5/`; the prototype
wins over the README on exact values; its `.dc.html` files are not in git). What to know before
extending it:

- **Tokens** are two themes: dark is the default on `:root`, `html.light` overrides it.
  `ThemeProvider` (System / Dark / Light, stored by the core as `theme` via
  `get/set_theme_preference`, cached in localStorage for a pre-paint script in `layout.tsx`) sets
  the class. Colour has three jobs: sunset gradient (primary action, recording), pink (live
  signal, labels, warnings: `signal`, `destructive`), cyan (links, search: `accent`). The v4 class
  names (`paper`, `ink`, `surface`, `hairline`, `accent`, `signal`, `lift`) remain as aliases
  onto the v5 values; new code prefers `page`, `fg`, `lede`, `dim`, `pink`, `cyan`, `bg-sunset`,
  `bg-sunset-deep`, `text-on-sunset`. Values are pinned by `tests/config/design-tokens.test.ts`,
  which fails if the v2 cream or v4 bronze palette returns. `.glass` / `.glass-sheet` are the
  glass recipe; Reduce Transparency drops the blur and raises alpha to .92; Reduce Motion turns
  every animation into a 200 ms fade. Motion: `crt`, `scan`, `ripple`, `tracking`, `spin-reel`,
  `glow`, `sheet`, `wv`. `components/brand/Logo.tsx` draws the mark and wordmark.
- **Session** (`components/session/`): `GlassTabs` (Outcome · Transcript · Notes, Radix Tabs),
  `SessionBody` / `OutcomeTab` / `TranscriptTab` / `NotesTab`, one hook (`useSessionScreen`) shared
  by the phone and desk screens, `AskBar`, `ShareContent`/`SharePopover`/`ShareSheet` (one tap
  sends; Mail, each webhook destination by name, PDF, Word, Copy; Notion and Slack are not native,
  only webhooks with that name), `EditLineDialog` (correct a line). Desk and phone screens own only
  their chrome.
- **Ask** is real: `api_ask` (`src-tauri/src/api/ask.rs`) answers from one session or all kept
  sessions with the model configured for outcomes, requires citations that are validated
  against the stored lines, and says so when the answer is not there. With a cloud provider
  the question and the selected lines leave the device; Settings › Models says so.
- **Consent and the persistence gate.** Region and the strict rule ("everyone must agree",
  Germany) live in `src-tauri/src/consent.rs` (`RULES` is data; flipping `strict` is one line).
  When strict, `recording_arm_persistence_hold` runs before start: audio is held in RAM (10
  minute cap) and nothing reaches checkpoints until `recording_release_persistence_hold`;
  `recording_discard_held` drops it. **Still on disk before consent: the meeting folder and
  `metadata.json`.** The frontend holds its own IndexedDB writes the same way
  (`lib/recordingSession.ts`). The consent record carries `strict` and `participants`.
- **Record flow events** (frontend subscribes and keeps polling as a fallback): `outcome-written`,
  `outcome-failed`, `send-complete`, `retranscription-*` (payload has `meetingId`),
  `recording-persistence-hold-overflow`, and `recording-session-event` kinds `low_battery` (iOS,
  <= 10%) and the existing interruption kinds. `api_get_processing_info` reports
  `transcribedUntil`, `audioDuration`, `failureReason`, `partial`; `api_transcribe_rest` appends
  only the missing audio and never touches existing lines or corrections.
- **Settings** (`components/settings/`, v5.1): grouped rows, one level, same on every device under
  mono headings (**regrouped on `enhance/settings-account`, the native app and this web model alike**): Account (sign in or create
  an account, plan and usage; email code or Apple, no password), Processing (Process meetings = Device / Cloud, plus Models on
  touch devices), Meetings (Recording = outcome language and Announce, Calendar & reminders, Permissions, Send to), Privacy & data
  (Privacy; the native app adds Voices), App (Appearance = theme, About; the native app adds Diagnostics), Devices (Apple Watch,
  Mac: desktop only, what v5 hides, i.e. audio devices, dictation, local API, raw webhooks). Reminders are a sub-page of Calendar &
  reminders. Import is an icon in Home's top bar on the phone (no longer beside Record). **Account** (Connections, `pages/AccountPage.tsx`, behind `ENABLE_SKJALD_CLOUD`, `/settings/account`)
  reuses the cloud client's rows (`CloudSignInRows`, `CloudAccountRow`, `CloudUsageMeter`, `CloudDeleteRow`): sign-in when
  signed out; email, plan, words used, Sign out and delete (typed phrase `delete account`, `DeleteAccountDialog`; copy in
  `account.ts` says deletion does not cancel an App Store subscription and that Sign in with Apple is revoked best effort: the service does it when configured and the sign-in sent the authorization code, else the person removes it in iOS Settings) when
  signed in. Not built: the Apple Watch section's pairing detection and OAuth connections (Notion,
  Slack, Maskin), which have no backend. iPhone and
  iPad have no model pickers. `model.ts` is the model (`settingsSections`), `rows.tsx` the flat row
  primitives; iPhone renders a glass sheet -> page, iPad/Mac nav (210 px) + pane. The footer promise
  ("Audio never leaves the phone...") is shown only when the processing record says the outcome
  model is on the device. Transcription language is auto only per session, except the recording
  screen's "Language of this meeting" menu (`set_recording_language`, later chunks only, resets each
  recording; Whisper only, Parakeet ignores it).
  `api_delete_everything` (`privacy/wipe.rs`) needs the typed phrase, keeps sessions on legal hold
  and reports them. **Call audio on Mac is gated by macOS "System Audio Recording"
  (a Core Audio process tap), not Screen Recording** as the design says, and is asked on the first
  Record (sidebar permission card), not in onboarding;
  `api_get_call_audio_permission` reads it through a private TCC call (a risk for App Store
  distribution of a Mac build; the current Mac builds are ad-hoc DMGs).
- **Send a file to Skjald (Open in / Share / Open With).** `Info.plist` declares
  `CFBundleDocumentTypes` (public.audio, m4a, mp3, wav, caf, aac, aiff, movie/mpeg-4, plain-text; rank
  Alternate, not opened in place), so there is **no app extension, no App Group, and it works on a free
  Personal Team**. tao reports the file as `RunEvent::Opened { urls }` (iOS
  `application:openURL:options:` / `scene:openURLContexts:`, macOS `application:openURLs:`);
  `src/import_inbox.rs` keeps file URLs the importer reads, copies them to `<cache>/import-inbox/<id>/`
  (an iOS `Inbox` file is moved, a Mac file is copied and left alone), stores the path as pending, and
  emits `import-file-opened`. The webview (`components/ImportAudio/OpenedFileHandler.tsx`) takes it with
  `import_take_pending_file` on mount and on the event, so cold launch works; while recording (or an import
  runs) it waits and the sheet opens afterwards (`lib/openedFile.ts`). The inbox copy is deleted after the
  import, when the sheet closes unused, and swept at launch. No security-scoped access is started: with
  open-in-place off iOS hands over a copy inside the sandbox, and the Mac build is not sandboxed (if it
  ever is, call `startAccessingSecurityScopedResource` before the copy). `.srt`/`.vtt` have no system UTI,
  so only `.txt` transcripts are offered. macOS merges `src-tauri/Info.plist` into the bundle, so
  `fileAssociations` was not used (unverified on a built bundle; fall back to it if the plist lacks the
  key). **A true Share Extension** (Skjald in the share sheet's top row) was evaluated and not built: it
  needs an `SkjaldShare` app-extension target, an App Group (`group.skjald.vaerksted.ai`) on both targets
  with a shared container for the hand-off, then a `skjald://import?...` URL to open the app (an
  extension cannot open its host reliably), plus extra signing profiles. App Groups are a capability a
  free Personal Team may refuse to provision, and a failure there breaks signing of the **main** target
  too, so the document-types route stays the default. Untested on a device (see docs/DEVICE_TESTING.md).
- **v5.1 additions** (handoff `design_handoff_skjald_v5/`, README "v5.1 additions"): import is a
  sheet that closes on Start, with a progress row at the top of the Home list
  (`contexts/ImportJobContext.tsx`, `ImportProgressRow.tsx`); the outcome write happens in the
  background. Recovery of a crashed recording is a card (`TranscriptRecovery`). Recording shows
  storage, hard-to-hear and two-hours notices (`recording_health.rs`, thresholds are guesses).
  Notifications: meeting reminder lead is Off / 5 / 10 / 15 min; on iOS reminders are local
  notifications **scheduled ahead** (48 h, cap 60) from the connected Google/Outlook calendars and
  refreshed on open, foreground, calendar change and setting change (`lib/calendarReminders.ts`);
  **Apple Calendar is read through EventKit** (`plugins/tauri-plugin-eventkit`, `src/eventkit.rs`,
  `services/appleCalendarService.ts`): read-only, iOS and macOS, no sign-in, the calendars on the device that count (the Mac side is `src/eventkit_mac.rs`, objc2-event-kit, plus the `personal-information.calendars` entitlement; it feeds the desktop reminder poller too),
  alongside Google and Outlook (`services/calendarEvents.ts` merges all three). **Which calendars count:** subscribed (sports, TV, holidays) and birthday calendars are off by default, events marked free, all-day, cancelled or declined are skipped; the person's toggles (Settings > Calendars > "Calendars to use", grouped by account) are an explicit override map `apple_calendar_overrides` in app preferences that always wins, so new calendars follow their kind (`eventkit_calendars`, `eventkit_set_calendar_included`; pure rule in `lib/appleCalendars.ts`, mirrored in `eventkit.rs` and Swift `CalendarSelection`). Both readers apply it, and the reminder store carries `excludedCalendarIds` / `includedCalendarIds` so the iOS background task filters the same way. Not tested against a real calendar. The permission is
  iOS's; "Turn off" only stops Skjald reading. **Background refresh (iOS, narrows the gap, does not
  close it):** a native `BGAppRefreshTask` (`skjald.vaerksted.ai.refresh`,
  `tauri-plugin-eventkit/ios/Sources/BackgroundReminderRefresh.swift`) runs with no webview, reads
  the next 14 days of EventKit via the shared `EventKitReader`, plans with `ReminderPlanner.swift`
  (a Swift port of `planReminders`: same ids, copy, 48 h horizon, cap 60, limit 20) and adds or
  cancels `UNUserNotificationCenter` requests under the same bare-id identifiers as the webview
  scheduler, so they never duplicate. It asks for a run >= 2 h out from itself, when the webview
  writes the store (`eventkit_set_reminder_config`, payload `buildReminderStorePayload`) and on
  entering background. **iOS decides if and when it runs** (a few times a day at best; not with Low
  Power Mode, Background App Refresh off, or after a force-quit) and `EKEventStoreChanged` does not
  wake a suspended app, so an event added while closed may still wait for the next open. It cannot
  see Google/Outlook (OAuth lives in the Rust core): the webview store tags ids `eventKitIds` /
  `otherIds`, and the native task cancels only ids it scheduled or that are EventKit-only, never
  `otherIds`; the webview scheduler, which sees every source, cancels any stale one. Registration
  is in `gen/apple/Sources/skjald/main.mm` before `ffi::start_app()` (**10th LOCAL MODIFICATION**,
  lost if `tauri ios init` regenerates it; the class is found by name like
  `SkjaldLiveActivityController`); Info.plist has `UIBackgroundModes: fetch` and
  `BGTaskSchedulerPermittedIdentifiers`. Test the planner with
  `frontend/scripts/test-reminder-planner.sh`. **Unverified on a device**; to trigger a run, pause the
  app in Xcode's debugger and run `e -l objc -- (void)[[BGTaskScheduler sharedScheduler]
  _simulateLaunchForTaskWithIdentifier:@"skjald.vaerksted.ai.refresh"]`; the last result is in
  `UserDefaults` key `skjald.reminders.lastRefresh`. Writing outcomes back into events is not built. **Record knows its meeting:** events carry a stable `id` (EKEvent
  `eventIdentifier`; Google/Graph event id), a `source` and, after `mergeDuplicateEvents`, the losers' ids in `alsoIds`.
  The reminder's `extra` (strings only, the plugin's is `[String: String]`) holds `meetingLink`, `eventId`, `source`,
  `title`, `start` and `attendees` (JSON array, <= 8 names x 40 chars), built by `buildReminderExtra`
  (`lib/reminderRecordTarget.ts`) and its Swift twin `ReminderExtra` (`ReminderPlanner.swift`; pinned by both tests).
  Record (`hooks/useMeetingReminderRecord`, IosShell and the iPad) and the Home Today pill set
  `nextRecordingTarget`; `useRecordingStart` takes it once: title from the event, `recordingSession.calendarEvent`
  and `calendarAttendees` (seed the consent list), and `recording_set_calendar_event` tells the core, which writes
  `meetings.calendar_event_id` / `calendar_source` and `metadata.json` when the take is saved (`api_save_transcript`),
  exposed as `SessionView.calendarEvent`. Mac banner: the poller passes the link (with attendees) to `show_calendar_reminder`.
  **Attendees name the speakers:** the other attendees (never the person) are stored as JSON in `meetings.calendar_attendees`
  (`CalendarEventLink.attendees`, also in `metadata.json`; `recording_set_calendar_event` takes `attendees`) and arrive as
  `SessionView.calendarEvent.attendees`. The rename dialog on Outcome offers them as one-tap "From the invite" names
  (`components/session/speakerNames.ts`: names no other speaker has first, "You" never); a tap saves like typing. Only with
  exactly two speakers (the recording person's `speaker-me` and one unnamed voice) and exactly one other attendee does
  Outcome ask "Is this {Name}?" (Yes / No, never auto-applied, "No" is remembered on the device). Erasure scrubs the
  list (`privacy/erasure.rs`; a scrubbed entry is not offered). Older meetings, with no stored list, still fall back to
  the connected calendar's first names. The correct-a-line dialog only picks among existing speakers and has no naming field; naming happens in "Who is this?" (`SpeakerDialog.tsx`), opened from the Outcome chips or, with Hear it and chips for the speakers already in the meeting, from the speaker name over a transcript line (`LineSpeakerDialog.tsx`, `planAssign`).
  **Cold launch:** the notification plugin drops an action with no JS listener yet and never sent `extra`, so
  the vendored plugin (`vendor/tauri-plugin-notification-2.3.3`, local patch) now sends `extra` and also stores the last
  Record tap in `UserDefaults` (`skjald.reminders.pendingAction`), which the webview collects on mount through
  `eventkit_take_pending_reminder_action`. Unverified on a device. A recurring event's occurrences share one
  `eventIdentifier`; the session's start time tells them apart. Mac: banner with Record / Not now, template menu-bar icon
  (`scripts/generate-menubar-icons.mjs`, `src-tauri/icons/menubar/`), dot while recording. To do
  items carry an optional owner (`split_owner`). iPhone Send is a 240 px glass popover. Accessibility
  pass: dim text is `#9189B0` / `#6A6484`, 12 px minimum, 2 px cyan focus ring. Dynamic Type: every font
  size is **rem** (`text-[0.875rem]`, the named sizes in `tailwind.config.js`, the CSS in `globals.css`; never
  write `text-[Npx]` or `fontSize: 14`, `tests/config/dynamic-type.test.ts` fails). On iPhone/iPad
  `DYNAMIC_TYPE_BOOT_SCRIPT` (`lib/dynamicType.ts`, run pre-paint and on focus/visibility/pageshow/resize)
  measures `font: -apple-system-body` (17 px at the default), sets `--dt-scale` (clamped 0.9 to 3.2, AX5 is
  3.1) and `html.dynamic-type` makes the root `16px * scale` (plus `dt-large` from 1.3x); desktop and Mac never
  get the class, so they stay at 16 px. **Tailwind spacing is px** (`pxSpacing` in `tailwind.config.js`, same
  values at 16 px), so only text grows: controls with text use `min-h-*` + padding, never a fixed `h-*`;
  chrome that cannot grow caps its font with `text-[length:min(0.8125rem,13px)]`; the classes the boot script
  adds are in the Tailwind `safelist` (without it the rule is purged and nothing scales). Rendered at 1, 2 and
  3.1x in a browser (Home, session tabs, Settings); **WKWebView's real behaviour is unverified on a device**.
- **Plan / Skjald Cloud** is UI only behind `ENABLE_SKJALD_CLOUD` (off): there is no backend
  (accounts, metering, sync, cloud model) in the app itself; the service is `cloud/`. The UI depends on
  the `PlanService` interface; see the In-App Purchase note below for the iOS implementation.
- **Where the cloud client lives now (native-app merge).** The Tauri-free client is `skjald-core/src/cloud/`
  (`processing` contract and Process-on resolution, `client` HTTP + `UploadTransport`, `account`, `outcomes`,
  `run` connection / `store_outcome`, `speakers`, `store` line storage, `upload` answer reading, `jobs` the whole
  job runner: start / resume / cancel / poll, the `cloud_jobs` table as `jobs::pending`, with their tests);
  `src-tauri/src/cloud_*.rs` and `record_flow/cloud_process.rs` are thin wrappers (commands, `AppHandle` to `JobEnv`).
  The cloud migration is `skjald-core/migrations/20261002100000_add_cloud_jobs.sql`. What only a host can do is injected
  through `cloud::seams`: the upload transport (iOS: the background URLSession), the push token, the pending-job poll
  and adoption of an upload after a relaunch (`BackgroundUploads`), the app version for `X-Skjald-Client` (426 rule),
  the language preference. Tauri registers them in `lib.rs` setup (`cloud_upload_ios::seam::register_seams`, iOS only,
  **unverified: not built for iOS here**); the SwiftUI app through `skjald-ffi/src/cloud.rs` (`CloudUploader`,
  `CloudPushTokenProvider`, `cloud_set_client_version`, `cloud_set_uploader`). Sign in with Apple and the StoreKit
  signed transaction are plain arguments (`cloud_sign_in_apple`, `cloud_register_entitlement`). The core's own flows
  route to the cloud when it is chosen and connected: `outcome::write_outcome`, `importing`, `recording::session`
  (`RecordingEngine::set_cloud_mode`, `cloud_arm_recording`) and the FFI `transcribe_rest`. Cloud "transcribe again" is in the core
  (`cloud::jobs::start_retranscribe`, routed by the FFI `retranscribe`; keeps no `cloud_jobs` row, replaces the lines through
  `store::replace_all_lines` so corrections follow). **Not ported to the core:** the "stop in the background" deferral of recording.
- **Process on: Device / Cloud** (`src-tauri/src/cloud_processing.rs`, `cloud_client.rs`, `cloud_account.rs`,
  `cloud_run.rs`, `cloud_outcomes.rs`, `record_flow/cloud_process.rs`, `audio/cloud_speakers.rs`,
  `cloud_upload_ios.rs`, `cloud_apple_ios.rs`, `cloud_push_ios.rs`; UI in `services/cloudService.ts`,
  `lib/cloudState.ts`, `settings/pages/{CloudPage,CloudSignInRows,CloudUsageRows,CloudDevPanel,ProcessOnPage}.tsx`,
  behind `ENABLE_SKJALD_CLOUD`). Device is the default. The service is `cloud/` (below). Cloud takes effect only
  when chosen **and** a service address and a session exist; `effective()` resolves it to Device otherwise, so the
  processing record and the privacy sentences (`settings/privacy.ts`, pinned by tests) never claim Cloud when audio
  stays here.
  - **Accounts** (contract v3, `cloud/docs/contract-v3.md`): people sign in with Apple (iPhone/iPad, a paid team's
    capability) or an emailed 6-digit code (everywhere); a subscription and a trial belong to the account and work on
    every device. The session token is in settings (`cloud_session_token`, kind `session`; a pasted beta key is kind
    `static`, never cleared, 403 on `/v1/me` reads as "beta"). A 401 clears the session (`SignInRequired`); 426 is
    `UpgradeRequired`; 402 is `NoPlan`/`QuotaExceeded` and the messages speak of **words**. `api_cloud_status` never errors
    (offline = cached + `stale`). Every request sends `X-Skjald-Client: ios|macos/<version>` (`client_header()`).
    Commands: `api_cloud_status`, `api_cloud_sign_in_apple`, `api_cloud_email_start|verify`, `api_cloud_sign_out`,
    `api_cloud_delete_account`, `api_cloud_register_entitlement`, `api_cloud_cancel_job`, `api_cloud_resume_pending`,
    and for testers `api_set_cloud_service_url`, `api_set_cloud_connection`, `api_cloud_dev_sign_in`.
  - **Record flow**: in cloud mode recording is **record only** (no model, no live transcript; `recording-started` and
    `-stopped` carry `cloud: true`). `api_save_transcript` (with the take's `summaryLanguage`) starts
    `cloud_process::start_job`: upload (a native background `URLSession` on iPhone), the job id is stored in `cloud_jobs`
    at once, the result is stored idempotently (lines, speakers, the outcome as the markdown the local writer produces,
    tagged `"source":"cloud"`) and the service copy is deleted only after that. `resume_pending` runs at launch, on
    foreground and on a silent push (`cloud-push-received`), so a locked phone is fine. A failure keeps the audio and
    stores a reason; retry re-sends the whole file. "Write it up again" is `POST /v1/outcomes`. Cancel:
    `api_cloud_cancel_job`. **Speakers**: the service returns speaker turns and one embedding per speaker; the device
    matches them with its own voice prints (`audio/cloud_speakers.rs`, same threshold as the local pipeline, honours
    "Remember voices") and skips on-device diarization for cloud meetings. Voice prints never leave the device.
  - **iPhone native layer** (`tauri-plugin-recording-session`: `CloudUploader`, `CloudAppleSignIn`, `CloudPush`,
    `CloudBackgroundPoll`; StoreKit passes `appAccountToken` and returns the JWS). Sign in with Apple and push need the
    paid developer program: the **12th LOCAL MODIFICATION** picks the entitlements at `xcodegen generate` (default: the
    empty file, so a free Personal Team still signs; `SKJALD_PAID_TEAM=1` adds `applesignin` and `aps-environment`).
    Without them Sign in with Apple says "not available in this build" and push is skipped; email sign-in works. The
    background poll keeps the session token in the Keychain and posts one local "Your meeting is ready".
  - **Internal testing**: `docs/CLOUD_INTERNAL_TESTING.md`, `frontend/dev-cloud.sh`, the developer panel
    (`NEXT_PUBLIC_SKJALD_CLOUD_DEV=1`); `SKJALD_CLOUD_URL` is compile-time and does not reach the Xcode build, so on
    iPhone type the address into the panel.
  - **Gaps**: cloud speaker names rely on voice prints already on the device; Sign in with Apple is not revoked when an
    account is deleted (Apple requires it); `CloudError::JobGone` comes from a 404/410 on a job route; the site (index, da, sv) no longer claims
    sync between devices or a larger model (sync is designed, not built: `docs/CLOUD_PRIVACY.md`); for a Cloud meeting the announcement shows an English Cloud line and hides the region sentence (CPO ruling 2026-11-01, `HIDE_REGION_TEXT_FOR_CLOUD` in `consentWording.ts`), while Device meetings keep the region wording ("stays on my machine"); Danish, German and French Cloud lines wait for counsel and a native speaker.
- **Sign in with Google (account).** Third way in beside Apple and the emailed code, every platform (`api_cloud_sign_in_google`,
  `cloud_account.rs`; row in `CloudSignInRows`). It reuses the calendar's Google OAuth client and flow (desktop loopback listener,
  iOS `ASWebAuthenticationSession`) but asks for `openid email` only (`build_sign_in_url`: no calendar scope; `access_type=offline` and
  `prompt=select_account consent` so Google sends a refresh token, which `remember_google_refresh_token` keeps in the settings table
  as `cloud_google_refresh_token` on the device only and `delete_account` revokes at Google; the service never receives it) and sends the ID token plus the nonce to `POST /v1/auth/google` (`cloud/src/googleSignIn.ts`), which checks
  signature (RS256 only), issuer, `aud` in `GOOGLE_CLIENT_IDS` (Desktop **and** iOS client ids), expiry and nonce. A **verified**
  address joins the email-code account (`accounts.google_sub`, migration 120); an unverified one, or one held by another Google
  identity, gets an account with no email. A JWKS fetch failure is 503, not 401. Calendar stays a separate grant, so signing in never asks
  for it. Own lock (`CalendarOAuthState::try_lock_sign_in`). **Native SwiftUI app:** "Continue with Google" on `AccountSignInPage`
  (`AccountViews.swift`) uses the calendar's `CalendarWebAuth` sheet and the core's `cloud_google_begin_sign_in` /
  `cloud_google_complete_sign_in` (`skjald-core/src/cloud/google_sign_in.rs`, FFI in `skjald-ffi/src/cloud.rs`), with the
  Info.plist `SkjaldGoogleClientId` (the iOS client). **Not verified:** a real Google round trip, an Xcode build of the Swift change,
  the Tauri iOS branch (`cfg(target_os = "ios")`), Google revocation on account deletion against a real Google account (the refresh token is kept and revoked in code, tested only against a mock; accounts that signed in before this have no key, and the revoke also ends a calendar connection made with the same Google account).
- **`cloud/` (Skjald Cloud service)**: Hono + Zod OpenAPI + Postgres + ffmpeg + OpenRouter; Contract: `cloud/docs/contract-v3.md` (single source of truth; mirrored in `cloud_processing.rs`).
  - **Jobs**: audio is cut at silences, transcribed in parallel, stitched; audio is deleted when transcription ends;
    results expire after 24 h and only the **content** is purged: the row stays as the usage ledger (13 months).
    Models by language: `TRANSCRIBE_ROUTES` (`routes.ts`); hviske is **not** used (CC BY-NC, gated).
  - **Accounts and billing**: `auth.ts`, `accounts.ts`, `mailer.ts` (Resend), `appleSignIn.ts`; usage is counted in
    **words** (`usage.ts`, `tiers.ts`: placeholders trial 10k once, starter 100k, plus 300k, pro 1M per month, mapped from
    products by `APPLE_PRODUCT_TIERS`), reserved at submit and trued up at `done`; subscriptions are the service's
    (`subscriptions.ts`, `POST /v1/apple/notifications` V2, `PUT /v1/entitlements/apple`). **Real Apple verification has
    never run against Apple-signed data.** Static `API_KEYS` bypass all of it.
  - **Runtime**: `WORKER_CONCURRENCY` jobs per instance; a job belongs to the instance that holds its audio
    (`INSTANCE_ID` must be stable per replica); cancel; `X-Skjald-Api: 3` and `MIN_CLIENT_VERSIONS` (426).
    Diarization (`diarize*.ts`) runs sherpa-onnx in a child process with the app's own models (about 0.5 CPU-seconds per
    audio second, ~1 GB per 10 min: the real capacity limit); push (`push.ts`, `apns.ts`) is content-free.
    **Developer sign-in** (`DEV_LOGIN=1`) is open only on `NODE_ENV=development`; elsewhere it needs `DEV_LOGIN_EMAILS`.
  - Migrations are append-only, per area (`src/migrations/*`: accounts 100s, billing 200s, runtime 300s, push 350s,
    diarize 400s). Tests: `cd cloud && pnpm test` (embedded Postgres, no Docker; files run one after another; the
    worker's diarizer is off in tests via `vitest.config.ts`). Deploy: `cloud/Dockerfile`, `docker-compose.prod.yml`
    (Coolify), runbook `cloud/docs/DEPLOY.md` (incl. "First test with named testers"), observability in
    `cloud/deploy/observability/`, CI `.github/workflows/cloud-*.yml`. Eval harness: `cloud/scripts/eval/`.
  - **Verified**: unit/e2e suites; real OpenRouter on synthetic speech ($0.08-0.13 per audio hour); the client against a
    local service; Swift typechecks; a signed iPhone build is being tried. **Not verified**: a real meeting, the Docker
    image and any Linux run (incl. sherpa-onnx), a Coolify deploy and the workflows, real Apple verification and push,
    anything on a device, the new UI visually. Legal sign-off on `docs/CLOUD_PRIVACY.md` and the policy is pending.
- **Privacy tools** (`src-tauri/src/privacy/`): the erasure request scrubs stored text, not an
  overlay, and honours legal holds; the receipt never stores the searched name. The app does
  **not** encrypt its own data (plain SQLite), so the processing record only says "encrypted at
  rest" when the OS is verified to (FileVault on Mac; on iPhone/iPad a passcode is
  set per LAContext **and** `data_protection.rs` read the `completeUntilFirstUserAuthentication` class back on
  the app data tree, skipping `models/`; no passcode is a stated `false`: "Set a passcode so iOS can
  encrypt..."). The class is deliberately not `complete` (recording continues while locked). Backups are
  unchanged (exclusion would lose data on restore) and app-level encryption (SQLCipher) is evaluated and
  deferred: see `docs/ENCRYPTION.md`. Not tested on a device (`docs/DEVICE_TESTING.md` section 10).
  **Voice prints:** naming a voice stores a voice print (a speaker embedding) on the device and
  `diarization.rs` matches it in later meetings, so speaker names ARE remembered across meetings
  (the earlier "one meeting, never matched" wording was wrong and is gone). Settings › Privacy › Voices
  has a **Remember voices** switch (`voice_privacy.rs`, `remember_voices`, default on, in
  `app_preferences.json`) that gates enrolment and matching, and **Forget all voice prints**
  (`forget_voice_prints`: all samples and averaged prints, names and lines stay). "Remove a person" and
  "Delete everything" already delete prints. Voice data stays with voices someone named:
  a new, unnamed voice gets a stored sample but **no averaged voice print**, so it is never matched in
  later meetings; naming it activates that sample (`voiceprint::activate_stored_sample`; the audio is
  already deleted by then); unnamed voices' samples are purged after 30 days or once their meeting is
  gone, and any legacy print on a "Speaker N" voice is cleared (`SpeakerEmbeddingsRepository::purge_unnamed`).

**In-App Purchase (Skjald Cloud).** Apple requires In-App Purchase for a digital subscription
sold inside the iOS app, so the Skjald Cloud plan is bought through StoreKit 2. This is
**purchase plumbing only**: there is no Cloud backend (accounts, sync, larger model, word
metering). **`ENABLE_SKJALD_CLOUD` stays off until one exists** - turning it on sells a plan
whose features are not there. Off, the webview asks StoreKit for nothing (the plugin's
`Transaction.updates` listener still starts at launch, harmlessly).

- `tauri-plugin-storekit` (Swift compiled by its `build.rs`, no `packages:` entry, like
  `tauri-plugin-recording-session`), `src/storekit.rs` (commands `storekit_*`, `storekit-event`,
  `{ supported: false }` off iOS) and `src/services/storeKit*.ts`. iPhone and iPad only; the Mac
  DMG has no payment route and uses the dev stand-in under the flag.
- Entitlement is StoreKit's on-device JWS verification only; nothing is checked server-side. A
  refund or revocation is seen when StoreKit reports it, i.e. while the app runs.
- The product id is `SKJALD_CLOUD_PRODUCT_ID` in `storeKitPlanService.ts` (`3002`, matching
  `gen/apple/Skjald.storekit`; whether it matches App Store Connect is not verified). The paywall's Terms of Use link in
  `components/settings/plan.ts` is Apple's standard EULA, because skjald.app has no Terms page (it 404s); replace it
  once Skjald's own terms are published. The Privacy Policy link is `https://skjald.app/privacy`.
- **Testing**: build with `NEXT_PUBLIC_SKJALD_CLOUD=1` and Run from Xcode; the scheme's StoreKit
  configuration (LOCAL MODIFICATION 9) supplies a 49 DKK monthly product, and Xcode's Debug >
  StoreKit > Manage Transactions can expire, refund or approve Ask to Buy. TestFlight builds
  use a Sandbox Apple Account (App Store Connect > Users and Access > Sandbox).
- **Personal Team**: the local `.storekit` route needs no App Store Connect. What we do not
  know: whether a free Personal Team build can talk to the sandbox or real store on a device.
  Products only exist once the owner has set them up in App Store Connect, which needs the paid
  Apple Developer Program, and Apple's capability table lists In-App Purchase as a paid-program
  capability; not verified on the iPhone SE.
- **Owner, in App Store Connect**: the Paid Applications agreement (with tax and banking), the
  app record for `skjald.vaerksted.ai`, a subscription group with the monthly product (id and
  price as above), its localized name and description, a review screenshot of the paywall, and
  the privacy policy URL.

**Apple Watch capture (spike, branch `enhance/watch-capture`).** The watch records and queues
audio and never transcribes (handoff README §7). `gen/apple/SkjaldWatch` is a native SwiftUI
watchOS target (**LOCAL MODIFICATION 10** in `project.yml`): it records
AAC (16 kHz, mono, 32 kbps) in one-minute chunks, queues them, and sends each chunk with
`WCSession.transferFile`. **watchOS has no `AVAssetWriter`/`AVAssetExportSession`**, so the
watch cannot join chunks; the phone does. `tauri-plugin-watch-capture` receives the chunks,
joins them into `WatchInbox/<id>.m4a`, and Rust (`watch_capture.rs`) imports the file through
the ordinary import pipeline, sets `meetings.source = 'watch'`, stores the markers, and only
then acknowledges (by `transferUserInfo`) so the watch deletes its copy. The watch's id is
written with the meeting in the same transaction (`meetings.watch_id`, unique; `ImportOrigin`
in `audio/import.rs`), so a repeat finds its session and only redoes the idempotent steps
(markers, acknowledgement). A failure before the acknowledgement leaves the file for the next
launch. Home shows a WATCH tag. **Verified:** iOS
`cargo build`, the plugin's Swift and the watch app typecheck against the iOS / watchOS SDKs,
Rust unit tests. **Not verified, needs a paired watch:** signing on a free Personal Team, WatchConnectivity end to end, and
background recording with the wrist down: the watch app declares `UIBackgroundModes: audio` and no
HealthKit (the earlier HKWorkoutSession keep-alive was removed: HealthKit is for health and fitness,
and App Review may reject it otherwise). If watchOS cannot hand the microphone back in the
background after an interruption, the recording waits (`InterruptionPolicy`: a "Recording paused"
notification, Resume on return, saved as it is after 10 minutes). Whether `audio` really keeps a long
recording alive is **unproven until the 30 to 60 minute wrist-down test** in `docs/DEVICE_TESTING.md`. The watch app is **not an Xcode target dependency**: `tauri ios build` passes `-sdk iphoneos`,
which forces every target onto the iOS SDK, and WatchKit does not exist there. Instead a
"Build and embed the watch app" script phase on `skjald_iOS` runs its own `xcodebuild -sdk
watchos` (clean environment, unsigned when the outer build is) and copies the result into the
bundle's `Watch/` folder; device builds only. Verified: the archive contains a WATCHOS
binary, and a signed IPA carries all three bundles under one team. **Run `xcodegen generate`
with `APPLE_DEVELOPMENT_TEAM` set**: the extension and watch targets take their team from it
at generate time (the tauri CLI only writes it into the app target), else signing fails with
"requires a development team".

**The watch app is embedded from 1.1**: `SKJALD_EMBED_WATCH: "YES"` in `project.yml` (set it to `NO` to make the
"Build and embed the watch app" phase a no-op). The wrist-down test in `docs/DEVICE_TESTING.md` has not passed yet; run it
before submitting. Re-run `xcodegen generate` after changing the flag.

**Watch v5.1 (on top of the spike).** *Watch app* (`SkjaldWatch/`): the four queue screens and
Recording follow the prototype (`ContentView.swift`; Ready is driven by the phone's
`outcomeReady` userInfo, sent by `watch_capture.rs` on `outcome-written` for a watch session).
`Routing.swift` is the send-now / cloud-direct / queue rule; **direct cloud upload is not
implemented** (no cloud client; `Routing.directUploadImplemented` is false and it queues).
`Consent.swift` + `RecordFlow.swift` are the wrist's announce / strict flow: where the region is
strict the gate shows whatever Announce says, like the phone's `announcementRequired`. "Ask on
iPhone" sends `consent_request` (needs the phone app running); the webview shows its participant
card and answers `watch_consent_progress`; the record carries `consentRequestId`/`announcedAtMs`
so the session gets a consent record naming who agreed. `Launcher.swift`: complication URL
`skjaldwatch://record`, the Action button `StartRecordingIntent`, and the mirrored reminder's
Record action (categories `meeting-reminder-call|room`, actions `record|dismiss`, same ids as
`lib/calendarReminders.ts`). *Complication* (`SkjaldWatchComplication/`, **LOCAL MODIFICATION 11**,
a dependency of SkjaldWatch): circular, rectangular, inline; next meeting travels through the App
Group `group.skjald.vaerksted.ai.watch` (unverified on a Personal Team; without it the
rectangular one just says "Tap to record"). *Phone*: the plugin also carries settings
(`setContext` -> application context), `status`, `consentProgress`, `notifyOutcomeReady` and a
Handoff continuation for "Open on iPhone" (`NSUserActivityTypes` in `Info.plist`; the delegate
method is added at runtime and is **not verified on a device**). Rust commands: `watch_status`,
`get/set_watch_settings`, `watch_sync_state`, `watch_consent_progress`; events
`watch-consent-requested|cancelled`, `watch-open-session`. Pure Swift rules run with
`frontend/scripts/test-watch-logic.sh`.

**System integration (iOS app).** The Live Activity is v5 (pink RECORDING, bars, Stop; there is no Mark any more;
compact pill = three bars + timer). Start, Stop and the Shortcuts
all go through `SkjaldSystemAction` (`gen/apple/Shared`), which also parks the kind in
`UserDefaults` so a cold launch is not lost; the recording-session plugin turns it into
`recording-session-event` kinds `start_requested`, `stop_requested`,
`send_last_requested`, and the core keeps the start/send ones for a minute
(`recording_session_take_pending_actions`). `Sources/skjald/SkjaldShortcuts.swift` is the
App Shortcuts provider; the iOS 18 Record `ControlWidget` is in the Live Activity extension,
availability-guarded (deployment target stays 16.4). Web wiring (all mounted, none duplicated): `useRecordingSessionBridge` (called once by `IosShell` on iPhone or `DeskShell`
elsewhere, never both) runs `useWatchSync` and `useSystemActions` (start / send-last / ask; stop is the core's) and the
`watch-open-session` listener; `WatchConsentCard` (mounted once in `app/layout.tsx`) uses `useWatchConsentRequests` for
`watch-consent-requested|cancelled`. Settings > Apple Watch (`AppleWatchPage`, group `watch` in `settings/model.ts`) needs
the `appleWatch` flag (from `useSettingsFlags`: `watch_status` says paired, so it is never faked) **and** the iPhone
(`settingsFeature('appleWatch')`). Off iOS `watch_status` reports nothing paired and the other calls are no-ops.
WatchConnectivity end to end is **unverified: it needs a paired watch**.

**App icons.** Two separate defects here, and the second masked the first.

`tauri ios init` does **not** use `bundle > icon` from `tauri.conf.json` - it copies its own
template's asset catalog, so a freshly initialised project carries the *Tauri logo* PNGs.
And because it also omits `ASSETCATALOG_COMPILER_APPICON_NAME` (see LOCAL MODIFICATION 4
below), `actool` compiled the catalog to nothing and the app shipped with **no icon at
all** - iOS drew its blank default. Fixing the setting alone would have shipped the Tauri
logo; fixing the PNGs alone would have shipped nothing. Both are needed.

**v5: the icons are now drawn by `frontend/scripts/generate-app-icons.mjs`** (no dependencies;
opaque colour-type-2 PNGs, so the alpha problem below no longer applies to the iOS set). It
writes the AppIcon catalog (default + iOS 18 dark and tinted at 1024, and all legacy sizes) and
the masters in `src-tauri/icons/appearances/`; the desktop set comes from
`npx tauri icon src-tauri/icons/appearances/desktop-1024.png -o <scratch dir>` with the
files that already exist in `icons/` copied over (`icon.icns` also becomes `app_icon.icns`).
The "Light" variant has no iOS slot and is a master only.

The v4 way, kept for reference. Regenerate the real icons with:

```bash
cd frontend && npx tauri icon src-tauri/icons/icon_512x512@2x.png --ios-color '#000'
```

`icon_512x512@2x.png` is the only source at the 1024x1024 iOS requires (`icon.png` is 512).
`--ios-color` matters because iOS icons cannot be transparent and the source is a black
rounded square on alpha; `#000` fills the corners to match, letting iOS apply its own
squircle mask. Note the command also rewrites `icons/icon.icns` (unreferenced -
`tauri.conf.json` uses `app_icon.icns`) and creates `icons/android/` and `icons/64x64.png`;
none of that is wanted here and it was reverted.

*Alpha:* `tauri icon` writes PNG colour-type 6 (RGBA), and **App Store Connect rejects app icons with an
alpha channel**. The iOS AppIcon set in `gen/apple/Assets.xcassets` is now RGB (colour-type 2, from
`generate-app-icons.mjs`), so that no longer applies to it. The desktop icons in `src-tauri/icons/` (and
`appearances/desktop-1024.png`) are still RGBA, which is fine for the DMG and Windows/Linux builds.

**Known gotchas when extending this:**

- A **build script compiles for the host, not the target**. `#[cfg(target_os = "macos")]` in
  `build.rs` is true when cross-compiling to iOS on a Mac - which previously linked `Cocoa`,
  an AppKit framework absent from iOS. Key off `CARGO_CFG_TARGET_OS` instead.
- `sherpa-onnx-sys` emits `libc++`/Foundation link flags only for `linux`/`macos` (its match
  falls through to `_ => {}` on iOS). In practice this never bit: `ort-sys` keys the same
  flags off `target_triple.contains("apple")`, which is true for `aarch64-apple-ios`, and
  both crates are always in the graph together. Nothing was added to `build.rs`. If ort is
  ever dropped, this becomes a real gap.
- **`cargo:rustc-link-lib` does not reach the Xcode link.** rustc emits no
  `LC_LINKER_OPTION` autolink records for the Rust objects in a `staticlib`, and Xcode links
  `libapp.a` with only the frameworks named in `project.yml`. `Accelerate` (ggml's `vDSP_*`
  and `cblas_sgemm$NEWLAPACK$ILP64`) had to be added via `bundle > iOS > frameworks` in
  `tauri.ios.conf.json`. AVFoundation/AudioToolbox/CoreML/`libc++` happen to resolve anyway
  (clang++ driver, `-fobjc-link-runtime`, and autolink records in the C/ObjC objects), so
  the *only* reliable signal is a real link - add frameworks in response to undefined
  symbols, not by guessing.
- **`tauri ios init` will not overwrite an existing `gen/apple/project.yml`.** Config changes
  under `bundle > iOS` (frameworks, `minimumSystemVersion`) silently do nothing on a re-init,
  even with an explicit `-c`. Delete `frontend/src-tauri/gen/apple/` and re-init to apply -
  but see the next entry first, because that also discards the hand-edits.
- **`gen/apple/project.yml` carries thirteen LOCAL MODIFICATIONS** (all marked in the file), and
  regenerating the directory loses them. After any regenerate, re-apply them and run
  `xcodegen generate` in `gen/apple`:
  1. The "Build Rust Code" phase stages the ONNX libraries itself. **Exporting
     `ORT_LIB_LOCATION` / `SHERPA_ONNX_LIB_DIR` in your shell does not work through the
     tauri CLI** - it spawns xcodebuild via cargo-mobile2's curated `Env`, which drops
     arbitrary variables (verified with a probe: they arrive empty, while
     `IPHONEOS_DEPLOYMENT_TARGET` survives only because it is an Xcode *build setting*).
     Only build settings and what the phase sets itself reach the Rust build.
  2. `buildPhase: none` on the `Externals` source path. Without it xcodegen treats the
     `libapp.a` there as a *resource* and Xcode copies it into the app bundle - 484 MB of
     dead weight in a debug archive, on top of it already being linked properly via the
     `- framework: libapp.a` dependency.
  3. No `DEVELOPMENT_TEAM` (see signing above).
  4. `ASSETCATALOG_COMPILER_APPICON_NAME: AppIcon`. Without it `actool` compiles
     `Assets.xcassets` to nothing - both `assetcatalog_output/{thinned,unthinned}`
     come out empty, no `Assets.car` reaches the bundle, no `CFBundleIcons` is
     written, and iOS shows the blank default icon. Neither `tauri ios init` nor
     xcodegen sets it. The build succeeds either way, so the only symptom is a
     missing icon - verify with `ls <app>/Assets.car` after a build.
  5. The in-house `tauri-plugin-web-auth` Swift package (`packages:` + dependency).
  6. *(Retired.)* `tauri-plugin-recording-session` (AVAudioSession interruptions, the Live
     Activity relay, the share sheet, the on-device model bridge) needs **no** `packages:`
     entry: like the notification plugin, its Swift is compiled by the plugin's `build.rs`
     and arrives inside `libapp.a`. Adding one breaks the build - both local packages sit in
     a directory named `ios`, SwiftPM derives a local package's identity from that name,
     and xcodebuild fails with `multiple references with the same GUID
     'PACKAGE:.../tauri-plugin-web-auth/ios::MAINGROUP'`. Its events reach the webview by
     long-poll - Rust calls `nextEvent` from a thread and re-emits `recording-session-event`
     (`src/recording_session.rs`) - so no capability entry.
  7. The **`SkjaldLiveActivity` widget extension** (iOS 17+, `gen/apple/SkjaldLiveActivity/`)
     plus `gen/apple/Shared/SkjaldRecordingActivity.swift` (the ActivityAttributes and the
     Stop `LiveActivityIntent`), compiled into both the app and the extension. The app side
     is `Sources/skjald/SkjaldLiveActivityController.swift`, which the plugin instantiates by
     name (`NSClassFromString`) because ActivityKit types can't live in the plugin package.
     ActivityKit/AppIntents are weak-linked (Live Activity buttons need iOS 17). The extension's
     Info.plist is generated and gitignored. `UIBackgroundModes: audio` and
     `NSSupportsLiveActivities` live in the tracked `frontend/src-tauri/Info.plist`.
  8. **`llama.framework`** (the on-device outcome model): the "Stage llama.framework"
     prebuild phase, device-only `FRAMEWORK_SEARCH_PATHS` / `OTHER_LDFLAGS: -framework
     llama`, `EXCLUDED_SOURCE_FILE_NAMES` for the Simulator, and the "Embed llama.framework"
     post-build phase that copies and signs it into the app. The app-side Swift is
     `Sources/skjald/SkjaldLlamaGenerator.swift`.
  9. **`storeKitConfiguration: Skjald.storekit`** on the app target's `scheme:`, so a run
     from Xcode buys the Skjald Cloud subscription against Xcode's local fake App Store (see
     "In-App Purchase (Skjald Cloud)"). The file is `gen/apple/Skjald.storekit` (tracked, not
     in `sources:`, so it is not bundled). It does not apply to an IPA installed with
     `devicectl`. XcodeGen was not installed when this was added, so the `scheme:` key is
     from its docs and unvalidated; if `xcodegen generate` rejects it, set the file by hand
     under Product > Scheme > Edit Scheme > Run > Options > StoreKit Configuration.
  13. **`SkjaldBroadcast`, the ReplayKit broadcast extension** (other apps' audio; see
     `docs/IOS_SYSTEM_AUDIO.md`), in its own `project.broadcast.yml` that `project.yml` includes
     **only with `SKJALD_BROADCAST=1`** at `xcodegen generate`. It adds the extension target, the
     App Group `group.skjald.vaerksted.ai` on app and extension, and the embed dependency. Off by
     default because whether a free Personal Team can provision an App Group is unverified and a
     refused capability breaks signing of the main target too. The always-on part is a weak
     `ReplayKit.framework` link on the app.
- **`gen/apple/skjald_iOS/Info.plist` is written by two tools and is therefore untracked.**
  xcodegen generates it from `project.yml`'s `info.properties`; the *tauri* CLI then merges
  in the privacy usage strings from `frontend/src-tauri/Info.plist` (the tracked source of
  truth). So `xcodegen generate` alone produces a plist with **no
  `NSMicrophoneUsageDescription`**, and the app would be killed on first mic access - the
  next `tauri ios build` restores it. Never hand-edit the generated copy; edit
  `frontend/src-tauri/Info.plist`.
- **`cidre` on iOS is built with `default-features = false`** (see its entry in
  `src-tauri/Cargo.toml`). Its default `full` feature compiles every framework binding at the
  iOS 18 API level, and the final Xcode link then failed with ~100 undefined symbols
  (VideoToolbox, AVKit, WatchConnectivity, Security OIDs, its own UIKit shims) - invisible to
  `cargo build`. Two symbols remain referenced by the AVFoundation bindings we do use but are
  absent from the iOS SDK; `audio/encode_ios.rs` defines placeholders for them
  (`link_shims`). Remove those when cidre is bumped past rev a9587fa. macOS keeps `full`.
- **rustc cannot read Mach-O universal archives.** Three of the four upstream iOS archives
  are `cafebabe` wrappers - including the device ONNX Runtime, which is universal around a
  single arm64 slice - and building the staticlib fails with
  `failed to add native library ...: Unsupported archive identifier`. The staging script
  thins them with `lipo -thin`.
- **A `staticlib` bundles native static libs by copying every member**, unconditionally.
  Aliasing all twelve sherpa component names onto the one merged archive links fine (a
  linker pulls each member once) but put ~240 MB of duplicate objects into `libapp.a`; the
  eleven non-primary names are now empty `!<arch>` archives instead.
- **The deployment target is iOS 16.4**, not Tauri's 14.0 default. `llama.framework` needs
  16.4 (above); the bundled ONNX Runtime alone would need 15.1. It is set in
  `gen/apple/project.yml`, `tauri.ios.conf.json` and CI's `IPHONEOS_DEPLOYMENT_TARGET`, and
  `tests/config/ios-versions.test.ts` keeps them (and the app/extension versions) in step.
- `whisper-rs-sys` does not declare `rerun-if-env-changed` for `IPHONEOS_DEPLOYMENT_TARGET`,
  so its cmake build keeps stale objects (targeting the SDK's 26.5) after the target
  changes. `cargo clean -p whisper-rs-sys --target aarch64-apple-ios` to force it. Xcode
  exports the variable itself, so this only bites hand-run cargo builds.
- `build/ffmpeg.rs` verifies its download by **executing** it, which breaks any cross-compile
  where target arch differs from host arch. The sidecar is skipped entirely on iOS, so this
  is dormant there, but it remains a live bug for e.g. macOS-arm64 builds from an Intel Mac.
- `[patch.crates-io]` in `frontend/src-tauri/Cargo.toml` is **silently ignored** - Cargo only
  honours `[patch]` at the workspace root. `Cargo.lock` resolves those crates from the
  registry. Moving a patch to the root changes what is built and needs per-platform testing.

**Xcode's iOS platform component is required** and has been installed here
(`xcodebuild -downloadPlatform iOS -architectureVariant universal`, 10.6 GB). Without it the
SDK still compiles and links, but `ibtool` refuses the storyboard
(`iOS 26.5 Platform Not Installed`), `-destination` cannot resolve, and `tauri ios build`
exits immediately with `iOS platform not installed`. **On an Intel Mac pass
`-architectureVariant universal`** - the arm64-only variant yields no x86_64 simulator and
this Mac needs the x86_64 slice.

Code signing is set up (see the Personal Team notes above). A *free* Apple ID is sufficient
for on-device development - no paid membership was needed.

**`tauri ios init` prerequisites.** It shells out to `brew`/`gem` for `xcodegen`,
`cocoapods`, `libimobiledevice` and `ios-deploy`, and fails the whole command if any is
missing. On this machine `/usr/local/Homebrew` is owned by another user account and is not
writable, so they were installed out-of-band: `xcodegen` from its GitHub release into
`~/.local/bin`, and `cocoapods` via `gem install` into `~/.local/gems` using Homebrew's
world-readable vendored Ruby 4.0.6 (system Ruby 2.6 is too old for CocoaPods' dependency
tree). `libimobiledevice`/`ios-deploy` gate `tauri ios init` but are never actually invoked
by it, so they were satisfied with throwaway stubs on a temporary PATH. **They turned out
not to be needed at all** - `devicectl` handles install and launch (see above). They are
only required by `tauri ios dev`, which is worth avoiding here anyway since it serves the
frontend from a dev server over the network instead of embedding it.

### One ONNX Runtime on macOS and Linux (desktop)

`ort` (Parakeet, Silero VAD) and `sherpa-onnx` (speaker diarization) each bring an ONNX Runtime, and a
binary links only one. Left alone, ort's 1.22 wins and sherpa's first call aborts the app with
`The requested API version [27] is not available, only API versions [1, 22]` when speaker separation starts.
`frontend/scripts/stage-desktop-onnx.sh` points ort at the runtime inside sherpa's prebuilt archive
(`ORT_LIB_LOCATION`, plus `SHERPA_ONNX_LIB_DIR`), so one newer runtime serves both. `pnpm tauri:dev` /
`tauri:build`, the `clean_*`/`package-app` scripts and the CI workflows run it. **Direct `cargo build -p skjald`
or `tauri dev` needs it too**: `eval "$(./frontend/scripts/stage-desktop-onnx.sh | tail -2)"` first. Windows is
unaffected (ort loads `onnxruntime.dll` at run time there). Check with `scripts/test-engines-real.sh`.

### Service Endpoints
- **Frontend Dev**: http://localhost:3118

## High-Level Architecture

### Tauri Desktop Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                    Frontend (Tauri Desktop App)                  │
│  ┌──────────────────┐  ┌─────────────────┐  ┌────────────────┐ │
│  │   Next.js UI     │  │  Rust Backend   │  │ Whisper Engine │ │
│  │  (React/TS)      │←→│  (Audio + IPC)  │←→│  (Local STT)   │ │
│  └──────────────────┘  └─────────────────┘  └────────────────┘ │
│         ↑ Tauri Events           ↑ Audio Pipeline               │
└─────────────────────────────────────────────────────────────────┘
```

The current app does not require a separate FastAPI tier. Meeting persistence, local transcription, and summary orchestration are handled through the Rust/Tauri core.

### Audio Processing Pipeline (Critical Understanding)

The audio system has **two parallel paths** with different purposes:

```
Raw Audio (Mic + System)
         ↓
┌────────────────────────────────────────────────────────────┐
│              Audio Pipeline Manager                         │
│  (frontend/src-tauri/src/audio/pipeline.rs)                │
└─────────────┬──────────────────────────┬───────────────────┘
              ↓                          ↓
    ┌─────────────────┐        ┌─────────────────────┐
    │ Recording Path  │        │ Transcription Path  │
    │ (Pre-mixed)     │        │ (VAD-filtered)      │
    └─────────────────┘        └─────────────────────┘
              ↓                          ↓
    RecordingSaver.save()      WhisperEngine.transcribe()
```

**Key Insight**: The pipeline performs **professional audio mixing** (RMS-based ducking, clipping prevention) for recording, while simultaneously applying **Voice Activity Detection (VAD)** to send only speech segments to Whisper for transcription.

### Audio Device Modularization (Recently Completed)

**Context**: The audio system was refactored from a monolithic 1028-line `core.rs` file into focused modules. See [AUDIO_MODULARIZATION_PLAN.md](AUDIO_MODULARIZATION_PLAN.md) for details.

```
audio/
├── devices/                    # Device discovery and configuration
│   ├── discovery.rs           # list_audio_devices, trigger_audio_permission
│   ├── microphone.rs          # default_input_device
│   ├── speakers.rs            # default_output_device
│   ├── configuration.rs       # AudioDevice types, parsing
│   └── platform/              # Platform-specific implementations
│       ├── windows.rs         # WASAPI logic (~200 lines)
│       ├── macos.rs           # ScreenCaptureKit logic
│       └── linux.rs           # ALSA/PulseAudio logic
├── capture/                   # Audio stream capture
│   ├── microphone.rs          # Microphone capture stream
│   ├── system.rs              # System audio capture stream
│   └── core_audio.rs          # macOS ScreenCaptureKit integration
├── pipeline.rs                # Audio mixing and VAD processing
├── recording_manager.rs       # High-level recording coordination
├── recording_commands.rs      # Tauri command interface
└── recording_saver.rs         # Audio file writing
```

**When working on audio features**:
- Device detection issues → `devices/discovery.rs` or `devices/platform/{windows,macos,linux}.rs`
- Microphone/speaker problems → `devices/microphone.rs` or `devices/speakers.rs`
- Audio capture issues → `capture/microphone.rs` or `capture/system.rs`
- Mixing/processing problems → `pipeline.rs`
- Recording workflow → `recording_manager.rs`

### Rust ↔ Frontend Communication (Tauri Architecture)

**Command Pattern** (Frontend → Rust):
```typescript
// Frontend: src/app/page.tsx
await invoke('start_recording', {
  mic_device_name: "Built-in Microphone",
  system_device_name: "BlackHole 2ch",
  meeting_name: "Team Standup"
});
```

```rust
// Rust: src/lib.rs
#[tauri::command]
async fn start_recording<R: Runtime>(
    app: AppHandle<R>,
    mic_device_name: Option<String>,
    system_device_name: Option<String>,
    meeting_name: Option<String>
) -> Result<(), String> {
    // Implementation delegates to audio::recording_commands
}
```

**Event Pattern** (Rust → Frontend):
```rust
// Rust: Emit transcript updates
app.emit("transcript-update", TranscriptUpdate {
    text: "Hello world".to_string(),
    timestamp: chrono::Utc::now(),
    // ...
})?;
```

```typescript
// Frontend: Listen for events
await listen<TranscriptUpdate>('transcript-update', (event) => {
  setTranscripts(prev => [...prev, event.payload]);
});
```

### Whisper Model Management

**Model Storage Locations**:
- **Development**: `frontend/models/`
- **Production (macOS)**: `~/Library/Application Support/Skjald/models/`
- **Production (Windows)**: `%APPDATA%\Skjald\models\`

**Model Loading** (frontend/src-tauri/src/whisper_engine/whisper_engine.rs):
```rust
pub async fn load_model(&self, model_name: &str) -> Result<()> {
    // Automatically detects GPU capabilities (Metal/CUDA/Vulkan)
    // Falls back to CPU if GPU unavailable
}
```

**GPU Acceleration**:
- **macOS**: Metal + CoreML (automatically enabled)
- **Windows/Linux**: CUDA (NVIDIA), Vulkan (AMD/Intel), or CPU
- Configure via Cargo features: `--features cuda`, `--features vulkan`

## Critical Development Patterns

### 1. Audio Buffer Management

**Ring Buffer Mixing** (pipeline.rs):
- Mic and system audio arrive asynchronously at different rates
- Ring buffer accumulates samples until both streams have aligned windows (50ms)
- Professional mixing applies RMS-based ducking to prevent system audio from drowning out microphone
- Uses `VecDeque` for efficient windowed processing

### 2. Thread Safety and Async Boundaries

**Recording State** (recording_state.rs):
```rust
pub struct RecordingState {
    is_recording: Arc<AtomicBool>,
    audio_sender: Arc<RwLock<Option<mpsc::UnboundedSender<AudioChunk>>>>,
    // ...
}
```

**Key Pattern**: Use `Arc<RwLock<T>>` for shared state across async tasks, `Arc<AtomicBool>` for simple flags.

### 3. Error Handling and Logging

**Performance-Aware Logging** (lib.rs):
```rust
#[cfg(debug_assertions)]
macro_rules! perf_debug {
    ($($arg:tt)*) => { log::debug!($($arg)*) };
}

#[cfg(not(debug_assertions))]
macro_rules! perf_debug {
    ($($arg:tt)*) => {};  // Zero overhead in release builds
}
```

**Usage**: Use `perf_debug!()` and `perf_trace!()` for hot-path logging that should be eliminated in production.

### 4. Frontend State Management

**Sidebar Context** (components/Sidebar/SidebarProvider.tsx):
- Global state for meetings list, current meeting, recording status
- Communicates with the Rust/Tauri core through Tauri commands and events
- Keeps React state synchronized with native recording, meeting, transcript, and summary state

**Pattern**: Tauri commands update Rust state → Emit events → Frontend listeners update React state → Context propagates to components

## Common Development Tasks

### Adding a New Audio Device Platform

1. Create platform file: `audio/devices/platform/{platform_name}.rs`
2. Implement device enumeration for the platform
3. Add platform-specific configuration in `audio/devices/configuration.rs`
4. Update `audio/devices/platform/mod.rs` to export new platform functions
5. Test with `cargo check` and platform-specific device tests

### Adding a New Tauri Command

1. Define command in `src/lib.rs`:
   ```rust
   #[tauri::command]
   async fn my_command(arg: String) -> Result<String, String> { /* ... */ }
   ```
2. Register in `tauri::Builder`:
   ```rust
   .invoke_handler(tauri::generate_handler![
       start_recording,
       my_command,  // Add here
   ])
   ```
3. Call from frontend:
   ```typescript
   const result = await invoke<string>('my_command', { arg: 'value' });
   ```

### Modifying Audio Pipeline Behavior

**Location**: `frontend/src-tauri/src/audio/pipeline.rs`

Key components:
- `AudioMixerRingBuffer`: Manages mic + system audio synchronization
- `ProfessionalAudioMixer`: RMS-based ducking and mixing
- `AudioPipelineManager`: Orchestrates VAD, mixing, and distribution

**Testing Audio Changes**:
```bash
# Enable verbose audio logging
RUST_LOG=app_lib::audio=debug ./clean_run.sh

# Monitor audio metrics in real-time
# Check Developer Console in the app (Cmd+Shift+I on macOS)
```

### Tauri Backend Development

Current app behavior should be implemented in the Rust/Tauri core, Add new frontend-facing behavior through Tauri commands/events and existing Rust services under `frontend/src-tauri/src`.

## Testing and Debugging

### Frontend Debugging

**Enable Rust Logging**:
```bash
# macOS
RUST_LOG=debug ./clean_run.sh

# Windows (PowerShell)
$env:RUST_LOG="debug"; ./clean_run_windows.bat
```

**Developer Tools**:
- Open DevTools: `Cmd+Shift+I` (macOS) or `Ctrl+Shift+I` (Windows)
- View Rust logs: Check terminal output

### Audio Pipeline Debugging

**Key Metrics** (emitted by pipeline):
- Buffer sizes (mic/system)
- Mixing window count
- VAD detection rate
- Dropped chunk warnings

**Monitor via Developer Console**: The app includes real-time metrics display when recording.

## Platform-Specific Notes

### macOS
- **Audio Capture**: Uses ScreenCaptureKit for system audio (macOS 13+)
- **GPU**: Metal + CoreML automatically enabled
- **Permissions**: Requires microphone + screen recording permissions
- **System Audio**: Requires virtual audio device (BlackHole) for system capture

### Windows
- **Audio Capture**: Uses WASAPI (Windows Audio Session API)
- **GPU**: CUDA (NVIDIA) or Vulkan (AMD/Intel) via Cargo features
- **Build Tools**: Requires Visual Studio Build Tools with C++ workload
- **System Audio**: Uses WASAPI loopback for system capture

### Linux
- **Audio Capture**: ALSA/PulseAudio
- **GPU**: CUDA (NVIDIA) or Vulkan via Cargo features
- **Dependencies**: Requires cmake, llvm, libomp

## Performance Optimization Guidelines

### Audio Processing
- Use `perf_debug!()` / `perf_trace!()` for hot-path logging (zero cost in release)
- Batch audio metrics using `AudioMetricsBatcher` (pipeline.rs)
- Pre-allocate buffers with `AudioBufferPool` (buffer_pool.rs)
- VAD filtering reduces Whisper load by ~70% (only processes speech)

### Whisper Transcription
- **Model Selection**: Balance accuracy vs speed
  - Development: `base` or `small` (fast iteration)
  - Production: `medium` or `large-v3` (best quality)
- **GPU Acceleration**: 5-10x faster than CPU
- **Parallel Processing**: Available in `whisper_engine/parallel_processor.rs` for batch workloads

### Frontend Performance
- React state updates batched via Sidebar context
- Transcript rendering virtualized for large meetings
- Audio level monitoring throttled to 60fps

## Important Constraints and Gotchas

1. **Audio Chunk Size**: Pipeline expects consistent 48kHz sample rate. Resampling happens at capture time.

2. **Platform Audio Quirks**:
   - macOS: ScreenCaptureKit requires macOS 13+, needs screen recording permission
   - Windows: WASAPI exclusive mode can conflict with other apps
   - System audio requires virtual device (BlackHole on macOS, WASAPI loopback on Windows)

3. **Whisper Model Loading**: Models are loaded once and cached. Changing models requires app restart or manual unload/reload.

4. **No Separate Backend Dependency**: Meeting persistence, transcription, and LLM features are handled by the app itself (the optional Skjald Cloud service is `cloud/`).

6. **File Paths**: Use Tauri's path APIs (`downloadDir`, etc.) for cross-platform compatibility. Never hardcode paths.

7. **Audio Permissions**: Request permissions early. macOS requires both microphone AND screen recording for system audio.

## Repository-Specific Conventions

- **Logging Format**: Rust logs should include enough module context to diagnose app behavior
- **Error Handling**: Rust uses `anyhow::Result`, frontend uses try-catch with user-friendly messages
- **Naming**: Audio devices use "microphone" and "system" consistently (not "input"/"output")
- **Git Branches**:
  - `main`: Stable releases
  - `fix/*`: Bug fixes
  - `enhance/*`: Feature enhancements
  - `ios_app`: the in-progress iOS port (see "iOS Build" above)

## Key Files Reference

**Core Coordination**:
- [frontend/src-tauri/src/lib.rs](frontend/src-tauri/src/lib.rs) - Main Tauri entry point, command registration
- [frontend/src-tauri/src/audio/mod.rs](frontend/src-tauri/src/audio/mod.rs) - Audio module exports
- [frontend/src-tauri/src/database/mod.rs](frontend/src-tauri/src/database/mod.rs) - Local database module

**Audio System**:
- [frontend/src-tauri/src/audio/recording_manager.rs](frontend/src-tauri/src/audio/recording_manager.rs) - Recording orchestration
- [frontend/src-tauri/src/audio/pipeline.rs](frontend/src-tauri/src/audio/pipeline.rs) - Audio mixing and VAD
- [frontend/src-tauri/src/audio/recording_saver.rs](frontend/src-tauri/src/audio/recording_saver.rs) - Audio file writing

**UI Components**:
- [frontend/src/app/page.tsx](frontend/src/app/page.tsx) - Main recording interface
- [frontend/src/components/Sidebar/SidebarProvider.tsx](frontend/src/components/Sidebar/SidebarProvider.tsx) - Global state management

**Whisper Integration**:
- [frontend/src-tauri/src/whisper_engine/whisper_engine.rs](frontend/src-tauri/src/whisper_engine/whisper_engine.rs) - Whisper model management and transcription
