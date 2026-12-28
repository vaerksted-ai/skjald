# Skjald Privacy Policy

*Last updated: 28 December 2026. Applies to Skjald for iPhone, iPad and Mac.*

Skjald is a meeting recorder that works on your own device. By default, recording, transcription and the write-up of each meeting happen on the device and nothing is sent to us. Skjald Cloud is optional and in early access. If you have access to it and choose Cloud for a meeting, that meeting's audio is uploaded to be processed (see Skjald Cloud below). You do not need an account to use Skjald on your device. Skjald Cloud does need one: an email address, Sign in with Apple or, on iPhone, Continue with Google.

## What stays on your device

- **Audio recordings**, **transcripts**, **outcomes** (summary, decisions, to-dos), your **corrections** and **notes**.
- The **speech and language models** Skjald runs. They are downloaded once and then run locally.
- Your **settings**, and the **consent records** Skjald keeps for sessions you chose to record.

Unless you choose Cloud for a meeting (see Skjald Cloud below), none of this is uploaded to us. We do not have access to it. Deleting a session in Skjald removes it from the device. Settings › Privacy › **Delete everything** removes your sessions and voice prints from the device, but it keeps your settings, webhook destinations, tags, calendar connections and your Skjald Cloud sign-in. To remove those, change them in Settings, disconnect the calendar, or use **Delete my cloud account and data** (see Skjald Cloud below).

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

## What can leave your device, and when

- **Send.** When you send an outcome by Mail, PDF, Word or a webhook, it goes where you send it. A webhook is a web address you enter yourself; what happens there is up to its owner.
- **Google or Outlook calendar** (Mac only). If you connect one, Skjald reads events from that provider with your permission. The connection tokens are stored on your device. Disconnecting deletes them. Google's or Microsoft's own privacy policy applies to their side.
- **Cloud language models** (Mac, optional). If you choose Claude, Groq or OpenRouter for outcomes or Ask, the text you select is sent to that provider under their terms. Settings › Models tells you when this is on. The default is a model that runs on the device, and iPhone and iPad use only that.
- **Skjald Cloud** (optional, early access): see the section below.
- **Model downloads.** Skjald downloads speech and language models from their public hosts. The request reveals your IP address to that host, as any download does. No meeting data is involved.
- **Import from a web address (iPhone).** If you paste a web address in Import, Skjald downloads the file from that address, which shows your IP address to that host. No meeting data is sent.
- **Update check (Mac).** About 2 seconds after the Mac app starts, and at most once a day, it asks our download server (downloads.vaerksted.ai) whether a newer version exists. That request shows your IP address and your app version to the server. No meeting data is involved. There is no setting to turn this check off.
- **The Danish speech model (hviske), for design partners only.** Its licence is non-commercial, so it is not on a public host. It is offered only to named design partners, and only from Skjald Cloud: you must be signed in to a Skjald Cloud account, and we check that the email address on that account is on our design-partner list. When you download it, our server sees your IP address and your account, and records your account ID and the file name for each request. No meeting data is involved, and the model then runs on your device. Some early test builds for design partners (TestFlight) carry the model inside the app, so nothing is downloaded. Skjald is not offered this way to the public.
- **Usage analytics (Mac app), optional and off by default.** If you turn it on in Settings, the Mac app sends usage and error information to PostHog, **hosted in the United States**, identified only by a random ID generated on your device, never your name, email or account. It sends:
  - when the app starts, when a session starts and ends, and your first launch and daily use;
  - when a meeting or recording starts, stops or is deleted, with an internal meeting ID, how long it ran, and counts of transcript segments and words;
  - which features you use, which settings you change and the value you chose, which transcription and summary models and providers you pick, and the kind of microphone and audio device in use, never its name;
  - the length of a custom summary prompt, never its text;
  - your app version, the name of your operating system (for example macOS) without its version, your Mac's chip type (Apple silicon or Intel), and the day of the week and hour of use;
  - that a summary, a connection, a transcription or an audio import failed, as a yes or no or a fixed code. The text of the error message is not sent.

  It never includes audio, transcripts, summaries, meeting titles, file names or paths, attendee names or anything from your calendar. Turn it off at any time.
- **This website.** The Skjald website counts visits and clicks on its main buttons (Get access, email, download) using PostHog, hosted in the EU. It uses no cookies, stores nothing on your device, does not record your screen or what you type, and cannot link one visit to the next. It sees the page you opened, the page that sent you (for example a Google search), your browser type, which button you clicked, and your country. Your IP address is not stored. It is never linked to your name or email. This is separate from the Mac app analytics above, which stays off unless you turn it on.

## Skjald Cloud (optional, early access, off by default)

Only if you have access to Skjald Cloud **and** choose Cloud for processing, for a meeting or in Settings. Local processing stays the default, and the app says which one a meeting used.

- **What is sent:** that meeting's audio, the language, any saved words you have added, and the markers you set. It goes over an encrypted connection to our server in Germany. The service re-encodes the audio and sends it in short pieces to a speech-to-text service through **OpenRouter**, then sends the transcript text to a language model through OpenRouter to write the outcome. OpenRouter passes the request on to an upstream model provider it chooses. **Processing is not limited to the EU**: our server is in Germany, but OpenRouter and the providers behind it may be outside the EU, and we cannot pin a region. To label who is speaking, the service also works out a numerical voice signature for each speaker in the recording and returns it to your device, which compares it with the voice prints it keeps itself. **Your stored voice prints are never sent.**
- **Your account:** to use Skjald Cloud you sign in with an email address (we send you a one-time code) or with Sign in with Apple. On iPhone you can also choose Continue with Google: if you do, Google gives us your email address, which we keep to run your account, and Google's own privacy policy applies to its side. We keep that email address (or Google's or Apple's identifier for you, and the private relay address Apple may give us instead of your own), the sign-in sessions of your devices (stored hashed), the Apple purchase identifiers that tie a subscription to your account, and, on iPhone, a push-notification token for your device. The codes are sent through **Resend**; Apple provides sign-in, purchases and push notifications. We use this to give you your plan, to count the words you have used, and to keep the service from being abused. Design partners who download the Danish speech model (see Model downloads above) also use their account for that.
- **Payment:** Skjald Cloud plans are bought by card on our payment page. Card details are entered on our payment provider Stripe's checkout page and are not stored by us. We keep the link between your account and your subscription.
- **How long it is kept:** the uploaded audio is deleted from the service as soon as transcription ends. The transcript, the outcome, the speaker signatures and any saved words you added are kept for at most 24 hours so the app can fetch them, then deleted, or deleted as soon as the app confirms it has them. For billing and abuse we keep a record per job for up to 13 months: when it ran, the length of the audio, the number of words, the language, the model and the cost, **but none of the content**. Your account, sign-in sessions, subscription link and word count stay until you delete the account. Skjald itself does not use your audio or transcripts to train models; what an upstream provider may do is set by its own terms.
- **Logs:** the service sends its operating logs and metrics to **Grafana Cloud**. They carry your account ID and job IDs, but never audio, transcripts or summaries.
- **What it does not do:** it does not use the Danish-specialised hviske speech model to process your audio, whose licence is non-commercial. That model only ever runs on your own device.
- **Delete:** in Settings › Skjald Cloud, **Delete my cloud account and data** removes your account, sign-in sessions, devices, subscription link, jobs and usage records from the service. The app also deletes a job from the service as soon as it has the result. Deleting the account does not cancel a subscription with Apple. If you signed in with Apple, deleting the account does not remove the Sign in with Apple link on Apple's side: you can remove it in your Apple ID settings (Sign in with Apple). If you signed in with Google, deleting the account also asks Google to remove Skjald's access, using a key your device kept when you signed in (see On your device below). That also ends a Google calendar connection made with the same Google account on that device. If Google cannot be asked, or you signed in with Google on an earlier version that kept no key, the account is still deleted and you can remove Skjald yourself in your Google account's settings for third-party access.
- **On your device:** the app stores the session token that lets it talk to the service in its settings, without extra encryption (see Security). If you sign in with Google, it also keeps there the key Google sends at sign-in, only so that deleting the account can remove Skjald's access at Google. That key is never sent to us. Signing out or deleting the account removes it from the device.
- **Other people:** audio uploaded to the cloud includes everyone who is heard. Where everyone must agree to a recording, tell them it will be processed in the cloud.

*This section describes how the service is built today. It is pending legal sign-off.*

## Recording other people

Rules on recording conversations differ by country, and in some places everyone must agree. Skjald can announce the recording and, where the rule is strict, hold audio in memory until participants have agreed. You are responsible for following the law where you are and for telling people you record them.

## Your control

- **Access and export:** your sessions are on your device; export or send them at any time.
- **Delete:** delete a session, or use **Delete everything**, in the app. Delete everything keeps your settings, webhook destinations, tags, calendar connections and Skjald Cloud sign-in (see above). Sessions you have placed on a legal hold are kept until you release them, and Skjald tells you which.
- **Erasure requests:** Settings › Privacy can remove a named person's lines from stored text.

## Security

Skjald's data sits in the app's private storage on your device and is protected by your device's own protections (for example the device passcode and, on Mac, FileVault). Skjald does not add a separate encryption layer of its own. If you use iCloud Backup, or back up your iPhone or iPad with Finder, your meetings are included in that backup by default, and the backup is then handled under Apple's terms.

## Children

Skjald is not directed at children and does not knowingly collect their data.

## Changes

If this policy changes in a way that matters, we will say so in the release notes and update the date above.

## Contact

Questions about privacy: **skjald@vaerksted.ai**
