# Other apps' audio on iOS (call audio)

Status: **scaffold, built and typechecked (the extension target now through a real `xcodebuild`), not run on a device.** Read "What is verified" at the end before relying on any
sentence below that says how iOS behaves; those are stated from Apple's documentation and experience with the API, not
from a run in this repository.

## The problem

On iOS Skjald records the microphone only. In a phone or video call the person's own voice is captured, and the remote
participants are captured only as far as they leak out of the speaker into the microphone. iOS has no equivalent of the
Mac's Core Audio tap or ScreenCaptureKit: an app cannot open another app's audio, and there is no public API for "the
system output". The only supported way to receive what other apps play is **ReplayKit's broadcast**: the system runs an
app extension (a Broadcast Upload Extension) in its own process and gives it the screen and the other apps' audio as
sample buffers while the person has a broadcast running.

## Mechanism

```
 call app (Teams, Meet, WhatsApp ...)         Skjald app (Tauri, Rust + webview)
        | plays remote voices                         |  mic: cpal -> AudioCapture(Input)
        v                                             |
 iOS ReplayKit  --.audioApp (CMSampleBuffer)-->  SkjaldBroadcast.appex  (separate process, ~50 MB limit)
                                                      |  AVAudioConverter -> 16 kHz mono Int16
                                                      |  pwrite into ring file, ONLY while the gate is open
                                                      v
                       App Group container: broadcast-app-audio.ring  (header + 60 s ring)
                       App Group container: broadcast-recording.gate  (the app's "you may write" stamp)
                                                      ^
                                                      |  RingReader.poll() every 100 ms
                                              ios_broadcast.rs  BroadcastStream
                                                      |  AudioCapture::process_audio_data (DeviceType::System)
                                                      v
                                   audio/pipeline.rs: mix (ducking), VAD, transcription,
                                   mic-only / system-only diarization sinks   (unchanged)
```

The person starts it. iOS offers no way for an app to start a broadcast on its own. The only entry is
`RPSystemBroadcastPickerView`, a system button; tapping it shows a sheet where the person chooses an extension and taps
**Start Broadcast**, followed by a three second countdown. Skjald's "Capture call audio" button
(`CallAudioControl.tsx`) asks the plugin to present a small native sheet (`broadcastPresentPicker`,
`SkjaldBroadcastPickerSheet` in `BroadcastCapture.swift`) that holds the real, visible `RPSystemBroadcastPickerView`;
the person taps it, picks "Skjald call audio" and taps Start Broadcast in the system sheet, switches to the call app, and
the extension receives the call app's audio.

Only `.audioApp` is kept. `.audioMic` is dropped on purpose: Skjald already records the microphone itself, and a second
copy of the person's voice from the extension would be mixed in twice. `.video` is ignored (it still is delivered; see
"Consent" for what that means).

### What is in the repository

| Piece | Where |
|---|---|
| Ring format, reader, test writer, tests | `skjald-core/src/recording/broadcast_ring.rs` (Tauri-free, so the native SwiftUI app can reuse it) |
| Extension: handler, converter, ring writer | `frontend/src-tauri/gen/apple/SkjaldBroadcast/` |
| Xcode wiring (opt-in, 13th LOCAL MODIFICATION) | `gen/apple/project.broadcast.yml`, included by `project.yml` |
| Picker + availability, plugin side | `plugins/tauri-plugin-recording-session/ios/Sources/BroadcastCapture.swift`, `src/lib.rs` (`broadcast_info`, `broadcast_present_picker`) |
| The "system" stream | `src/audio/ios_broadcast.rs`, `stream.rs` (`StreamBackend::IosBroadcast`), `recording_commands.rs` (`resolve_system_or_default`) |
| Commands | `call_audio_status`, `call_audio_start_broadcast` |
| UI | `components/ios/recording/CallAudioControl.tsx`, `hooks/useCallAudio.ts`, `lib/callAudio.ts`, `services/callAudioService.ts` |
| Cross-language check | `scripts/test-broadcast-ring.sh` |

Not done: the native SwiftUI app (`skjald-ios/`). The ring format and reader live in `skjald-core` for that reason; it
needs its own extension target in `skjald-ios/project.yml`, an FFI wrapper over `RingReader` and a feed into its
`RecordingEngine`.

## Constraints

### The extension's memory limit

A broadcast upload extension is killed by iOS at about **50 MB**. It is a hard jetsam limit, and an extension that is
killed ends the broadcast with no message to the person. The scaffold stays far below it: the ring is written with
`pwrite` (not mapped), the only retained audio is one converted buffer (a few KB), and the only framework with a real
footprint is AVFoundation for `AVAudioConverter`. Do not add: the whisper model, ONNX Runtime, a webview, a Rust staticlib
with the app's dependency tree, or anything that decodes the video buffers (they are ignored and never touched). Measure
on a device with Instruments (Allocations, attached to the extension process) before shipping; the figure is expected to
be under 15 MB but nobody has run it.

### App Group and a free Personal Team

The extension and the app are different processes with different sandboxes. The only shared storage they both can use
without a server is an **App Group container** (`group.skjald.vaerksted.ai`, the name CLAUDE.md reserved for this). The
capability must be enabled on both App IDs (`skjald.vaerksted.ai` and `skjald.vaerksted.ai.Broadcast`), and both
provisioning profiles must contain the group.

Can a free Personal Team provision it? **Not verified.** The repository's own notes call the App Group capability one a
free team "may refuse"; Xcode has produced "Personal development teams do not support the App Groups capability" on free
teams in the past, and the watch complication's group (`group.skjald.vaerksted.ai.watch`) is in the same unverified
state. A rejected capability breaks signing of the **main** target as well, which is why this is built as an opt-in:

- Default (`xcodegen generate`): no extension target, no App Group, no entitlement. The app signs on a free team exactly
  as before. `broadcast_info` answers `available: false` (no `SkjaldBroadcast.appex` in `PlugIns/`), the command
  `call_audio_status` answers `supported: false`, `resolve_system_or_default` returns no system device on iOS, and the
  webview renders nothing.
- `SKJALD_BROADCAST=1 APPLE_DEVELOPMENT_TEAM=... xcodegen generate`: adds the extension, embeds it, and puts the group in
  both entitlements files. Needs a team whose profiles can carry the group. Combines with `SKJALD_PAID_TEAM=1` (checked
  with xcodegen: the entitlements properties merge).
- A third failure mode is handled too: a build that embeds the extension but is signed without a group. The app's
  `containerURL(forSecurityApplicationGroupIdentifier:)` is then nil, so `available` is false; and the extension, if the
  person starts it anyway, ends the broadcast with a message instead of writing nowhere.

A free team also allows only a handful of new App IDs per week; the extension is one more (the app, the Live Activity
extension and the Watch targets already use several).

### Starting the broadcast

- It is always the person, in the system sheet. The sheet shows the extension's display name
  (`CFBundleDisplayName` = **"Skjald call audio"**, set in `project.broadcast.yml`) and a Start Broadcast button.
- The picker has no public "present" method. The first scaffold pressed an invisible `RPSystemBroadcastPickerView` in code
  (a walk of Apple's undocumented view hierarchy: an App Review risk). **Replaced:** `broadcast_present_picker` now presents
  `SkjaldBroadcastPickerSheet`, a native medium-detent sheet with a title, two plain sentences, a 64 pt real
  `RPSystemBroadcastPickerView` the person taps, and Close. No view-hierarchy walking, no synthetic touch. The sheet
  dismisses itself when the app enters the background (the person is on their way to the call app). A second tap while it
  is up does nothing. Cost: one extra tap compared with the hidden button.
- The broadcast outlives the app. It is controlled by the system (the red status bar pill or Control Centre's screen
  recording button ends it). The scaffold ends it itself when the recording stops: `BroadcastStream::stop` sets a flag in
  the ring header and the extension calls `finishBroadcastWithError` on its next buffer.
- The person has to start it **during** a Skjald recording. If it was running already, the stream joins live audio; if it
  starts later, the stream picks it up within a poll.

### Mic and app audio: mixing

- Skjald records the microphone through cpal as before. The broadcast arrives as the pipeline's **system** stream
  (`DeviceType::System`, 16 kHz mono, resampled to the pipeline's 48 kHz by `AudioCapture`), so the existing machinery
  applies without changes: RMS ducking, clipping prevention, VAD, and the mic-only / system-only transient sinks used for
  diarization. That means "You" versus "the others" separation comes for free: the system-only sink contains only the
  remote voices.
- Pacing: ReplayKit sends no `.audioApp` buffers while the other app plays nothing. If the system stream simply stopped,
  the mixer would wait for it. `BroadcastStream` therefore tracks the clock and fills any shortfall above half a second with
  silence, so both streams keep delivering aligned windows. This also means the stream exists, silently, for the whole
  recording whenever the build supports call audio; it costs one 100 ms timer.
- Echo: with the call on the loudspeaker the microphone hears the remote voices as well, and they are in the transcript
  twice (once clean from the broadcast, once as room sound). The ducking reduces the mic copy while the system stream is
  loud, which handles most of it. Headphones remove it. Not tuned; needs real calls.
- **Risk: the call app can take the microphone from Skjald.** When a VoIP app activates its own audio session iOS may
  interrupt Skjald's input (the existing code already handles this as an "interruption", the same path as a phone call).
  If that is common, the broadcast's own `.audioMic` (the picker's microphone switch, which the scaffold hides) is the
  alternative source for the person's voice: it comes from the system's broadcast pipeline and is not affected by another
  app's session. That would be a second ring (or a second track in the same one) and a "mic from broadcast" mode in the
  stream manager. **Decision: not built in this scaffold (not small, not testable off-device).** The precise design, if
  the device test shows it is needed, is under "Decisions made" item 6.
- Not captured, by iOS's design: cellular and FaceTime audio calls (system-level audio is excluded from ReplayKit), and
  any app that marks its audio as protected. Whether a given VoIP app's remote audio reaches `.audioApp` depends on how that
  app plays it. Teams, Zoom and Meet offer "share device audio" through this same mechanism, which suggests it works, but
  that is a hint, not a test.

### The hand-off: options

| | Ring buffer in a shared file (chosen) | Unix socket / loopback TCP | Darwin notifications |
|---|---|---|---|
| Carries audio | yes | yes | **no**: no payload, only a name |
| Needs App Group | yes (path) | yes (a Unix socket path in the container; loopback TCP needs none, but then anything on the device can connect) | yes, or none (names are global) |
| App suspended or slow | the extension never blocks; the reader catches up or counts lost samples | the extension blocks or drops when the app does not read; needs reconnect logic after either side restarts | n/a |
| Extension crash / restart | the file persists; the reader sees a new session id and starts over | connection lost, both sides reconnect | n/a |
| Testable on a Mac without a device | yes (`scripts/test-broadcast-ring.sh`) | with effort | no |
| Latency | up to the poll interval (100 ms) | lowest | n/a |
| On-disk exposure | up to 60 s of plain PCM (mitigated, below) | none | none |

Chosen: the ring. It decouples the two processes completely (the extension has 50 MB and no patience for backpressure),
it is the simplest thing that can be tested off-device, and 100 ms of latency is irrelevant to a transcript.
Darwin notifications are a later optimisation (wake the reader instead of polling every 100 ms, to save a little battery);
they cannot carry the audio. A socket is better only if the on-disk copy is unacceptable; if it is, the extension would
`connect` to a listener in the app, and the app must then be awake to accept, which it is while it records.

The capture gate (added after review): see "Consent" below. In short, the extension writes audio only while a second
file, `broadcast-recording.gate`, holds a magic plus a unix-millisecond stamp the app refreshed in the last 5 s.

Format (all little-endian; full table in `broadcast_ring.rs`): 64-byte header (magic `SKBR`, version, sample rate,
capacity, `write_index` as a never-wrapping sample counter, heartbeat time, state, flags, session id) then 60 s of Int16
samples. The writer writes samples first, `write_index` second; the reader copies and then re-reads the index, discarding
a copy the writer lapped. No locks. Liveness is "state live and a heartbeat in the last 3 s"; the extension writes a
heartbeat every second even when no audio flows. There is no cross-process memory model guarantee beyond `pread`/`pwrite`
being atomic enough on 8-byte aligned fields on arm64; if a torn index is ever observed, add a sequence counter.

## Consent and legal implications

This feature records **other people's voices**. A person who until now could only record the room (and, at most,
a leak from the speaker) can now record a call.

- The existing consent flow still applies, because the call audio enters the same pipeline: the announcement,
  region rules (`consent.rs`, `RULES`), the "everyone must agree" mode and the **persistence hold** (audio held in RAM
  until consent) cover the stream. The "Capture call audio" control is part of the recording screen, which the consent
  screen replaces until consent is settled, so a broadcast cannot be started from Skjald before that.
- The ring file used to be a gap in the hold (a broadcast started from Control Centre before consent filled it). **Closed:
  the capture gate.** The extension writes samples only while `broadcast-recording.gate` (12 bytes: `SKGT` + unix ms,
  little-endian, in the same container) is present and stamped within 5 s. The app (`ios_broadcast.rs`,
  `CAPTURE_ALLOWED` + `CaptureGate`) stamps it once a second while the recording runs AND capture is allowed:
  allowed means no persistence hold was armed at start (`apply_persistence_hold` sets `!armed` before the streams start),
  or the hold was released (`recording_release_persistence_hold`). Discarding the held take, `BroadcastStream::stop` and
  `request_stop` close it at once (file deleted); a crashed or killed app stops stamping, so the gate goes stale and the
  extension stops within 5 s. The gate is a separate file, not a header flag, because the extension truncates and
  recreates the ring at every broadcast start, which would wipe a flag the app had already set. With the gate closed the
  extension drops the samples, still writes the heartbeat, and nothing else reaches disk. The scrub of the ring body on
  stop and at launch stays (belt and braces; it also deletes the gate at launch). Residual: with the gate open, up to a
  minute of call audio sits in the ring in plain PCM (Data Protection class `completeUntilFirstUserAuthentication`) until
  the stop scrub; the gate does not change that, it only stops it starting before consent. The "everyone must agree" flow
  and the announcement on the call itself are still the product's consent, not code.
- Strict regions (Germany: recording a conversation without the consent of the speakers is a criminal matter, StGB 201;
  Denmark and France have their own rules): the announcement wording in `lib/consentWording.ts` is "pending legal sign-off"
  and talks about the room and the meeting. It must be reviewed for call capture before this ships, and the spoken
  announcement must be given **on the call**, which is outside the app's control.
- Processing record and privacy claims: call audio is processed on the device like the rest, so the on-device claims hold,
  but the copy "Skjald records the room only" (`hearsSystemAudioNow()` in `usePlatform.ts` was false on iPhone and iPad,
  and the onboarding, settings and reminder strings that follow from it) became false whenever call audio is on. **Done:** every use of that
  claim now depends on whether the build can capture call audio (`call_audio_status.supported`), see "Decisions made".
- The system shows its own indication that a **screen broadcast** is running (status bar pill / red indicator), and the
  extension is *delivered* the screen frames even though it drops them. The person should be told that Skjald does not
  record the screen; the hint under the button says so. The extension never reads `.video` buffers.
- Calling apps' terms may forbid recording; that is between the person and those services.

## App Review risk

- A note-taking app with a screen-recording extension will be asked what it is for. Review notes must say: the extension
  receives only audio, writes it to a local file shared with the app, makes no network connection (the extension has no
  network code), and exists so that the remote side of a meeting can be transcribed. The privacy policy and the App Privacy
  answers must mention capture of other apps' audio.
- Guideline areas to read before submitting: 2.5.x on ReplayKit use, 5.1.1 (data collection and consent), and 2.3
  (accurate metadata, the extension's display name). A broadcast extension whose name or description hides what it does is
  the usual reason for a rejection.
- The picker is now the visible, user-tapped `RPSystemBroadcastPickerView` (Plan B taken); no synthetic touch remains.
- The extension's `PrivacyInfo.xcprivacy` declares **nothing** (no tracking, no collected data, no required-reason API).
  Checked against the extension's code: it uses `open/pread/pwrite/ftruncate` on its own container file, `Date()`,
  `DispatchSourceTimer`, `FileManager.setAttributes(.protectionKey)` and AVFoundation conversion. None is a required-reason
  category (file *timestamp* APIs, system boot time, disk space, active keyboards and UserDefaults are; it calls none).
  The earlier copy of the Live Activity's UserDefaults CA92.1 entry was wrong for this target. Re-check with
  Xcode's privacy report on an archive.
- The extension is listed in the system sheet as **"Skjald call audio"** so it does not read as a screen recorder.

## Options not taken

- **A Share extension** or Open-in: nothing to do with live audio.
- **Using the microphone for everything** (status quo): works on speaker, fails on headphones.
- **Capturing the call through CallKit / a VoIP integration**: only works for calls Skjald places itself.
- **Picture-in-picture or Audio Unit extension tricks**: not supported ways to hear another app.
- **Server-side**: meeting bots joining the call; not on-device, against the product.

## Decisions made (after review of the scaffold)

1. **Consent gate (done).** The extension writes call audio only while the app keeps `broadcast-recording.gate` fresh, and the
   app does so only past consent / persistence-hold release and while a recording runs (see Consent). Fail closed: no gate,
   a malformed gate or a stale one all mean "write nothing". Format shared by `broadcast_ring.rs` (`CaptureGate`) and
   `BroadcastRingWriter.swift` (`BroadcastCaptureGate`); `scripts/test-broadcast-ring.sh` runs four scenarios against the
   real Swift writer (no gate, stale gate, open gate with a sample-for-sample read, closed again).
2. **Copy follows the build (done).** `hearsSystemAudioNow(callAudioSupported)` and the pure `hearsSystemAudio(kind, supported)`
   in `lib/callAudio.ts`; `useCallAudioSupported()` reads `call_audio_status.supported` once. Used by: onboarding
   (`welcomeCopy(device, supported)`: "Record the room or a call"), the Call audio settings row
   (`touchCallAudioDescription`: no more "iOS cannot record the other side of a call" when the build can), the meeting
   reminder body (`REMINDER_BODY_CALL_WITH_AUDIO`: "Skjald records the room; tap Capture call audio while recording to add the
   call", also written to the native refresh's store as `bodyCall`), and the control's own lines. A default build keeps every
   old string. Strings that stay "room only" are right: the no-link reminder, the microphone row's "your voice and the
   room", and the Mac sidebar (Mac only). The native SwiftUI app (`skjald-ios/`) has no call audio and keeps its copy.
3. **Privacy manifest (done).** Empty accessed-API list, see App Review.
4. **Picker (done).** A visible native sheet with the real picker, see Starting the broadcast.
5. **Display name (done).** "Skjald call audio".
6. **Mic taken by the call app: documented, not built.** If a VoIP app takes the microphone from Skjald (the existing
   interruption path), the fallback is the broadcast's `.audioMic`. It is not small: it needs (a) the picker's mic switch
   (`showsMicrophoneButton = true`, a second consent-worthy toggle in the system sheet), (b) a second ring file
   (`broadcast-mic.ring`, same header, same gate) written by the extension from `.audioMic`, (c) a `DeviceType::Microphone`
   stream backed by that ring, started by the stream manager when the cpal input reports an interruption and stopped when it
   resumes, (d) de-duplication, since while both mics run the voice would be mixed in twice, and (e) a decision on what
   the transcript shows during the switch. None of that can be exercised without a real call app, and building it before
   knowing whether iOS actually interrupts the input in each app would be guessing. Build after step 4 of the device test
   plan has shown an interruption.

Still open (owner or device): Does a free Personal Team provision the App Group (decides whether `SKJALD_BROADCAST=1`
can be a developer default)? Wording of the control, hint and reminder, and the legal read for strict regions. The native
SwiftUI app (`skjald-ios/`): same extension target and FFI reader, waits on the App Group answer.

## What is verified

Verified on this Mac (Xcode 26.5 SDK, iOS 16.4 deployment target):

- `skjald-core` unit tests for the ring (wrap-around, lap detection, new session, liveness, stop flag, scrub, foreign
  file) and for the capture gate (closed until stamped, stale, closed after close, damaged).
- `scripts/test-broadcast-ring.sh`: the Swift `BroadcastRingWriter` writes, the Rust `RingReader` reads sample for sample,
  and the Swift writer obeys the Rust gate in four scenarios (absent, stale, open, closed again). The script fails if a
  named Rust test does not run exactly once.
- `SKJALD_BROADCAST=1 ... xcodegen generate` and then a **real `xcodebuild -target SkjaldBroadcast -sdk iphoneos`: BUILD
  SUCCEEDED**; the built `.appex` has `CFBundleDisplayName` "Skjald call audio", the `com.apple.broadcast-services-upload`
  extension point and an empty privacy manifest. (The earlier failure was the web-auth package's missing
  `.tauri/tauri-api`; a symlink to the tauri crate's `mobile/ios-api` in `plugins/tauri-plugin-web-auth/.tauri/` fixed it
  for the run and was removed again.) The default `xcodegen generate` still has no extension and no App Group.
- The plugin's Swift (`BroadcastCapture.swift` with the new picker sheet) typechecks together with all other plugin sources
  against the **real Tauri iOS API sources** (only `SwiftRs`' `SRString` stubbed), and compiles for real inside
  `cargo check -p skjald --lib --target aarch64-apple-ios` (swift-rs builds the package at 16.4).
- `cargo check -p skjald --lib` (host), `cargo check -p skjald --lib --target aarch64-apple-ios`, `tsc --noEmit`, `bun test`
  (all pass except two analytics tests that fail identically on the base branch).

**Not verified, needs a device (and mostly a paid or lucky free team):**

- Signing with the App Group; the extension being installed, listed as "Skjald call audio" and launched; a full
  `tauri ios build` with `SKJALD_BROADCAST=1` (the app target was not built here, only the extension).
- That the gate behaves on a device: App Group file visibility between the processes, the extension reading the file the
  app just stamped (file-system caching across processes), clock agreement (both sides use the same device clock).
- That a call app's remote audio actually arrives as `.audioApp` (per app: Teams, Meet, Zoom, WhatsApp, FaceTime).
- The extension's real memory use and its survival over a long call; the heartbeat staying fresh under timer coalescing.
- `AVAudioConverter` with the formats real apps deliver.
- The new picker sheet visually and its dismissal on backgrounding; that tapping the real picker opens the system sheet with
  "Skjald call audio" preselected; the app staying alive in the background while the person is in the call app.
- Mixing quality and echo with the speaker on; the clock-paced silence filler against the real mixer.
- The UI visually and the new onboarding / settings / reminder wording.

Test plan on a device: `docs/DEVICE_TESTING.md`, section "Call audio (iPhone and iPad, SKJALD_BROADCAST build)".
