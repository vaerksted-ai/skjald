# Brief for counsel: what ships in the first App Store build

Prepared from the code, **not by a lawyer, and not reviewed by one.** It lists what the iPhone and iPad app
(bundle id `skjald.vaerksted.ai`, version 0.5.x) says and does, what looks wrong or uncertain, and draft wording
to react to. The fuller question list is `docs/CLOUD_PRIVACY.md` ("Open compliance questions", Q1 to Q11);
the sync questions are in `docs/SYNC_LEGAL_BRIEF.md` and **do not apply**: sync is off in this build
(`SettingsFlags.sync = false`).

## 1. What the app does with personal data

| Mode | What leaves the device | Where it goes |
|---|---|---|
| **Device** (default, no account) | Nothing. | n/a |
| **Cloud** (optional, paid, chosen per meeting or in Settings) | The meeting audio (or, for a meeting that already has a transcript, only its text), language, saved words, markers. | Skjald's service (`cloud/`), then **OpenRouter**, which routes to an upstream model provider it picks. Region cannot be pinned. |
| Cloud account | Email address, or Apple's identifier (and the relay address Apple may give), session records, the signed App Store transaction, a push token. | Skjald's service. Sign-in codes through **Resend**. Sign in with Apple, purchases and push through Apple. |
| Send (Mail, PDF, Word, webhook), Google/Outlook calendar | Only what the person sends or connects. | The recipient or provider they choose. |

Retention (service): audio deleted when transcription ends; transcript, write-up and speaker signatures
deleted once the app has them, or after 24 h; per-job usage record (no content) kept 13 months; account data
until the account is deleted. Voice prints (named speakers) never leave the device. No analytics client in this app.

## 2. Things in the shipped app that look wrong or unchecked (most serious first)

1. **Recording announcement says the recording "stays on my machine".** `RecordingRules.swift`
   (`RecordingConsentWording`) for Denmark, Germany, France and the fallback. False for a Cloud meeting. The code
   chooses the wording by region only; it does not know whether the meeting will go to Cloud. In Germany the same
   screen gates recording on everyone agreeing, so a participant may agree to something untrue. Marked
   "LEGAL COPY (pending sign-off)" in code. The DK/DE/FR texts were never written or reviewed by a native speaker.
   **Status 2026-11-01 (PR #237):** for a Cloud meeting the iPhone and Mac now show only an English Cloud line (the
   draft in section 3, with a transcript-only variant) and hide the region sentence, so the untrue sentence is no
   longer shown for Cloud. Device meetings still say "stays on my machine", which is true for them. Still open:
   counsel has not read the English line, and Danish, German and French versions need a native speaker. In Germany
   hiding the region sentence also drops "Ist das für alle in Ordnung?"; the agree-first gate itself is untouched.
2. **The public privacy policy states "pending legal sign-off"** in its Skjald Cloud section
   (`site/privacy.html`). It is live. Decide whether that sentence stays after review.
3. **The policy describes only the audio upload.** The app also has a path that sends **only the transcript**
   for a write-up, keeping the audio on the phone (`PlanLogic.offerBody`, `POST /v1/outcomes`). The policy does
   not describe it separately.
4. **Controller or processor** (Q1). Marketing says the person is the controller; for a consumer Skjald may be
   the controller of the Cloud service.
5. **No DPA or transfer basis is on file for OpenRouter and its upstream providers** (Q2, Q3), yet the policy says
   processing "is not limited to the EU". Needs a statement counsel is comfortable with.
6. **Voice signatures** computed server-side from uploaded audio (Q10) and **audio as biometric data** (Q6).
7. **Erasure** (Q7): the service can delete its own copies; it cannot delete what OpenRouter or a provider holds.
   The app says audio is deleted when transcription ends; check that sentence.
8. **Terms of Use**: the paywall links Apple's standard EULA. There is no Skjald-specific Terms page.
   Decide if that is enough for a paid, accounts-based service, or whether Skjald needs its own.
9. **Sign in with Apple revocation on account deletion** is built but never verified against real Apple.
10. **Danish pages** (`site/da/`): the Danish home page does carry the account and Cloud text (checked on main at
    099d0dc: the Cloud choice, the account requirement, retention and the OpenRouter and non-EU line are all there,
    in Danish). What is not in Danish: the privacy, support and release-log pages, which the Danish footer links as
    English. The Danish home page does not repeat "pending legal sign-off"; that sentence is only on the English
    privacy page (item 2).
11. **Apple's privacy label** is Label B in `docs/APP_STORE_PRIVACY.md` (email, user ID, purchase history,
    audio, other user content; linked, no tracking). Please confirm it reads correctly next to the policy.

## 3. Draft wording to react to (not approved, not translated)

**Recording announcement, English, for a Cloud meeting** (a second line to add to the announcement, shown only
when the meeting will go to Cloud):

> "I'm recording this meeting. If I send it to Skjald Cloud, the audio is uploaded to Skjald's service and its AI
> providers, which may be outside the EU, and deleted after it is written up."

Needs a Danish, German and French version by a native speaker, and counsel's view on whether a second, upload-specific
agreement is required in Germany before recording starts (Q5). This also needs code: the screen must know
the meeting's Cloud choice before the announcement.

**Policy sentence for the transcript-only path** (to add under "What is sent"):

> "If a meeting already has a transcript and you ask Cloud to write it up, only the transcript text is sent, not
> the audio. The same retention applies."

## 4. Facts counsel will ask for

- Operator: [company name and address, registration number]. The policy contact is `skjald@vaerksted.ai`.
- Hosting of the service and its database: [provider, region]. (See `cloud/docs/DEPLOY.md`.)
- Processors: OpenRouter, Resend, Apple. Stripe, for card purchases outside the App Store (the policy mentions it; I did not check whether
  the iPhone app offers it).
- Whether a DPA exists with each processor: [not on file in the repo].
- A data-subject request process beyond the in-app tools: [none written].
