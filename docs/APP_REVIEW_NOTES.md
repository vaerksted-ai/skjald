# App Review notes (for version 1.0, build 2611092244)

Paste the block below into App Store Connect > version 1.0 > App Review Information > Notes. It replaces the
notes now in App Store Connect, which say "no accounts, no sign-in and no purchases". That is no longer true:
this build has Skjald Cloud (`SettingsFlags.skjaldCloud = true`). Sync is off (`SettingsFlags.sync = false`).

Items in `[brackets]` could not be checked from the code. Fill them in or delete the line.

---

Skjald is a privacy-first meeting assistant. It records a meeting, writes down what was said and produces a short
outcome: a summary, the decisions and the to dos. By default recording, transcription and the written outcome run
on the device, so the audio stays on the phone. Skjald Cloud is an optional subscription; nothing in the app
requires it.

**Changes since the last review (guideline 5.1.1(iv))**
Every pre-permission screen now has one button, "Continue", which always opens the system permission prompt. There
is no "Allow ..." button and no "Not now" or "Later" button before a system prompt. Microphone and Calendar are
asked this way; if the person refuses in the system prompt, the app shows how to change it in Settings.

**To review recording (no account, no purchase)**
1. Open the app and go through the first-run screens. Tap Continue, then Allow on the microphone prompt.
2. Tap Record, speak for a minute, tap Stop, open the outcome.
3. The first launch downloads the speech and language models (1 to 3 GB). Use Wi-Fi and allow a few minutes.
4. iPhone and iPad record the microphone only.

**Why the app asks for these**
- Microphone: recording the meeting.
- Calendar (optional): reminders before a meeting and names for the people in it. Read-only, on the device.
- Notifications (optional): meeting reminders and "Your meeting is ready".
- Background modes: `audio` keeps a recording going with the screen locked; `fetch` refreshes meeting reminders;
  `remote-notification` tells the app a Cloud job has finished.
- Apple Watch app (included): records on the wrist and sends the audio to the iPhone. It asks for the microphone
  at the first recording.

**Skjald Cloud (optional, Settings > Skjald Cloud)**
- Sign in with Apple, or an emailed 6-digit code. Delete account is on the same screen.
- Subscriptions are bought with In-App Purchase: Cloud 29 (`3005`) and Cloud 59 (`3006`), monthly. Restore
  Purchases is on the plan sheet; Terms of Use (Apple's standard licence agreement) and Privacy Policy are linked
  there. Use a sandbox Apple Account.
- With Process on: Cloud, the recording is uploaded for transcription and deleted by the service when
  transcription ends; the result is deleted after pickup or after 24 hours. Device is the default.
- Voice prints and the audio of unsent recordings stay on the device.

**External services:** speech, speaker and language models are downloaded once from public model hosts (Hugging
Face and the model files' release pages). Apple Calendar is read through EventKit. Cloud processing goes to the
Skjald Cloud service only when the person chooses Cloud.

**Regional differences:** the app works the same in every region. The recording-consent wording differs for
Denmark, Germany and France; in Germany everyone must agree before a recording is kept.

**Contact:** Magnus Nøddegaard Hansen, +45 26 39 27 68, magnus@meshfirm.com (as already in App Store Connect)
**Privacy policy:** https://skjald.vaerksted.ai/privacy.html (redirects to skjald.app/privacy)
**Support:** https://skjald.vaerksted.ai/support.html (redirects to skjald.app/support)

---

## Reply for the Resolution Center

> Thank you for the review. We have changed the first-run permission screens for guideline 5.1.1(iv). The custom
> "Allow Microphone" button and the "Not now" button are gone. Each pre-permission screen now has a single
> "Continue" button that always opens the system permission prompt, and the same applies to Calendar. The new
> build (1.0, build 2611092244) is attached to this version. The review notes have been updated; they now
> describe the optional Skjald Cloud subscription as well.

## Before you submit

- [ ] Build 2611092244 shows as processed in TestFlight and is attached to version 1.0.
- [ ] Export compliance is answered (earlier builds say no non-exempt encryption).
- [ ] **Check subscriptions 3005 and 3006 for `MISSING_METADATA`** (last read 15 Dec: both lacked metadata). Each needs a
      review screenshot of the paywall, and the subscription group needs a localization (display name) in every locale
      the app ships. Until then Apple cannot review or sell them. The old 3002 and 3003 are retired and stay out of
      the version.
- [ ] Attach both subscriptions to the version (App Store Connect > version > In-App Purchases and Subscriptions).
- [ ] Server has `APPLE_ALLOW_SANDBOX=true` (the reviewer's purchases are sandbox) and the Sign in with Apple
      capability is on for `skjald.vaerksted.ai`.
- [ ] You ran the steps above yourself on the TestFlight build, on an iPad: allow, and refuse, the microphone.
- [ ] The privacy label in App Store Connect is Label B (`docs/APP_STORE_PRIVACY.md`).
- [ ] [Download size on first launch, confirmed on a device: ___]
