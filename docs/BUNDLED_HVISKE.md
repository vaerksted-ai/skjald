# hviske inside the app (design-partner builds)

hviske (syv.ai's Danish speech model, `hviske-v5-tiny`) is CC BY-NC 4.0. syv.ai cleared it for the design partners only. A TestFlight
tester is not automatically one. A **partner build carries the model inside the app**: Danish speech recognition is there from the first
launch, with no download and no sign-in, so nothing checks who has it. The only fence is who gets the build: send a partner build only to a
TestFlight group made from the same list as `HVISKE_ALLOWED_EMAILS`. A public App Store build, and a build for any other TestFlight group, must not carry it.

## How
- `skjald-ios/project.yml`, script phase "Bundle hviske (partner builds only)": with `SKJALD_BUNDLE_HVISKE=YES` it copies the seven
  weight files from `$HVISKE_WEIGHTS_DIR` (default `~/hviske-weights`) into the app bundle as `hviske-v5-tiny/`, before signing.
  Without the switch it removes any such folder and does nothing.
- At every launch `BundledHviske.link` asks the core (`engines_use_bundled_hviske`) to make `<app data>/models/hviske/hviske-v5-tiny`
  a symbolic link to the bundle folder. Nothing is copied (a copy would cost the phone another 740 MB). The bundle's path changes with each
  install, so the link is made again when it points elsewhere. A real folder already there is left alone.
- A Danish phone finishing onboarding uses hviske for its Danish meetings from the first recording (`enginesChoose("hviske")` switches "Use hviske for Danish" on). Anyone else can switch it on under Settings > Language or Settings > Models.

## Building a partner build
```
xcodebuild ... archive SKJALD_BUNDLE_HVISKE=YES            # weights from ~/hviske-weights
xcodebuild ... archive SKJALD_BUNDLE_HVISKE=YES HVISKE_WEIGHTS_DIR=/path/to/hviske-v5-tiny
```
The IPA grows by about 740 MB. The weights are never committed (`~/hviske-weights` is outside the repo).

## Before a public release
Build without `SKJALD_BUNDLE_HVISKE` (the default). Check the archive: `Skjald Native.app/hviske-v5-tiny` must not exist.

## Which engine reads which meeting
hviske is no longer *the* engine. The meeting's language picks one (`skjald-core/src/engines/routing.rs`):

- Danish (chosen in the recording's language menu, else Settings > Language > Spoken in), "Use hviske for Danish" on (the default once
  it is installed) and the model on the device: **hviske**. Nothing about the licence fence changed: no model on the device, no hviske.
- Any other chosen language: **Whisper**, handed that language. Auto-detect: Whisper with detection; the moment it hears Danish the
  later utterances go to hviske (hviske reports Danish whatever it hears, so the language menu is the way back).
- Parakeet, if chosen in Settings, reads everything and always auto-detects.
- Preferred engine missing or would not load: Whisper reads it, with a note on the recording screen. With only Whisper installed the
  app behaves as it did before, and there is never a note.

Re-transcribing and importing use the same rule (the language asked for, else the one stored on the meeting, else Settings), and
each meeting remembers the engine(s) and language that read it (`meetings.transcription_engines`, `transcription_language`); the
processing record for a session names them.

Memory: hviske (~740 MB on disk, more loaded) and Whisper are not kept resident together below an 8 GB class phone
(`KEEP_BOTH_SPEECH_ENGINES_MIN_RAM_MIB`, 7 GiB as reported). Both load lazily; when the language changes, the engine that goes idle is
freed between two utterances. The swap happens only between utterances, so no audio is lost or read twice.
