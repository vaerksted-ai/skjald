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
   Check `plutil -p /Applications/skjald.app/Contents/Info.plist` has `CFBundleDocumentTypes`;
   if the Tauri bundler dropped it, add `bundle > fileAssociations` instead. The original file must
   still be where it was.
9. The import sheet's footer line ("Or share any audio file...") shows on iPhone, iPad and Mac.
10. Free Personal Team: confirm nothing here needed an App Group or a capability (it should not).

## Where to look when something fails

- Rust logs on iOS do not reach the console: use `xcrun devicectl device process launch --console …`, or Console.app filtered to the device.
- Background task result: `UserDefaults` key `skjald.reminders.lastRefresh`.
- Pending Record tap: `eventkit_take_pending_reminder_action`.
- Known limits: iOS decides when background refresh runs; `EKEventStoreChanged` does not wake a suspended app; Google/Outlook reminders are scheduled only when the app opens.
