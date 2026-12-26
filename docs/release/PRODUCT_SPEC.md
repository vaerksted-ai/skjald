# Skjald product spec for the release

Status: DRAFT. Read from vaerksted-ai/skjald main at c7422bd, 26 Dec 2026. Nothing here was run on a device. Merged to main counts as shipped in the code, open pull requests do not. Where the code and a doc disagree, the code wins and the mismatch is listed under Findings.

## What Skjald is

A privacy-first meeting notetaker. It records a meeting on the device, writes it up (summary, decisions, to-dos) and keeps audio and notes on the device by default. Cloud processing is optional and chosen per meeting (README.md, docs/CLOUD_PRIVACY.md).

## What ships, by platform

| Platform | App | State on main | Source |
|---|---|---|---|
| iPhone | Native SwiftUI app, bundle skjald.vaerksted.ai, iOS 16.4 or later | Version 1.0 is live in the Danish App Store (Apple lookup, CTO read). Main carries version 1.1, build 20261031, not yet submitted. | skjald-ios/project.yml |
| iPad | Same app (device family iPhone and iPad) | Same as iPhone. All four orientations. | skjald-ios/project.yml |
| Apple Watch | Companion app embedded in the iPhone app | Ships inside the app. The wrist-down recording test has never passed on record. | skjald-ios/watch.yml, docs/DEVICE_TESTING.md section 7 |
| Mac | Tauri app, version 0.9.0, macOS 14.2 or later | Code is on main. Whether a downloadable build exists today is not verified (all four download addresses answered 403 on 14 Dec per the Skjald PM read). | frontend/src-tauri/tauri.conf.json |
| Windows, Linux | None released | README says planned, no installer, no support. See Findings 1. | README.md |

## What it does today

- **Record.** One tap in the app, plus Lock Screen Live Activity (iOS 17 or later), Shortcuts, and the iOS 18 Control Center control. iPhone and iPad record the microphone only, not the other side of a call. The Mac records the microphone and system audio. Sources: docs/APP_REVIEW_NOTES.md, skjald-ios/project.yml, README.md.
- **Transcribe on the device by default.** iPhone and iPad run Whisper with Metal. The model depends on reported memory, see SUPPORT_MATRIX.md. Source: skjald-core/src/onboarding/config.rs.
- **Write-up on the device.** A small language model writes the summary, decisions and to-dos. iPhone and iPad run it inside the app (llama.framework), the Mac through the llama-helper sidecar. Source: skjald-core/src/onboarding/builtin_ai/mod.rs.
- **Consent.** The announcement wording differs by region, and where everyone must agree (Germany) the recording is held in memory until they do. Source: docs/APP_REVIEW_NOTES.md, docs/CLOUD_PRIVACY.md. The wording is pending legal sign-off.
- **Voice prints** stay on the device (docs/CLOUD_PRIVACY.md).
- **Control.** Delete everything, delete a session, remove a person, forget voice prints, calendar off (docs/CLOUD_PRIVACY.md, section What the app already does).
- **Calendar.** Apple Calendar through EventKit, read only, on the device, for reminders and attendee names (docs/APP_REVIEW_NOTES.md).
- **Skjald Cloud, optional.** Sign in with Apple or an emailed code. The audio is uploaded, transcribed, and deleted when transcription ends. The written result is kept at most 24 hours. Processing goes through OpenRouter and is not limited to the EU. Sources: docs/CLOUD_PRIVACY.md, skjald-ios/Sources/Features/Plans/PlanConfig.swift.

Not re-read in code for this draft, so not to be claimed from this page: export formats, the Maskin webhook details, Ask across meetings, and the language list. Check them against the code before any copy uses them.

## Plans: what the code does versus what is decided

**Code on main today** (PlanConfig.swift, Skjald.storekit): on-device use has no meeting limit and no account. The plan sheet sells Cloud 29 (4 hours, product 3005) and Cloud 59 (9 hours, product 3006). A 10 hour top-up is product 3007. The constant cloudPlansForSale is false, so first run offers only "On this phone". Prices come from the store at run time.

**Decided by Sebastian on 26 Dec 2026, NOT LIVE** (Maskin: Pricing: one model for the platform): on-device free; a 3 hour Cloud trial, once per Apple account, no webhooks and integrations; Cloud 39 kr for 6 hours; Cloud 79 kr for 14 hours; Cloud Unlimited 149 kr with fair use 60 hours; top-up pack of 10 hours at 69 or 70 kr. Cloud 29 and 59 retire when this ships. Team 99 is off sale.

**Where the build stands (open pull requests are not shipped):** server ladder in PR 425 (open), site and README in PR 422 (draft, not to merge until a live /buy card test passes), iPhone ladder and the top-up id move in PR 415 stacked on the held PR 373. Until those are merged and a build is Ready for Sale, every public sentence describes the old ladder or says nothing about Cloud prices.

## What leaves the device

Only when the person chooses it: a meeting sent to Cloud (audio), an outcome sent by the person, text sent to an outside AI provider the person sets on the Mac, calendar reads if Google or Outlook is connected on the Mac, model downloads (the host sees an IP address). Sources: PRIVACY_POLICY.md, docs/CLOUD_PRIVACY.md. Cloud promise wording must stay inside docs/CLOUD_PRIVACY.md: not EU-only, no zero-retention claim, no end-to-end claim.

## Not in this release

Sync between devices (designed, switched off, not approved), Team plan, Windows, Linux, Android, a bot that joins calls, recording the other side of a call on iPhone, Notion or Slack connections, the Danish speech model for the public (licence is non-commercial, design partners only).

## Findings

1. **release.yml builds and publishes Windows and Linux installers** (release.yml, build.yml matrix, and the Skjald-latest-windows and Skjald-latest-linux copies to the downloads bucket) while README.md says there are no Windows or Linux apps. A tag push would publish them. Decide: stop publishing them, or say what they are.
2. **docs/CLOUD_PRIVACY.md says Cloud has no free trial** (TRIAL_WORDS is 0 in production). PR 425 adds a 3 hour Apple-only trial, so that line becomes false when it deploys and TRIAL_WORDS is emptied.
3. **docs/APP_REVIEW_NOTES.md is written for version 1.0 build 2611092244** and names products 3002 and 3003, which are retired. It must be rewritten for 1.1.
4. **README.md Plans lists Cloud 29 and 59.** Correct for main today, wrong the day the ladder ships. PR 422 changes it.

## Sources read

README.md, PRIVACY_POLICY.md was not re-read, docs/CLOUD_PRIVACY.md, docs/APP_REVIEW_NOTES.md, docs/DEVICE_TESTING.md, skjald-ios/project.yml, skjald-ios/Skjald.storekit, skjald-ios/Sources/Features/Plans/PlanConfig.swift, skjald-core/src/onboarding/config.rs and builtin_ai/mod.rs, frontend/src-tauri/tauri.conf.json, .github/workflows/release.yml and build.yml, open pull requests 415 to 425. Not read: docs/release-review/00 to 07 (untracked in Sebastian's checkout, not in the repo), App Store Connect, any device.
