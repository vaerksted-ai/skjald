# Skjald support matrix

Status: DRAFT. First read from vaerksted-ai/skjald main at c7422bd on 26 Dec 2026, facts refreshed against main 11b8018 on 27 Dec 2026 (pull requests 411, 424, 425, 429, 400, 402 and 433 are merged since). **Nothing in this file has been measured on a device.** docs/DEVICE_TESTING.md says so for the app, and the pull requests that touch device behaviour (418, 420) say "nothing on a device". Every cell below is therefore either what the code selects, or UNTESTED. Do not turn a cell into a public claim until it has a measured result.

## How the app picks models on iPhone and iPad

By the memory the device reports, in MiB, not the marketed size (a "6 GB" iPhone reports about 5.6 GiB). Source: skjald-core/src/onboarding/config.rs and builtin_ai/mod.rs.

| Reported memory | Marketed class (ASSUMED) | Speech model (default) | Write-up model (default) | Result on a device |
|---|---|---|---|---|
| 7 GiB or more | 8 GB | large-v3-turbo-q5_0 (547 MB) | qwen3.5:4b | UNTESTED |
| 5 GiB up to 7 GiB | 6 GB | large-v3-turbo-q5_0 (547 MB) | qwen3.5:2b | UNTESTED |
| About 3.5 GiB up to 5 GiB | 4 GB | small-q5_1 (181 MB). The large model is offered with a warning. | gemma3:1b | UNTESTED. Field fact: an iPhone 13 was killed by iOS near 2 GB with the Danish engine loaded (comment in config.rs). The default has since moved to the small model. |
| About 3 GiB and under | 3 GB or less | small-q5_1. The large model is not offered. | gemma3:1b | UNTESTED. Expect it to be slow or fail on long meetings. |

Marketed class to device names is **ASSUMED from Apple's published specs, not in the code**. For orientation only: 8 GB is iPhone 15 Pro and the 16 series, 6 GB is iPhone 12 Pro, 13 Pro, 14 and 15, 4 GB is iPhone 11, 12, 13 and SE (3rd generation), 3 GB is iPhone XR and SE (2nd generation). Confirm each against the device's real reported memory before publishing a device list. iPads follow the same rule by reported memory. No iPad was tested.

The thresholds are 5 GiB for the large speech model, 7 GiB for the 4B write-up model and 5 GiB for the 2B write-up model. They are tiers the code recommends at, not measured limits (comment in builtin_ai/mod.rs). Time to write up, memory peak and heat per class: not measured anywhere in the repo.

## Operating system floors

| Item | Floor | Source |
|---|---|---|
| iPhone and iPad app | iOS 16.4 | skjald-ios/project.yml |
| Lock Screen Live Activity | iOS 17 (below that the app shows none) | skjald-ios/project.yml |
| Control Center Record control | iOS 18 | docs/DEVICE_TESTING.md section 6 |
| Mac app | macOS 14.2 | frontend/src-tauri/tauri.conf.json |

iOS 16.4 includes iPhone 8 and X, which have 2 to 3 GB of memory. No install gate stops them. UNTESTED, and we should not list them as supported.

## Mac

| Machine | What the code picks | Result |
|---|---|---|
| Apple silicon | Whisper large-v3-turbo with Metal (recommend_transcript_engine with GPU) | UNTESTED in this review |
| Intel | Parakeet int8 on the CPU when no GPU acceleration is reported. The CTO read of 10 Dec says Intel Macs transcribe after the meeting, about 35 seconds per chunk. Not re-verified. | UNTESTED |
| Write-up model | qwen3.5:4b from 14 GB system memory, else qwen3.5:2b | UNTESTED |

## What changes when open pull requests merge (not shipped)

PR 411 is already merged: it keeps the screen awake during an on-device recording, because Metal work is refused to an app that is not in front. It does not help against a manual lock. It is in the 1.1 source on main, not in a shipped build.

- PR 420: device classes A to E by reported memory, and weak phones (classes D and E) get the Cloud card on first run even while cloudPlansForSale is false. PR 425 (the 3 hour trial) is merged, but the trial is granted only once the server is deployed and TRIAL_WORDS is emptied (it is 0 in production today).
- PR 418: refuses speaker separation on long takes below memory limits (30 minutes under 5 GiB, 60 minutes under 7 GiB), a memory pre-flight before model load, and thermal and Low Power handling.

Until 420 and 418 merge and ship in a build, the matrix above is what a user on 1.0 or the current 1.1 source gets: no Cloud card on first run, no memory pre-flight.

## What the matrix does not cover

Danish word error rate (not measured, any model), battery cost, Apple Watch recording with the wrist down (never passed), locked-phone recording on a real phone (never confirmed), Bluetooth switching, a 45 minute on-device take on any phone. These are the device pass the release review asks for; each needs a person with a phone.

## Public wording that matches this file

"Speed and quality depend on your iPhone. Best on 6 GB of memory or more. Cloud is there when your phone is slow." It is already live in the site Free copy and the README (PR 421, merged). It is a hedge, not a promise, and is consistent with the table. Do not add a device list or a speed claim until the device pass has numbers.
