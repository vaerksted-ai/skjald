# Skjald Privacy Policy

*Last updated: 1 October 2026. Applies to Skjald for iPhone, iPad and Mac.*

Skjald is a meeting recorder that works on your own device. Recording, transcription and the write-up of each meeting happen on the device. Skjald has no accounts and no servers that receive your meetings.

## What stays on your device

- **Audio recordings**, **transcripts**, **outcomes** (summary, decisions, to-dos), your **corrections** and **notes**.
- The **speech and language models** Skjald runs. They are downloaded once and then run locally.
- Your **settings**, and the **consent records** Skjald keeps for sessions you chose to record.

None of this is uploaded to us. We do not have access to it. Deleting a session in Skjald, or using Settings › Privacy › Delete everything, removes it from the device.

## Voices

When you name a speaker in a meeting, Skjald keeps a **voice print** on this device: a set of numbers describing how that voice sounds (a speaker embedding). Later meetings use it to suggest that person's name. A voice print is biometric-style data, so:

- It is stored **only on your device**. It is never uploaded, never sent to us, and never part of analytics.
- Remembering voices is **on by default** and has a switch in Settings › Privacy. Turning it off stops new voice prints and stops matching.
- You can **delete every voice print** in Settings › Privacy. Names already written on past lines stay.
- **Delete everything**, and a request to remove a named person, delete their voice print as well.

## Calendar

Skjald reads your calendar only if you allow it, and only to remind you before a meeting and to name the session after the event.

- **What it reads:** event titles, times, which calendar it is in, and the **names of the other attendees**. On a Mac with Google or Outlook connected, it can also read attendee email addresses to suggest names.
- **What it keeps:** for a session recorded from an event, Skjald stores which event it was (its identifier and the calendar it came from) and the other attendees' **names**, on this device. The names are offered as one-tap choices when you name speakers, and fill in the list of participants on the consent screen.
- **What it never does:** it does not write to your calendar, and it does not send calendar data to us or to analytics.
- Deleting a session, **Delete everything**, or a request to remove a person also removes the stored attendee names.
- Turn the calendar off in system Settings, or disconnect Google or Outlook in Skjald's Settings. Reminders stop; recording keeps working.

## What Skjald asks to use

| Permission | Why |
|---|---|
| Microphone | To record the meeting. On iPhone and iPad this is the only audio Skjald records, so it hears the room and your side of a call, not other apps. |
| Calendars | Optional. To remind you before a meeting and to name the session. Read-only, through Apple's calendar access on the device. Skjald never changes your calendar. See Calendar above. |
| Notifications | Optional. Meeting reminders and "your outcome is ready". |

You can turn each of these off in system Settings. Skjald keeps working without the optional ones.

## What can leave your device, and only because you chose it

- **Send.** When you send an outcome by Mail, PDF, Word or a webhook, it goes where you send it. A webhook is a web address you enter yourself; what happens there is up to its owner.
- **Google or Outlook calendar** (iPhone, iPad and Mac). If you connect one, Skjald reads events from that provider with your permission. The connection tokens are stored on your device. Disconnecting deletes them. Google's or Microsoft's own privacy policy applies to their side.
- **Cloud language models** (Mac, optional). If you choose Claude, Groq or OpenRouter for outcomes or Ask, the text you select is sent to that provider under their terms. Settings › Models tells you when this is on. The default is a model that runs on the device, and iPhone and iPad use only that.
- **Model downloads.** Skjald downloads speech and language models from their public hosts. The request reveals your IP address to that host, as any download does. No meeting data is involved.
- **Usage analytics, optional and off by default.** If you turn it on in Settings, Skjald sends usage and error information (for example which features are used, app version, crash reports) to PostHog, identified only by a random ID generated on your device, never your name, email or account. It never includes audio, transcripts, titles, names or anything from your calendar. Turn it off at any time.

## Recording other people

Rules on recording conversations differ by country, and in some places everyone must agree. Skjald can announce the recording and, where the rule is strict, hold audio in memory until participants have agreed. You are responsible for following the law where you are and for telling people you record them.

## Your control

- **Access and export:** your sessions are on your device; export or send them at any time.
- **Delete:** delete a session, or everything, in the app. Sessions you have placed on a legal hold are kept until you release them, and Skjald tells you which.
- **Erasure requests:** Settings › Privacy can remove a named person's lines from stored text.

## Security

Skjald's data sits in the app's private storage on your device and is protected by your device's own protections (for example the device passcode and, on Mac, FileVault). Skjald does not add a separate encryption layer of its own.

## Children

Skjald is not directed at children and does not knowingly collect their data.

## Changes

If this policy changes in a way that matters, we will say so in the release notes and update the date above.

## Contact

Questions about privacy: **magnus@vaerksted.com**

Skjald is open source: <https://github.com/vaerksted-ai/skjald>
