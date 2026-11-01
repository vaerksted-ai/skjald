# App Store privacy answers

What to enter in App Store Connect › App Privacy, and why. Everything below comes from the code as of
this commit, but **these are answers you submit under your own name: read them, check them against the
build you ship, and have whoever signs off on privacy review them.** I could not enter anything into App
Store Connect, and I am not a lawyer.

The privacy policy text is `PRIVACY_POLICY.md` (also `site/privacy.html`). The privacy manifests are the
`PrivacyInfo.xcprivacy` files listed at the end.

## The decision: Label B (the native app, Skjald Cloud on)

**Label B, "Data Linked to You": Email Address, User ID, Purchase History, Audio Data and Other User Content,
all for App Functionality, no tracking.** It replaces the earlier Label A (analytics), which described the
retired Tauri iOS app. The native app has **no analytics client** (no PostHog, nothing in `skjald-ios` or the
core), so nothing leaves the device unless the person uses Skjald Cloud or sends something themselves.
Apple requires the disclosure even though Cloud is optional and Device is the default.

This is exactly what `skjald-ios/Resources/PrivacyInfo.xcprivacy` declares. The label and the manifest must
agree; change them together.

## Label B: the answers to enter

**Do you or your third-party partners collect data from this app?** Yes (only when Skjald Cloud is used).

**Do you or your third-party partners use data for tracking?** No. Nothing is combined with other
companies' data for advertising, and nothing is shared with data brokers.

| Data type (Apple's name) | What and when | Linked to the person | Used for tracking | Purpose |
|---|---|---|---|---|
| **Contact Info › Email Address** | The address used for the emailed sign-in code (Sign in with Apple may hand over a relay address) | Yes | No | App Functionality |
| **Identifiers › User ID** | The Skjald Cloud account id | Yes | No | App Functionality |
| **Purchases › Purchase History** | The signed App Store transaction registered with the account | Yes | No | App Functionality |
| **User Content › Audio Data** | The recording sent for a Cloud write-up; deleted by the service when transcription ends | Yes | No | App Functionality |
| **User Content › Other User Content** | The transcript text sent for a Cloud write-up or "Write it up again"; deleted after pickup or 24 h | Yes | No | App Functionality |

Why "linked": each of these belongs to a Skjald Cloud account. Retention is in `docs/CLOUD_PRIVACY.md`; the
policy text must say the same (legal sign-off on that file is still pending).

**If Sync is ever turned on** (`SettingsFlags.sync`, off in this build), meeting content is stored by the
service and the label, the manifest and the policy all change. It is not part of this submission.

## What Skjald does **not** collect

These never reach us, and are not "collected" in Apple's sense because nothing leaves the device for us
or a partner:

- **Audio recordings, transcripts, outcomes, corrections, notes**: stored on the device only, **unless the
  person chooses Process on: Cloud** (the Label B rows above).
- **Voice prints** (numeric speaker embeddings, to recognise a named speaker in later meetings): stored on
  the device only; switch and "Forget all voice prints" in Settings › Privacy › Voices. Apple lists
  "Audio Data" and biometric-style data as sensitive, so this is the first thing a reviewer may ask about:
  the answer is that it stays on the device and is never transmitted.
- **Calendar events and attendee names**: read on the device through EventKit (read-only). Skjald never
  changes an event. Attendee names are kept with the meeting on the device.
- **Contacts, location, health, photos, browsing history, financial info, search history**: none.
  Payment goes through Apple (StoreKit); Skjald never sees card details. The Skjald Cloud service receives
  only the signed transaction (Purchase History above).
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

- **Does the watch app use HealthKit?** No. It used to (a workout session to stay alive with the wrist
  down); that was removed because HealthKit is for health and fitness, so there is no HealthKit
  entitlement, framework or usage string. The watch records through the `audio` background mode instead.
  That has not been tested on a watch for a long recording yet (`docs/DEVICE_TESTING.md` section 7), which
  is why the watch app is still not in the first build.
- **Why do you need background modes?** `audio` (iPhone and watch): keeps recording while the device is
  locked or the wrist is down. `fetch` (BGAppRefreshTask, iPhone): refreshes meeting reminders from the
  calendar so a new event is not missed.
- **Why do you read the calendar?** To remind the person before a meeting, to name the recording and to
  pre-fill who is in the room. Read-only, on the device. The usage string says the same.
- **Export compliance:** `ITSAppUsesNonExemptEncryption` is `false` (only HTTPS and OS-provided
  encryption).
- **Privacy policy URL:** `site/privacy.html` once the site is deployed. App Store Connect needs a live URL.
- **Account deletion:** required once Sign in with Apple creates accounts. The native app has it (Settings > Skjald Cloud > Delete account), so this no longer reads "not required". (The Tauri-era text above assumed no accounts.)

## Privacy manifests (`PrivacyInfo.xcprivacy`)

Required since 2024 for apps that use certain system APIs. Added, one per bundle that needs it:

| Bundle | File | Declares |
|---|---|---|
| App (native, `skjald.vaerksted.ai`) | `skjald-ios/Resources/PrivacyInfo.xcprivacy` | No tracking. No analytics client in this app. Collected only when Skjald Cloud is used, all linked to the person, none for tracking, purpose App Functionality: Email Address and User ID (sign-in), Purchase History (the signed transaction registered with the account), Audio Data and Other User Content (the audio or transcript sent for a Cloud write-up). Required-reason APIs as in the next row. **The App Store Connect label has to say the same (Label B above); if it was filled in earlier it may still say Label A (analytics), which is wrong for this app.** |
| App (retired Tauri iOS app) | `gen/apple/Sources/PrivacyInfo.xcprivacy` | No tracking. Three analytics types (the Label A of the Tauri app; not this submission). Required-reason APIs: UserDefaults `CA92.1`, file timestamps `C617.1`, disk space `E174.1` and `85F4.1` (the low-storage notice), system boot time `35F9.1` (measuring elapsed time; declared because Rust's monotonic clock on Apple platforms is the kind of call Apple's scanner reports under this category, which the privacy report will confirm or not) |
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
3. Keep the five `NSPrivacyCollectedDataType` entries in `skjald-ios/Resources/PrivacyInfo.xcprivacy`: the manifest and
   the label must agree.

## Decisions for the first submission

- **Label B** (Cloud on, no analytics): submit "Data Linked to You" as in the table above.
- **The Apple Watch app IS in the first App Store build** (`SKJALD_EMBED_WATCH` is `YES` in `skjald-ios/watch.yml`),
  by the founder's decision on 2026-11-01. Wrist-down recording is **not proven** on a real watch (the 30 to 60
  minute test in `docs/DEVICE_TESTING.md` section 7). It has no HealthKit, and uses the microphone with the
  `audio` background mode. If the test fails, set the switch to `NO` and run `xcodegen generate` before the next
  build. The watch targets carry their own privacy manifests (see the table above).

## Before you press Submit

- [ ] The label (B), the manifest and `PRIVACY_POLICY.md` all say the same thing: Cloud-only collection, linked to the account, no tracking, no analytics.
- [ ] Policy URL is live and matches `PRIVACY_POLICY.md` (voice prints and calendars are in it).
- [ ] Generated the privacy report from a real archive and reconciled it with the manifests.
- [ ] Nothing in the archive mentions HealthKit (no entitlement, framework or usage string): check the built app.
- [ ] Reviewer notes written: how to record (grant the microphone), where the calendar prompt appears, that
      iPhone records the room only, and a test calendar event for them to see a reminder.
- [ ] Re-read this file after any change that adds a network call, an SDK, or a new kind of stored data.

## Entering it in App Store Connect (click by click)

Where: App Store Connect > your app > **App Privacy** (left sidebar, under General) > **Get Started** or **Edit**.
Only someone with the Account Holder, Admin or App Manager role can publish it. Nothing here is entered
for you; check each answer against the build you ship.

1. **"Do you or your third-party partners collect data from this app?"** Yes.
2. Tick exactly these five data types, and nothing else:
   - Contact Info > **Email Address**
   - Identifiers > **User ID**
   - Purchases > **Purchase History**
   - User Content > **Audio Data**
   - User Content > **Other User Content**
3. For **each** of the five, the three follow-up questions are the same:
   - *How is this data used?* **App Functionality** only. Leave Analytics, Advertising, Product Personalization
     and "Other Purposes" unticked.
   - *Is it linked to the user's identity?* **Yes.**
   - *Do you use it for tracking?* **No.**
4. Do **not** tick Usage Data, Diagnostics, Location, Contacts, Health, Photos, Browsing/Search History,
   Financial Info or Sensitive Info. The in-app diagnostics log stays on the device and is sent only if the
   person chooses to send it.
5. **Publish.** The page then shows the "Data Linked to You" card that customers see.
6. Also check, on the **App Information** page: **Privacy Policy URL** `https://skjald.app/privacy`
   (live). The optional "Privacy Choices URL" can stay empty.

Why audio is listed although Device is the default: Apple counts data as collected when it leaves the device
for the developer's service, even if only some people choose that. If a counsel review decides otherwise,
change this section, the manifest and the policy together.

If Label A (analytics) is already saved there, change it; do not add Label B on top of it.
