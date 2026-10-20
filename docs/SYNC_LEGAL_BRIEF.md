# Sync across devices: brief for counsel (PROPOSED)

**Status: nothing is built or on sale.** This lists what would change if Skjald Cloud stored a person's meetings
so they appear on all their devices. It asks questions. It gives no legal conclusion, and the "intended answer" is the
owner's plan, not a view that it is lawful. Everything is **pending legal sign-off**. This sits next to the open
questions already in `docs/CLOUD_PRIVACY.md` (Q1 to Q11), which concern cloud processing, not sync.

Technical detail: `cloud/docs/contract-v4-sync.md` (service) and `docs/SYNC_DESIGN.md` (apps).

## What the feature is, in five lines

1. Optional. Needs a Skjald Cloud account and a plan with sync. Off by default. Chosen once, with a recovery code.
2. Synced: meeting titles, tags, the written outcome, to-do ticks, notes, the transcript text with the person's
   corrections, and speaker **names as text**.
3. Not synced, ever: audio, voice prints (speaker embeddings), calendar tokens, settings.
4. **End-to-end encrypted.** The service stores ciphertext. It cannot read content, cannot search it, and cannot
   recover it if the person loses their keys and recovery code.
5. The service can see metadata: account, device names, object counts and sizes, timestamps, which kind of record
   changed, when something was deleted (contract-v4 section 12).

Intended retention: kept while sync is on and the plan is active. A lapsed plan freezes the data for 90 days (read-only),
then an export window, then it is erased. Account deletion erases all. Turning sync off offers "delete my synced
copy". Deleting a meeting on a device deletes it from the others; tombstones live 90 days.

## 1. Consent wordings (DE, DK, FR and the fallback)

The recording announcement says the recording stays on the person's machine. Strings, verbatim from
`skjald-ios/Sources/Features/Recording/RecordingRules.swift` (`RecordingConsentWording.wordings`, lines 172 to 177):

| region | language | text |
|---|---|---|
| DK | da | "Jeg optager det her møde. Optagelsen og referatet bliver på min maskine." |
| DE | de | "Ich zeichne dieses Gespräch auf. Aufnahme und Protokoll bleiben auf meinem Rechner. Ist das für alle in Ordnung?" |
| FR | fr | "J’enregistre cette réunion. L’enregistrement et le compte rendu restent sur ma machine." |
| other | en | "I’m recording this meeting. The recording and the notes stay on my machine." |

The same strings exist for the desktop app in `frontend/src/lib/consentWording.ts` (DK line 26, DE 31, FR 36). The
stored consent record keeps the wording verbatim (`meeting_consent.wording`).

With sync on, the **notes and the transcript do not stay on one machine**: they are stored, encrypted, on our service
and copied to the person's other devices. The audio still stays. "Recording" in the text is then still true; "the
notes" (en, da "referatet", fr "le compte rendu") is not. Protokoll (de) is the minutes.

Questions:

1. Is the sentence false or misleading once a meeting is synced, in each of DK, DE and FR? Which words must change?
   Intended answer: the owner wants to keep the sentence true by changing it when sync is on, e.g. "The recording stays
   on my device; the notes are stored encrypted with Skjald." Wording to be written and signed off by counsel in each
   language, not machine-translated (as Q5 already says).
2. Does syncing, with the service unable to read the data, change what participants must be told or must agree to
   (purpose, recipients, storage, transfer)? Intended answer: the owner assumes the same duty as for cloud processing
   (CLOUD_PRIVACY Q5) but cannot say whether E2EE lowers it.
3. In Germany, where everyone must agree: is a second, sync-specific agreement needed, or is the existing agreement
   sufficient if the wording is updated? How does this interact with the hold-in-RAM gate
   (`recording_arm_persistence_hold`)? Intended answer: no second gate; the one announcement covers it. Needs counsel.
4. Sync copies the **consent record** (who announced, when, region, wording) if the owner decides it syncs
   (SYNC_DESIGN OPEN C1). Is it acceptable to store that record, encrypted, as evidence? It names participants
   (`meeting_consent`, consent participants). Intended answer: yes, so the record survives a lost phone.
5. A meeting recorded before sync was turned on was announced under the old wording ("stays on my machine"). If the
   person then chooses to sync history (default: last 30 days), is it permitted to sync those meetings? Should the
   app refuse or warn for meetings announced under the old wording? Intended answer: warn and let the person choose;
   the person is the controller of their own recordings in practice. Counsel to say if that holds.
6. Legal hold (`meetings.held_at`): a held meeting must not be deleted by a remote device (SYNC_DESIGN OPEN LH1). Is
   keeping a held meeting's synced copy after the person deletes their account compatible with erasure duties?
   Intended answer: no; account deletion erases the synced copy; the hold is local.

## 2. Privacy policy (`PRIVACY_POLICY.md`, `site/privacy.html`, Danish `site/da`)

The policy now says (line numbers at main a815d68):

- line 5 and 13: by default nothing is sent to us; "Unless you choose Cloud for a meeting ... none of this is uploaded
  to us. We do not have access to it."
- line 66 to 71: Skjald Cloud sends audio for processing; the transcript and outcome are kept 24 hours; "none of the
  content" is kept in the ledger; account data is kept until the person deletes the account.
- line 81 to 84: "Access and export: your sessions are on your device"; delete in the app.

Sync needs a new section and changes to the sentences above. New data category: **permanent, encrypted storage of
meeting text on our service**.

Questions:

7. Which sentences in the policy become inaccurate, and what must be added (categories, purposes, lawful basis,
   recipients, retention, rights, the host)? Intended answer: a new "Sync" section; the "nothing is sent to us"
   claims are scoped to "unless you turn on Cloud or sync".
8. Lawful basis for storing synced data: contract (the paid plan)? Is encrypted data the service cannot read still
   "personal data" held by us? Intended answer: treat it as personal data we hold; basis is the contract.
9. Is the controller/processor relationship for **third parties' speech** correct? (Section 4.)
10. The marketing says Cloud "adds sync between devices" (`site/index.html`, `site/da`). It is not built.
    Intended answer: remove until it ships (a product decision pending, noted in CLOUD_PRIVACY known gaps).
11. The policy must name the storage region and host. Decided: the service is hosted in the EU. The host name is still
    to be filled in by the owner (TODO(owner)). Counsel to say what the policy must say about it, and about backups.
12. Notice of change: existing users will not have agreed to sync. Is a notice or consent at the moment of enabling
    enough?

## 3. App Store privacy label, `PrivacyInfo.xcprivacy`, `docs/APP_STORE_PRIVACY.md`

`docs/APP_STORE_PRIVACY.md` says "Label A": nothing is collected except analytics; "Audio recordings, transcripts,
outcomes, corrections, notes: stored on the device only"; "Skjald has no server". It also states voice prints "stay
on the device and are never transmitted" (line ~55 to 57). CLOUD_PRIVACY Q8 already says the label needs review before
cloud is switched on.

Manifests (listed at the end of that file): the app's `gen/apple/Sources/PrivacyInfo.xcprivacy`, and the Watch,
Complication and Live Activity manifests. The `skjald-ios/` tree has the Watch, Complication and Live Activity
manifests; the main app's manifest path in `skjald-ios` was not found at this commit (check which one ships).

Questions:

13. With sync, is meeting content "collected" in Apple's sense, given the service cannot read it? Apple's definition
    of collection includes data transmitted off the device and stored longer than needed to serve the request.
    Intended answer: declare "Other User Content" (and "Audio Data"? the transcript is derived from audio, but audio
    is not uploaded) as collected, **linked to identity**, for App Functionality, not used for tracking.
    The owner wants counsel's call on whether to declare, given E2EE. The conservative option is to declare.
14. Does the account (email or Apple id), device names and a device list belong under "Contact Info" / "Identifiers"?
    Cloud processing already needs this (CLOUD_PRIVACY Q8, Q11).
15. Is the voice-print statement still accurate? Yes: voice prints are never uploaded. Speaker **names** are. The
    answer in App Review should say so. Counsel to confirm it does not create a biometric-adjacent issue.
16. The in-app footer "Audio never leaves the phone..." (CLAUDE.md) must be conditional on sync being off for
    transcripts, or reworded. Intended answer: it stays true about audio and is reworded about text.

## 4. Third-party speech in transcripts

A transcript records everyone who spoke. The person who turns sync on is not the only data subject; the others did not
choose it.

Questions:

17. Who is the controller of a synced transcript: the person, or Skjald, or both? (The service stores ciphertext it
    cannot read; the person decides what is recorded.) Intended answer: the person for content (a household or
    personal-use exemption may or may not apply for business meetings); Skjald for account and metadata, and as a
    processor for the stored ciphertext. Counsel to correct.
18. For business users, is a data processing agreement needed (CLOUD_PRIVACY Q9, "Employer/Team plans")? Is E2EE
    relevant to that analysis?
19. Do participants have to be told about storage on a service in another place, beyond the consent sentence in
    section 1? The app only has one sentence, said aloud or shown.
20. Speaker **names** are synced as text and attendee names from the calendar are part of the meeting object
    (`meetings.calendar_attendees`). Same questions as for transcript text.

## 5. Retention

Intended (from the owner): kept while sync is on and the plan is active; lapse freezes 90 days (read-only), then
export window (the contract proposes 30 days, OPEN L1), then erased; account deletion erases all; "delete my synced
copy" erases the account's synced data at once; tombstones are kept 90 days; host backups may keep erased ciphertext
for the host's backup period (not known; contract OPEN E1).

Questions:

21. Is indefinite retention while the plan is active acceptable, or is a maximum age needed? Intended answer: no
    maximum; the person controls deletion.
22. Is a 90-day freeze after lapse proportionate? Is the owner required to offer export during or after it, and in
    what form, given the service can only hand out ciphertext and the app does the decrypting?
23. Is it acceptable that erased ciphertext remains in host backups for a stated period? What period is acceptable?
24. Per-device retention (7, 30, 90 days, keep) removes only the local copy and never deletes the synced copy. Does the
    person understand that "auto-delete after 30 days" on the phone does not delete from the service? Does the policy
    need to say so next to the setting? Intended answer: yes, in the UI and the policy.
25. Metadata retention: the ledger (13 months) already exists. Is there a retention duty for sync metadata (object
    counts, device records, tombstone timestamps) after deletion?

## 6. Account deletion

`DELETE /v1/accounts/me` currently erases account, sessions, devices, push tokens, entitlement bindings, job
content and usage ledger (contract-v3). It would also erase all synced objects. Local data on devices is not touched.

Questions:

26. Is "account deletion erases the service copy but leaves devices' local copies" sufficient? Should the app offer to
    delete local copies too? Intended answer: offer, default no (local data is the person's own).
27. Stripe and Apple keep their own records (policy line 71). No new question, listed for completeness.
28. The existing note that deleting and re-creating an account gives a new trial (CLOUD_PRIVACY known gaps): does
    keeping any record after deletion to prevent that conflict with erasure?

## 7. End-to-end encryption: law-enforcement requests and data subject requests

If the service holds only ciphertext and cannot decrypt, then:

- A request from authorities for content can only be answered with ciphertext and metadata.
- A GDPR access request (Article 15) to Skjald for "the person's data" cannot be answered with readable content from the
  service. The person can export it from their own device.
- An erasure request can be answered by erasing the account's ciphertext, which is possible. Erasing **one named
  person's lines** across a person's synced meetings (the app's "remove a person" tool, `privacy/erasure.rs`) is done by
  the person's device and then pushed (SYNC_DESIGN section 6), not by us.
- A request from a third party who appears in a transcript (a participant asking "delete what you hold about me")
  cannot be fulfilled by us: we cannot find them. Only the account holder's device can.

Questions:

29. Is a service that stores only ciphertext the person controls, with no ability to decrypt, still obliged to answer
    access and erasure requests from the account holder and from third parties, and how should the policy tell
    people who to ask? Intended answer: the policy says the content is encrypted for the account holder only; third
    parties are referred to the account holder; Skjald erases ciphertext on a valid request but cannot identify
    content.
30. Are there law-enforcement obligations (interception, retention, traceability) that apply to a service of this kind
    in the host's country, in the owner's country, and in the EU? Is there any duty to build a way to decrypt?
    Intended answer: none, and the owner will not build one (the data key is never on the server in the clear; the
    code-wrapped key IS stored on the server, offline-guessable only against a 128-bit code, contract OPEN K1: the owner
    decided to keep it, see docs/SYNC_CRYPTO.md section 5). Counsel to confirm that even **storing a
    recovery-code-wrapped data key** keeps the position that we cannot read the data.
31. What is the owner's duty when the service receives an order and can only give metadata (sizes, times, device
    names, deletes)? Should the policy list that metadata as what could be given?
32. Key loss: if a person loses all keys and the recovery code, the data is gone and we cannot help. Is that term
    acceptable in the sales terms and the explainer, and does it need explicit acknowledgement (the app proposes
    typing back the first group of the code)?
33. If a person asks "which device made this edit" or "who deleted this meeting" (a team or shared case in future): out
    of scope now, noted so it is not forgotten.

## 8. Storage region and cross-border

Decided by the owner: **sync storage is in the EU** (service, database and backups). The host and region name are
still to be written down. This does **not** cover Cloud processing: that goes through OpenRouter, which cannot pin a
region (policy line 66, CLOUD_PRIVACY Q3), so audio and transcript text sent for processing may be handled outside the
EU. The two flows must be described separately. The owner's options for processing are in contract-v4 section 16 (R2).

Questions:

34. May the policy say "your synced meetings are stored in the EU" while Cloud processing is not EU-limited? What
    wording keeps the two statements from reading as one? Intended answer: separate sentences and separate headings.
35. Is storing end-to-end encrypted data in the EU, with no key on the service, a transfer anywhere? Do the
    metadata (account, device names, timestamps) and silent-push services (Apple APNs, which are outside the EU) change
    that? A sync push contains no content (contract section 5.4).
36. Does the host (and any sub-processor of the host) need to be named for sync, and in which document?
37. Is Cloud processing outside the EU acceptable when a person has chosen EU-hosted sync, or does choosing one imply
    the other in the person's expectation? Options A to D in contract R2; the owner's recommendation is A (state it) now.

## 9. Things already open that sync makes larger

- CLOUD_PRIVACY Q1 to Q11 apply unchanged; Q4 (retention), Q5 (consent), Q7 (erasure) and Q8 (label) change shape with sync.
- The hviske and design-partner terms are unrelated.
- The statement in policy line 73 "audio uploaded to the cloud includes everyone who is heard. Where everyone must
  agree ... tell them" needs a sync counterpart for text.

## 10. What the owner needs back

A yes/no/changed answer for each numbered question, with new wording for sections 1, 2 and 3, before any TestFlight
build contains sync. Until then the feature stays off (`ENABLE_SKJALD_CLOUD` and `ENABLE_SYNC`).
