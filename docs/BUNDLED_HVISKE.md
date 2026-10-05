# hviske inside the app (design-partner builds)

hviske (syv.ai's Danish speech model, `hviske-v5-tiny`) is CC BY-NC 4.0. syv.ai cleared it for the design partners, and every
TestFlight tester is treated as one. So a **TestFlight build carries the model inside the app**: Danish speech recognition is there from
the first launch, with no download and no sign-in. A public App Store build must not.

## How
- `skjald-ios/project.yml`, script phase "Bundle hviske (partner builds only)": with `SKJALD_BUNDLE_HVISKE=YES` it copies the seven
  weight files from `$HVISKE_WEIGHTS_DIR` (default `~/hviske-weights`) into the app bundle as `hviske-v5-tiny/`, before signing.
  Without the switch it removes any such folder and does nothing.
- At every launch `BundledHviske.link` asks the core (`engines_use_bundled_hviske`) to make `<app data>/models/hviske/hviske-v5-tiny`
  a symbolic link to the bundle folder. Nothing is copied (a copy would cost the phone another 740 MB). The bundle's path changes with each
  install, so the link is made again when it points elsewhere. A real folder already there is left alone.
- A Danish phone finishing onboarding uses hviske from the first recording (`enginesChoose`). Anyone else can pick it under Settings > Models.

## Building a partner build
```
xcodebuild ... archive SKJALD_BUNDLE_HVISKE=YES            # weights from ~/hviske-weights
xcodebuild ... archive SKJALD_BUNDLE_HVISKE=YES HVISKE_WEIGHTS_DIR=/path/to/hviske-v5-tiny
```
The IPA grows by about 740 MB. The weights are never committed (`~/hviske-weights` is outside the repo).

## Before a public release
Build without `SKJALD_BUNDLE_HVISKE` (the default). Check the archive: `Skjald Native.app/hviske-v5-tiny` must not exist.
