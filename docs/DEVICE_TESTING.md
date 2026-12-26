# Device test checklist

Everything below has been compiled and unit-tested, but **none of it has run on a device or against a
real calendar**. Work through this before shipping. Tick what passes; write down what does not, with the
screen, the steps and what you saw.

## Setup

```bash
export APPLE_DEVELOPMENT_TEAM=XXXXXXXXXX          # your 10-char team id
cd frontend/src-tauri/gen/apple && xcodegen generate && cd -
cd frontend && npx tauri ios build --debug -t aarch64 --export-method debugging
# install: see "Installing on a device" in CLAUDE.md (devicectl)
```

- A free Personal Team may refuse the watch App Group (`group.skjald.vaerksted.ai.watch`) and the Live
  Activity / complication extensions. If signing fails, note which capability and test the rest.
- Re-grant permissions after every rebuild; they are tied to the signature.
- Use a calendar with real events: one **iCloud**, one **Exchange or Google synced through iOS**, one
  **shared**, and one **subscribed** (e.g. a sports calendar). Add one event 20 minutes from now.

## 1. First run (iPhone)

- [ ] Intro → Microphone (system prompt appears only after tapping Allow) → Calendar → Notifications → model download.
- [ ] Calendar step: "Use the calendars on this iPhone" shows the system prompt; allowing moves on; denying shows a toast and stays.
- [ ] Notifications step: explains first, then the system prompt. "Not now" still ends up asking at the end (known).
- [ ] Progress bar reads sensibly (4 steps).

## 2. Apple Calendar (iPhone and iPad)

- [ ] Settings › Meetings: Apple Calendar row shows Turn off / Allow / Open Settings correctly for granted / not asked / denied.
- [ ] "Calendars to use": every calendar listed under its account. Subscribed and birthday calendars are **off** by default.
- [ ] Toggle a calendar off → its events leave Home within a few seconds; on → they return.
- [ ] Home "Today" lists today's timed events; all-day, declined, cancelled and "free" events are **not** shown.
- [ ] A meeting that is on both Apple Calendar and a connected Google/Outlook account appears **once**.
- [ ] Deny access in iOS Settings, return to Skjald: the row explains it; Home shows the calendar-off card.

## 3. Reminders

- [ ] Settings › Notifications: Off / 5 / 10 / 15 min. Create an event N minutes out → notification arrives at the right time with "{title} starts in N minutes".
- [ ] Move the event, then foreground Skjald: the old reminder is gone, the new one fires.
- [ ] Delete the event, foreground: no reminder.
- [ ] **Record** on the notification (app running, backgrounded): opens Skjald and starts a recording titled from the event, consent card pre-filled with the attendees (if Announce is on).
- [ ] **Record** with the app **force-quit** (cold launch): same result. Wait ≥ 5 minutes, tap an old Record: it must be ignored.
- [ ] **Not now** dismisses without opening the app.
- [ ] The Home Today pill within 15 minutes of an event does the same as the notification's Record.
- [ ] After stopping, open the session: `calendarEvent` (id + source) is stored. There is no UI yet: check the `calendar_event_id` / `calendar_source` columns and the meeting folder's `metadata.json`.

## 4. Background refresh (the risky one)

1. Run from Xcode with the debugger attached. Open Skjald once so it writes its reminder config.
2. Add an event 25 minutes out in the Calendar app, **without** opening Skjald.
3. Background Skjald, pause the debugger and run:
   `e -l objc -- (void)[[BGTaskScheduler sharedScheduler] _simulateLaunchForTaskWithIdentifier:@"skjald.vaerksted.ai.refresh"]`
4. Continue. Expect: a reminder is scheduled for the new event; `UserDefaults` key `skjald.reminders.lastRefresh` records the outcome.
- [ ] The app launches normally (BGTaskScheduler registration happens in `main.mm` before `start_app`; if the app crashes at launch with "All launch handlers must be registered", that is the bug).
- [ ] A Google/Outlook-only reminder is **not** cancelled by the task.
- [ ] Reminders off, or Background App Refresh off in iOS Settings: the task does nothing and says why in `lastRefresh`.
- [ ] Record / Not now buttons still appear on a reminder delivered while the app is not running.

## 5. Recording

- [ ] Record, tap the wave: marker with ripple; notes sheet works; counter reads out once a minute in VoiceOver ("Recording, 2 minutes").
- [ ] Status label top right opens "Language of this meeting"; switching to Dansk/English changes later chunks only; a new recording resets to Auto-detect.
- [ ] Take a phone call during recording: interruption card, Resume works, nothing lost.
- [ ] Tap Record during a phone or FaceTime call: "A call is in progress on this phone…", not the raw "Session activation failed" (561017449). End the call, Record works.
- [ ] Start a take from a Shortcut, the Action button or a reminder's Record with the app closed: it starts (the audio session is retried for 2 s while the app comes forward).
- [ ] Low storage (< 500 MB) shows the notice; the two-hours-in notice is covered by unit tests only; a real two-hour recording is optional.
- [ ] Kill the app mid-recording, reopen: the "Your recording was recovered" card, Write it up / Discard.

## 6. Live Activity, Shortcuts, Control Center

- [ ] Lock Screen Live Activity: Mark adds a marker; Stop stops and writes up. Dynamic Island compact and expanded look right.
- [ ] Shortcuts: Start recording, Stop and write up, Add a mark, Send the last outcome. Try with Siri.
- [ ] Control Center / Lock Screen Record control (iOS 18): starts recording from cold.
- [ ] Action button (Ultra, if available).

## 7. Apple Watch

- [ ] **The deciding test: recording with the wrist down.** Start a recording, lower the wrist, leave the screen asleep for **30 to 60 minutes** (talk or play audio near it now and then). Raise the wrist: the timer should show the full time and the take should have no gap. Note battery before and after (`Experiment.lastRun` in a debug build shows it). If the recording stopped or has holes, `UIBackgroundModes: audio` is not enough: the fallback is foreground-only watch recording, not HealthKit.
- [ ] Interruptions with the wrist down: a notification, a timer and a phone call arrive during a recording. After each, the recording either carries on or the watch says "Recording paused" (a notification) and the app shows "Paused. Tap to continue"; tapping continues; ignoring it for 10 minutes saves the take as it is and it appears on the phone.
- [ ] The first recording asks for notification permission once, after audio starts (so "Recording paused" can reach the wrist).
- [ ] Settings › Apple Watch appears **only** when a watch is paired; Status, Meeting reminders, Upload from the watch.
- [ ] Record on the watch: waveform, timer, tap to mark, Stop. "Saved on watch" → "Waiting for iPhone" when out of range → "Sending" → the phone shows a WATCH-tagged row → write-up → watch "Ready on iPhone".
- [ ] Complication: circular, rectangular (shows the next meeting), inline; tap opens straight into recording.
- [ ] Mirrored reminder on the watch: Record starts a watch recording; Not now dismisses.
- [ ] Announce on: "Tell the room" → "Said it, start". Strict region: "Ask on iPhone" opens the participant card on the phone; "n of m agreed" updates on the watch; Start enables when everyone agreed.
- [ ] Handoff: "Open on iPhone" opens the session.

## 8. Mac

- [ ] First use: the Calendars permission prompt appears (check an **ad-hoc signed** build; the entitlement `com.apple.security.personal-information.calendars` must be applied). Settings › Meetings lists the same calendars.
- [ ] Reminder banner "Standup starts in 5 minutes" with **Record** / **Not now**; Record works with the window closed and names the take after the event.
- [ ] Menu bar template icon (black/white); dot while recording; left click stops; Show in Dock + menu bar icon cannot both be off.
- [ ] System Audio Recording is asked on the first Record, not in onboarding.

## 9. Privacy and accessibility spot checks

- [ ] No calendar data leaves the device (watch the network with Proxyman/Little Snitch during a calendar refresh).
- [ ] VoiceOver: Home, Record, Outcome and Settings are all reachable in a sensible order; toggles announce on/off.
- [ ] Dynamic Type at the largest accessibility size: note which screens clip (the UI is px-based; this is a known gap).
- [ ] Reduce Motion and Reduce Transparency: nothing disappears; animations fall back to a short fade.

## 10. Encryption at rest (iPhone and iPad)

Written without a device; none of it has been run. See `docs/ENCRYPTION.md`.

1. With a passcode set: Settings > Privacy > Processing record. Storage should say "encrypted at rest by
   iOS Data Protection". Run from Xcode and look for `data-protection: N items, M changed, 0 failed, 0
   not read back as set` in the log.
2. Remove the passcode (Settings > Face ID & Passcode > Turn Passcode Off), reopen the record. Storage
   must say "Set a passcode so iOS can encrypt what is stored on this iPhone." and must not say
   "encrypted at rest". Turn the passcode back on; the claim returns.
3. Lock the phone mid-recording for a few minutes, unlock, stop. The recording must be complete (this
   is why the class is `completeUntilFirstUserAuthentication`, not `complete`).
4. Restart the phone, do not unlock, trigger a Shortcut/Action-button start if available: expect it
   to be unable to read the data until first unlock (the check is only that nothing crashes).
5. Simulator: the record must show no encryption claim (no Data Protection there), not a false one.
6. Confirm the app still launches and opens its database after upgrading from a build before this
   change (existing files get the class set in place).

## Send a file to Skjald (Open in, Share, Open With)

Written without a device or another app; none of it has been run. No app extension: Skjald is
offered under "Copy to Skjald" / "Open in" (not in the share sheet's top row). Declared in
`frontend/src-tauri/Info.plist`, received as `RunEvent::Opened` (`src/import_inbox.rs`).

1. Rebuild and reinstall (a plist change needs a fresh install). Voice Memos > a memo > Share > scroll
   the app row, or "Save to Files" first. Skjald should appear (maybe under "More"). Tap it: the app
   opens with the import sheet on the file, title filled in.
2. Files app > long-press a .m4a / .mp3 / .wav / .caf > Share > Skjald. Same.
3. WhatsApp or Messages voice note (an .opus / .m4a), a Zoom recording (.mp4 / .m4a) and a .txt
   transcript. An .opus or .mp4 may not list Skjald if the sending app exports a type we did not
   declare: note which, that is a plist gap, not a bug.
4. Cold launch: force-quit Skjald, then Share a file to it. The sheet must open on first paint
   (the path waits in the core until the webview takes it). Do it again while the app is in the
   background (warm).
5. Recording: start a recording, switch to Voice Memos, send a file to Skjald. The recording must not
   stop or notice; on returning, a toast says the file waits. After Stop the sheet opens on it.
   Same while an import runs ("One at a time" must not be what you see; it opens after).
6. Dismiss the sheet without importing, then check the file is gone: the app cache folder
   `import-inbox` is empty (Xcode > Devices > Download Container). Also after a finished import.
7. Send a .pdf: Skjald should not be offered. Send a corrupt .m4a: the sheet shows the validation
   error, not a crash.
8. Mac: right-click a .m4a > Open With > Skjald; drop a file on the Dock icon (app closed and open).
   Check `plutil -p /Applications/Skjald.app/Contents/Info.plist` has `CFBundleDocumentTypes`;
   if the Tauri bundler dropped it, add `bundle > fileAssociations` instead. The original file must
   still be where it was.
9. The import sheet's footer line ("Or share any audio file...") shows on iPhone, iPad and Mac.
10. Free Personal Team: confirm nothing here needed an App Group or a capability (it should not).

## Skjald Cloud upload (iPhone, background URLSession)

What is being tested: in Cloud mode the phone records only, then uploads the audio through a native
background `URLSession` (`CloudUploader.swift` in `tauri-plugin-recording-session`, glue
`src/cloud_upload_ios.rs`). The system keeps sending with the phone locked or the app suspended and
relaunches the app when the answer arrives. **None of this has run on a device yet.**

Setup: the service must be reachable from the phone (a public URL, or your Mac's LAN address with
the service listening on 0.0.0.0; plain http needs an ATS exception, prefer https). In Settings >
Skjald Cloud enter the URL and token, choose Process on: Cloud (needs `ENABLE_SKJALD_CLOUD` and
`BACKEND_AVAILABLE`). Use `NEXT_PUBLIC_SKJALD_CLOUD=1`. Watch the service log (`job_received`).

Free Personal Team: a background `URLSession` needs **no capability and no Background Modes entitlement**
(not `fetch`, not `processing`), so it signs on a free team. What a free team cannot do here is
change nothing; the 7-day profile expiry applies as usual.

1. Baseline, foreground: record 2 min, Stop. Processing shows an upload percentage that rises, then
   "writing". The service log shows one upload, `Content-Length` set. Pass: outcome appears.
2. **Lock during upload** (the main test): record ~2 min of speech (a longer take, 10 min, gives more
   time), Stop, and as soon as the progress shows, press the side button. Wait until the service log
   shows the job received (watch the Mac, not the phone). Unlock: the app must show the job as already
   running or finished, not "upload failed", and must not upload again (the service log must show exactly
   one `POST /v1/jobs`). Pass: one job, outcome arrives.
3. **Home button / other app**: as 2 but switch to Safari for the duration. Same pass.
4. **Crash or jetsam kill mid-upload** (not a force quit): hard to trigger; from Xcode, Stop the debug
   session while uploading, then launch the app from the icon. Pass: the transfer continued without the
   app; on launch `cloud_upload_ios::pending()` lists it and `take_finished` yields the job id.
5. **Swipe-up force quit mid-upload**: iOS cancels background transfers when the person force quits
   (documented Apple behaviour, expected here). Relaunch: the record must be `failed` with
   `retryable`, and the take must restart the upload from the start (service log: a second
   `POST /v1/jobs`, the first never completed so no duplicate job). Pass: outcome arrives after the
   restart and the audio is not lost.
6. **Airplane mode**: start an upload, enable Airplane mode for 1 minute, then disable it. Pass: the
   progress stalls, resumes by itself, and finishes; no error shown. (Background sessions wait for
   connectivity for up to 24 h, `timeoutIntervalForResource`.) Also enable it *before* tapping Stop: the
   upload must wait and start by itself when the network returns.
7. **Wi-Fi to cellular**: start on Wi-Fi, walk out of range (or turn Wi-Fi off) mid-upload. Pass: it
   continues on cellular (`allowsCellularAccess` is on) or fails over; check the data use is acceptable
   (an hour of AAC at 32 kbps is about 15 MB). Settings > Cellular > Skjald: Cellular Data on.
8. **Low Power Mode** on during the upload: it should still finish (the session is not discretionary).
9. **Relaunch by the system**: lock the phone, upload a 20+ min take; when the transfer completes iOS may
   relaunch the app in the background. Unlock and check: Xcode console shows
   `[skjald-cloud-upload] handleEventsForBackgroundURLSession hook added: true` at launch and no
   "no AppDelegate class" line. If that line is missing, the hook was not installed (tao class not yet
   declared when the plugin set up); transfers still work, only the system's snapshot of the app is
   refreshed less eagerly.
10. Token rejected: sign the install out on the service (or change the token), upload: the Processing
    screen must say not signed in, not "upload failed" with HTTP codes.
11. Files: after a finished or cancelled upload `Application Support/cloud-uploads/` (Xcode > Devices >
    Download Container) holds no `*.body` file; `state.json` has no entry for a taken upload and never
    contains the token (`grep -c Bearer`, expect 0).

A pass: steps 2, 3, 5, 6 with exactly one finished job per recording and no leftover body file. Known
limits: a force quit restarts the upload; the job keeps running on the service while the app is
suspended, but the app only polls for it (and posts the outcome-ready notification) while it runs or
after the person opens it. Section 11 adds a BGAppRefresh job (`skjald.vaerksted.ai.cloudpoll`) and a push path.

## 11. Skjald Cloud account layer (iPhone): Sign in with Apple, push, locked-phone notification

Needs a **paid Apple Developer Program team**. A free Personal Team cannot provision Sign in with Apple
or Push Notifications; the default build deliberately does not ask for them, so email sign-in works
there and these three features are simply off (Sign in with Apple answers "Sign in with Apple is not
available in this build", push registration is skipped, the app launches normally).

**Enable them (owner, once, then per generate):**
1. developer.apple.com > Identifiers > `skjald.vaerksted.ai`: tick **Sign in with Apple** (Enable as a
   primary App ID) and **Push Notifications**. Create an APNs auth key (.p8) and give the service
   `APNS_KEY_P8`, `APNS_KEY_ID`, `APNS_TEAM_ID`, `APNS_TOPIC=skjald.vaerksted.ai`.
2. Generate the project with the paid entitlements (LOCAL MODIFICATION 12):
   `cd frontend/src-tauri/gen/apple && SKJALD_PAID_TEAM=1 APPLE_DEVELOPMENT_TEAM=XXXXXXXXXX xcodegen generate`.
   Without `SKJALD_PAID_TEAM` the app target uses the empty `skjald_iOS.entitlements`. Check:
   `grep CODE_SIGN_ENTITLEMENTS skjald.xcodeproj/project.pbxproj` shows `skjald_iOS.paid.entitlements`
   (applesignin + `aps-environment: development`; Xcode's App Store export re-signs it `production`).
3. Build and install as usual (`APPLE_DEVELOPMENT_TEAM` set). Xcode may also show the capabilities under
   Signing & Capabilities; they come from the file, nothing to tick by hand.
   Go back to a free team: run `xcodegen generate` again without `SKJALD_PAID_TEAM`.

**Sign in with Apple**
1. Settings > Skjald Cloud > Sign in with Apple. The system sheet asks for the email only. Expect: signed in,
   status shows the account. Cancel the sheet instead: expect "Sign in was cancelled", no error banner.
2. Free-team build: the button answers "Sign in with Apple is not available in this build"; email sign-in works.
3. Sign in on a second device with the same Apple ID: same account, same trial/plan.

**Purchase bound to the account**
4. Signed in, buy the plan (Xcode StoreKit config or sandbox). The signed transaction's payload has
   `appAccountToken` equal to `account.appAccountToken` from `GET /v1/me`; the service accepts it at
   `PUT /v1/entitlements/apple`. Signed out (no token) the purchase still opens; a malformed token is
   refused before the payment sheet ("The account token is not a valid UUID").

**Push**
5. After sign-in the app registers the device token (`PUT /v1/devices/push`; service log or table shows
   `development` for an Xcode build, `production` for TestFlight). Log lines: `[skjald-cloud-push] added
   application:didRegisterForRemoteNotificationsWithDeviceToken:` at launch (Console.app).
6. Submit a cloud job, lock the phone. When it is done: ONE banner "Your meeting is ready" (the service's
   alert), no meeting text. Open the app: the outcome is already fetched (`cloud-push-received` reached the
   core). Allow Notifications first (the app asks at onboarding); with them off there is no banner but the
   silent push still wakes the app.
7. Force-quit the app and repeat: a silent push does not launch a force-quit app (iOS rule); open it and the
   result is fetched by the normal resume.

**Locked-phone completion without a push** (no APNs key, Low Power Mode off, Background App Refresh on)
8. Submit a job, lock the phone, leave it. iOS runs `skjald.vaerksted.ai.cloudpoll` when it chooses (minutes
   to hours, no earlier than ~15 min). Expect ONE local notification "Your meeting is ready" per finished
   job, never repeated. To force a run, pause in Xcode's debugger and:
   `e -l objc -- (void)[[BGTaskScheduler sharedScheduler] _simulateLaunchForTaskWithIdentifier:@"skjald.vaerksted.ai.cloudpoll"]`.
9. The session token is in the Keychain only: `UserDefaults` keys `skjald.cloud.poll.*` hold the base URL,
   the client header, job ids and notified ids, never the token. Sign out: the Keychain item is deleted.

**Not verified at the time of writing (no device, no paid team):** every step above.

## Call audio (iPhone and iPad, `SKJALD_BROADCAST=1` build)

Scaffold, never run on a device; read `docs/IOS_SYSTEM_AUDIO.md` first. Build with
`SKJALD_BROADCAST=1 APPLE_DEVELOPMENT_TEAM=... xcodegen generate` (a team whose profiles can carry
`group.skjald.vaerksted.ai` on `skjald.vaerksted.ai` and `skjald.vaerksted.ai.Broadcast`), then `tauri ios build` and install.
Watch the extension in Instruments (Allocations, attach to `SkjaldBroadcast`) and Console (filter "call audio").

1. **Default build unchanged.** Without the variable, signing works on a free team, no Capture call audio control appears,
   Settings > Call audio says iOS cannot record the other side, onboarding says "Record the room".
2. **Availability.** With the variable, the control shows only while recording. Settings > Call audio describes Capture call
   audio. Onboarding says "Record the room or a call". A build signed without the group shows nothing and logs "not in this
   build".
3. **Picker.** Tap Capture call audio: a sheet "Skjald call audio" with a visible broadcast button. Tap it: the system sheet
   lists "Skjald call audio" (not "Skjald"). Start Broadcast, three-second countdown. Backgrounding the app dismisses our sheet.
4. **Consent gate (the important one).** (a) Start a broadcast from Control Centre's Screen Recording button *before* pressing
   Record, play a YouTube video, then look at the container (Xcode > Devices > Download Container): `broadcast-app-audio.ring`
   must hold no audio (zeros, `write_index` 0) and `broadcast-recording.gate` must not exist. (b) In a strict region (Germany)
   press Record and stay on the consent screen with the broadcast running: still no audio in the ring, no gate. (c) Confirm
   consent: the gate appears within a second and audio flows. (d) Stop: the gate is gone at once and the ring is zeroed within
   ~2 s; the red status pill ends. (e) Force-quit the app mid-recording with the broadcast running: within ~5 s the extension
   stops writing (ring `write_index` stops advancing); relaunch scrubs the ring.
5. **Audio.** Headphones on, YouTube in Safari: the system-only sink and the transcript contain it, labelled as the others.
   Then each call app (Teams, Meet, Zoom, WhatsApp; FaceTime and carrier calls are expected not to work). Record how each
   behaves, including whether a call app interrupts Skjald's microphone: **if yes, decision 6 in the doc (mic from the
   broadcast) becomes necessary.**
6. **Speaker on.** Loudspeaker call: is the remote voice doubled in the transcript (clean from the broadcast plus room sound)?
7. **Long call.** 30 minutes: extension memory stays well under 50 MB, the broadcast survives, no gaps (look for "samples were
   overwritten" in the log).
8. **Wording.** The reminder for an event with a video link says to tap Capture call audio; the no-link one is unchanged.

## Where to look when something fails

- Rust logs on iOS do not reach the console: use `xcrun devicectl device process launch --console …`, or Console.app filtered to the device.
- Background task result: `UserDefaults` key `skjald.reminders.lastRefresh`.
- Pending Record tap: `eventkit_take_pending_reminder_action`.
- Known limits: iOS decides when background refresh runs; `EKEventStoreChanged` does not wake a suspended app; Google/Outlook reminders are scheduled only when the app opens.
