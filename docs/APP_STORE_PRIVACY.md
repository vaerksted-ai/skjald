# App Store privacy answers

What to enter in App Store Connect › App Privacy, and why. Everything below comes from the code as of
this commit, but **these are answers you submit under your own name: read them, check them against the
build you ship, and have whoever signs off on privacy review them.** I could not enter anything into App
Store Connect, and I am not a lawyer.

The privacy policy text is `PRIVACY_POLICY.md` (also `site/privacy.html`). The privacy manifests are the
`PrivacyInfo.xcprivacy` files listed at the end.

## The decision that shapes the label

Skjald stores and processes everything on the device. The only thing that can leave it without the person
sending something is **optional usage analytics** (PostHog), which is **off by default** and turned on in
Settings. Apple makes you disclose data collection even when it is optional. So there are two honest
labels:

| | Label | What it takes |
|---|---|---|
| **A. As built today** | "Data Linked to You": Identifiers, Usage Data, Diagnostics (all for Analytics, no tracking) | Nothing. The tables below are for this. |
| **B. Cleanest for a privacy-first app** | **"Data Not Collected"** | Compile analytics out of the iOS/iPadOS build (the `posthog-rs` client and `analytics/` commands). Then answer "No" to "Do you or your third-party partners collect data from this app?" and delete the collected-data entries from `Sources/PrivacyInfo.xcprivacy`. |

I recommend **B** for the App Store build if the analytics are not essential: it matches the product's
promise and removes a whole class of review questions. Keep analytics in the Mac build if you want them.
If you keep analytics on iOS, use **A**.

## Label A: answers for the "As built" option

**Do you or your third-party partners collect data from this app?** Yes.

**Do you or your third-party partners use data for tracking?** No. Nothing is combined with other
companies' data for advertising, and nothing is shared with data brokers.

| Data type (Apple's name) | Collected | Linked to the person | Used for tracking | Purpose |
|---|---|---|---|---|
| **Identifiers › User ID** | Yes, only if analytics is switched on | Yes | No | Analytics |
| **Usage Data › Product Interaction** | Yes, only if analytics is switched on | Yes | No | Analytics |
| **Diagnostics › Other Diagnostic Data** (errors, app and OS version) | Yes, only if analytics is switched on | Yes | No | Analytics |

Why "linked": the analytics client sends a random per-install id (`user_<time>_<random>`, stored on the
device, `src/lib/analytics.ts`) with each event. It is not an account or a name, but it is a persistent
identifier, so Apple treats the data as linked to the person's device. If you stop sending that id, the
answer becomes "not linked".

What an analytics event contains (when switched on): the random id, platform, OS and app version, which
feature or button was used, error codes, and for a started meeting a random meeting id and timestamp.
Sensitive keys are stripped before sending (`SENSITIVE_ANALYTICS_KEYS` in `analytics/analytics.rs`). It
never includes audio, transcripts, titles, names or calendar data. Verify this against the build you ship.

## What Skjald does **not** collect

These never reach us, and are not "collected" in Apple's sense because nothing leaves the device for us
or a partner:

- **Audio recordings, transcripts, outcomes, corrections, notes**: stored on the device only.
- **Voice prints** (numeric speaker embeddings, to recognise a named speaker in later meetings): stored on
  the device only; switch and "Forget all voice prints" in Settings › Privacy › Voices. Apple lists
  "Audio Data" and biometric-style data as sensitive, so this is the first thing a reviewer may ask about:
  the answer is that it stays on the device and is never transmitted.
- **Calendar events and attendee names**: read on the device through EventKit (read-only). Skjald never
  changes an event. Attendee names are kept with the meeting on the device.
- **Contacts, location, health, photos, browsing history, purchases, financial info, search history**: none.
  The in-app purchase (Skjald Cloud, behind a flag that is off) goes through Apple; Skjald has no server.
- **Microphone**: used while recording; processed on the device.

## Things that can leave the device because the person chose it

Not "collection" by us, but a reviewer may ask:

- **Send** (Mail, PDF, Word, a webhook the person enters). It goes where they send it.
- **Google or Outlook calendar sign-in** (optional). Events flow from the provider to the device; tokens
  stay on the device.
- **Model downloads** from public hosts reveal an IP address to that host, like any download. No meeting
  data is involved. (Apple does not require this as collection; mention it in the policy, which it is.)
- **Cloud language models** are Mac-only and optional; iPhone and iPad use only the on-device model.

## Likely review questions, with answers

- **Why HealthKit on the watch?** The watch app holds an `HKWorkoutSession` only to keep recording alive
  while the wrist is down (`SkjaldWatch/Experiment.swift`). It reads and writes no health data
  (`NSHealthShareUsageDescription` / `NSHealthUpdateUsageDescription` say so). **This is the most likely
  rejection risk.** Apple's guideline is that HealthKit be used for health and fitness. If review pushes
  back, the fallback is the `workout-processing` background mode without HealthKit, or dropping the
  keep-alive; say which you prefer before you submit.
- **Why do you need background modes?** `audio`: keeps recording while the phone is locked. `fetch`
  (BGAppRefreshTask): refreshes meeting reminders from the calendar so a new event is not missed.
  `workout-processing` (watch): see above.
- **Why do you read the calendar?** To remind the person before a meeting, to name the recording and to
  pre-fill who is in the room. Read-only, on the device. The usage string says the same.
- **Export compliance:** `ITSAppUsesNonExemptEncryption` is `false` (only HTTPS and OS-provided
  encryption).
- **Privacy policy URL:** `site/privacy.html` once the site is deployed. App Store Connect needs a live URL.
- **Account deletion:** not required: there are no accounts.

## Privacy manifests (`PrivacyInfo.xcprivacy`)

Required since 2024 for apps that use certain system APIs. Added, one per bundle that needs it:

| Bundle | File | Declares |
|---|---|---|
| App | `gen/apple/Sources/PrivacyInfo.xcprivacy` | No tracking. The three collected types above (analytics). Required-reason APIs: UserDefaults `CA92.1`, file timestamps `C617.1`, disk space `E174.1` and `85F4.1` (the low-storage notice), system boot time `35F9.1` (measuring elapsed time; declared because Rust's monotonic clock on Apple platforms is the kind of call Apple's scanner reports under this category, which the privacy report will confirm or not) |
| Watch app | `gen/apple/SkjaldWatch/PrivacyInfo.xcprivacy` | UserDefaults `CA92.1`, `1C8F.1` (shared App Group) |
| Complication | `gen/apple/SkjaldWatchComplication/PrivacyInfo.xcprivacy` | UserDefaults `1C8F.1` |
| Live Activity | `gen/apple/SkjaldLiveActivity/PrivacyInfo.xcprivacy` | UserDefaults `CA92.1` |

The watch and complication manifests were confirmed to be bundled in a simulator build. **These
declarations come from reading the code, not from Apple's tooling.** Before submitting:

1. Archive, then **Product › Archive › Distribute › … › Generate Privacy Report** (or Xcode's "Privacy
   Report" for the archive). It lists every required-reason API the *whole* app uses, including from
   static libraries. Add whatever it finds.
2. Check the bundled third-party code for its own manifest and signature: `llama.framework`
   (`fetch-ios-llama-framework.sh`) and the statically linked ONNX Runtime / whisper. Apple requires a
   manifest for listed "commonly used SDKs"; these probably are not on the list, but confirm in the
   report.
3. If you take option B, remove the three `NSPrivacyCollectedDataType` entries from
   `Sources/PrivacyInfo.xcprivacy` so the manifest and the label agree.

## Before you press Submit

- [ ] Decide A or B, and make the manifest, the label and `PRIVACY_POLICY.md` all say the same thing.
- [ ] Policy URL is live and matches `PRIVACY_POLICY.md` (voice prints and calendars are in it).
- [ ] Generated the privacy report from a real archive and reconciled it with the manifests.
- [ ] Decided what to do if HealthKit is questioned (above).
- [ ] Reviewer notes written: how to record (grant the microphone), where the calendar prompt appears, that
      iPhone records the room only, and a test calendar event for them to see a reminder.
- [ ] Re-read this file after any change that adds a network call, an SDK, or a new kind of stored data.
