# App Review notes (template)

Paste the block below into App Store Connect > App Review Information > Notes. Items in `[brackets]` are for
you to fill in or confirm; nothing here has been checked against a live review build.

---

**Skjald records meetings and writes them up on the device. Skjald Cloud is optional.**

**Recording (no account needed)**
1. Open the app and finish the first-run steps. Tap Allow on the microphone prompt.
2. Tap the Record button, speak for 20 seconds, tap Stop. The app transcribes and writes the meeting up on
   the device. A one-time model download happens on first run (Wi-Fi recommended). The download is about 1.2 GB on a 3 to 4 GB phone and up to about 3.2 GB on an 8 GB phone (the speech model plus the writing model); the app shows the exact size first.
3. iPhone records the microphone only: the room, not other apps or calls.

**Why the app asks for these**
- Microphone: recording the meeting.
- Calendar (optional): reminders before a meeting and names for the people in it. Read-only, on the device,
  through Apple Calendar only in this version (there is no Google or Outlook sign-in).
  To see it: add an event starting in 10 minutes in the Calendar app, then Settings > Meetings > Apple Calendar.
- Notifications (optional): meeting reminders and "Your meeting is ready".
- Background modes: `audio` keeps a recording going with the screen locked; `fetch` refreshes meeting
  reminders; `remote-notification` tells the app a Cloud job has finished.

**Skjald Cloud (optional subscription, Settings > Skjald Cloud)**
- Sign in with Apple (or an emailed 6-digit code). Delete account is in the same screen.
- Subscriptions are bought with In-App Purchase in the sandbox: Personal Cloud (`3002`) and Business
  (`3003`). Restore Purchases is on the plan sheet. Terms of Use and Privacy Policy are linked there.
- With Process on: Cloud, the recording is uploaded for transcription and deleted by the service when
  transcription ends; the result is deleted after pickup or 24 hours. Device is the default.
- Personal and Business differ only in the hours a month (10 and 30). Neither lists a feature that is not built.

**Apple Watch**
A companion that records on the wrist and sends the audio to the iPhone. It needs a paired Apple Watch to try.
Start a recording on the watch, stop it, and the meeting appears on the iPhone. No HealthKit.

**Contact:** Sebastian Krumhausen, +45 40 85 06 43, sebastian@meshfirm.com
**Privacy policy:** https://skjald.app/privacy
**Support:** https://skjald.app/support
**Terms:** Apple's standard licence agreement [unless a Terms page is published]. Say so in the App Store description.

---

## Before you paste it

- [ ] Every `[bracket]` is filled in or removed.
- [ ] Do the steps yourself on a TestFlight build signed by the paid team, including Sign in with Apple and a
      sandbox purchase.
- [ ] The privacy label in App Store Connect is Label B (`docs/APP_STORE_PRIVACY.md`).
