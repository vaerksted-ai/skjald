# Skjald release checklist

Status: DRAFT. First read from vaerksted-ai/skjald main at c7422bd and open pull requests 411 to 425 on 26 Dec 2026, refreshed against main 11b8018 on 27 Dec 2026 (411, 424, 425, 429, 400, 402 and 433 are merged since). A box is ticked only when someone has seen the result, not when a pull request was opened. "Owner" is the role that does the step. Statuses marked unknown could not be read from the repo or from here.

## 0. Decide first: which build is 1.1

Main carries version 1.1 (build 20261031, skjald-ios/project.yml), and its plan sheet sells Cloud 29 and Cloud 59 (PlanConfig.swift). Sebastian decided on 26 Dec to retire both for Cloud 39 and Cloud 79. Submitting the current source means a second review and a product migration right after. **Recommendation: submit 1.1 only after the iPhone ladder (PR 432, draft, on the held PR 373; PR 415 is no longer part of the stack) is merged**, unless the date matters more than a second review. Owner: CTO and CCO. Nothing is for sale in the App Store today, so no subscriber is affected either way (CCO page, 19 Dec).

## 1. Gates before any submit

- [ ] Sebastian's Mac build and test of main has run (CTO hold on main stated in PRs 413 and 414). Owner: Sebastian.
- [ ] Pull requests that the release depends on are merged, or deliberately left out. Merged to main: 425 (server ladder and trial), 424 (default salt refused), 411 (screen awake), 429 (macOS-only release). Still open: 420 (weak devices), 419 (billing fixes), 418 (long-meeting safeguards), 417 (erasure), 416 (Cloud refuses to start without EU routes), 432 and 373 (iPhone ladder, top-up id 3008), 405 (Tauri app ladder), 404 (attendee names to the Cloud write-up). Merged to main is shipped in the code, open is not. Owner: CTO.
- [ ] CI result exists for the release commit. GitHub Actions is out of minutes on this org (standing waiver), so the proof is a local test run or a person's build. Owner: CTO.
- [ ] A device pass has been run on at least one 4 GB and one 6 GB or larger iPhone: docs/DEVICE_TESTING.md sections 1, 5, 7 and 10, plus a 45 minute take with the screen locked. Result written into SUPPORT_MATRIX.md. Owner: a person with the phones.

## 2. Cloud server

- [ ] Deploy main with migration 211 (PR 425, merged, not deployed as far as this file knows). Set APPLE_PRODUCT_TIERS to map 3005 to cloud39, 3006 to cloud79, 3007 to cloudunlimited (cloud/.env.example). The server defaults the top-up to product 3008; the iPhone app on main still sends 3007, so the build with PR 373 and PR 432 must go out with or before this deploy. Owner: Infra and DevOps.
- [ ] Production starts. PR 424 (merged) already refuses the default IP_HASH_SALT. PR 416 (open) would also refuse to start in production unless speech routes are not OpenRouter and the outcome route is a pinned EU one, or ALLOW_NON_EU_PROCESSING is set. Decide which: configure the EU routes, or set the opt-out and keep the "not limited to the EU" wording. Owner: Infra and DevOps and CTO.
- [ ] TRIAL_WORDS is set to empty only when the build with the new ladder is live. Undo: set it back to 0. Owner: Infra and DevOps.
- [ ] Stripe price map: the default STRIPE_PRICE_TIERS on main now has skjald_cloud_39_monthly and skjald_cloud_79_monthly (PR 425); check that the Stripe lookup keys match and that no production override hides them. The two Stripe prices exist (CCO write log, 26 Dec). Card billing stays off until STRIPE_BILLING_LIVE is true (PR 433), set after the terms URL is in the Stripe Dashboard and the card test below has passed. Owner: Infra and DevOps and CCO.

## 3. App Store 1.1 submission

- [ ] Archive on a Mac with Xcode, as CI cannot. Build number above 20261031 if anything changes. Owner: a person with Xcode.
- [ ] App Store Connect has the new subscription products 3005 to 3007 as decided, with review screenshots and localizations (English, Danish, Swedish), and the top-up product with a 69 or 70 kr price step. Apple's step list for 70 is unconfirmed. Status unknown: nobody here can read App Store Connect. Owner: CCO.
- [ ] Review notes rewritten from docs/APP_REVIEW_NOTES.md, which still describes version 1.0 and products 3002 and 3003. The server needs APPLE_ALLOW_SANDBOX for the reviewer and the Sign in with Apple capability. Owner: Skjald PM drafts, CTO submits.
- [ ] Privacy label matches docs/APP_STORE_PRIVACY.md (Label B). CLOUD_PRIVACY.md question 8 says the label needs review once Cloud is switched on. Owner: Sebastian with counsel.
- [ ] TestFlight sandbox run of docs/CLOUD_PURCHASE_TEST_PLAN.md: buy, restore, upgrade, cancel. Owner: CTO.
- [ ] Store listing copy (docs/APP_STORE_LISTING.md) matches the code. No device list, no speed claim, no price before the ladder is live. Owner: Skjald PM.

## 4. Live /buy card test

- [ ] One real card purchase of the cheapest rung through skjald.app/buy completes, the server shows the subscription, and a refund works. The page stays unlinked until it passes (CCO condition, 19 Dec). Status unknown after 19 Dec. Owner: CCO.
- [ ] site/buy.html is updated to Cloud 39 and Cloud 79 (PR 422 left it alone on purpose). Owner: Skjald PM after the Stripe keys are mapped.
- [ ] PR 422 (site, README, llms.txt, new ladder) stays a draft until the test above passes and the new ladder can be bought. If the test fails, the prices come off every surface in one change. Owner: Skjald PM.

## 5. Flip cloudPlansForSale

- [ ] The constant in skjald-ios/Sources/Features/Plans/PlanConfig.swift changes from false to true in the same pull request as the assertion at Tests/Plans/main.swift line 235 (PR 420). It makes first run offer the "Skjald Cloud only" card to everyone. Preconditions: sections 2 to 4 are ticked, the product ids exist in App Store Connect, and counsel has signed the first-run Cloud wording. Product code, so a Developer task, not a docs change. Owner: CTO.
- [ ] Weak phones (classes D and E) already get the card by their own rule once PR 420 merges, so flipping later does not change them.

## 6. Mac DMG

- [ ] Version in frontend/src-tauri/tauri.conf.json (0.9.0) is bumped if a new release is meant, and the pushed tag equals it, or the run stops (release.yml).
- [ ] The build is signed with a Developer ID Application certificate and notarised. release.yml passes the Apple secrets to tauri-action, which signs and notarises when they are set. **Nothing in the workflow checks the result**, so a person checks it: download the DMG, run spctl -a -vv on the app and xcrun stapler validate on the DMG, and open it on a clean Mac. Owner: a person with a Mac.
- [ ] The update feed secrets (R2_ACCESS_KEY_ID, R2_SECRET_ACCESS_KEY, R2_ENDPOINT) are set, or installed apps never see the release (the publish job only warns). Owner: Infra and DevOps.
- [ ] The download addresses on the site answer 200, not 403 (403 on 14 Dec, Skjald PM read). Owner: Infra and DevOps.
- [x] release.yml builds and publishes macOS only (PR 429, merged; read in release.yml on main 11b8018). PRODUCT_SPEC.md, Findings 1 is resolved.
- [ ] CI cannot run (billing), so the DMG comes from a local build and the upload scripts the workflow comment names. Not read: the scripts. Owner: CTO.

## 7. The 24 hour retention wording

Wording the code supports (docs/CLOUD_PRIVACY.md, PlanConfig.retentionHours): the audio is deleted when transcription ends. The written result (transcript and outcome) is kept at most 24 hours, and the app deletes it as soon as it has stored it. A usage record without content is kept 13 months.

Wording the code does not support: EU-only processing, zero retention, end-to-end encrypted Cloud, "nothing leaves your device" in the same breath as Cloud.

- [ ] The same sentence is on each surface: PRIVACY_POLICY.md, site/privacy.html, the Cloud sheet (PlanCopy.swift reads the 24 from PlanConfig), the review notes, the store listing, the site Cloud copy. Owner: Skjald PM checks, CPO is told of any change to PRIVACY_POLICY.md first.
- [ ] CLOUD_PRIVACY.md now describes the trial (PR 425), and says the privacy copy needs the line about the kept Apple id hash (trial_spent) before the trial goes live. Check PRIVACY_POLICY.md and site/privacy.html before TRIAL_WORDS is emptied. Owner: Skjald PM.
- [ ] Counsel has signed the wording. CLOUD_PRIVACY.md marks every legal conclusion pending legal sign-off. Owner: Sebastian.

## 8. Rotate the leaked development key

- [ ] The CTO review of 10 Dec names it as the Apple App Store Connect key, printed in two internal session logs in November, with rotation planned for 11 Dec. The 26 Dec release review still lists it, so treat it as open. Status unknown from here.
- [ ] Revoke the old key in App Store Connect, create a new one, update the repository secrets that ios-testflight.yml and .github/scripts/asc-dev-certs.mjs read, and confirm one upload works. Owner: Magnus.
- [ ] A full-history secret scan (gitleaks) on a real clone has been run and is clean. Not done as of the 10 Dec review. Owner: Infra and DevOps.
- [ ] No key material appears in docs, PR text or session logs from now on. Owner: everyone.

## 9. After release

- [ ] Day 0 and day 7 read with the CPO: first meeting captured within 48 hours of install, and week-4 retention, from counts only, never content. PostHog coverage for iPhone is unverified. Owner: Skjald PM.
- [ ] Every public claim is re-checked against the code at the released commit. Owner: Skjald PM.

## Sources

PRODUCT_SPEC.md and SUPPORT_MATRIX.md in this folder, docs/APP_REVIEW_NOTES.md, docs/CLOUD_PRIVACY.md, docs/CLOUD_PURCHASE_TEST_PLAN.md (not re-read), docs/DEVICE_TESTING.md, .github/workflows/release.yml and build.yml, skjald-ios/project.yml, PlanConfig.swift, pull requests 411 to 425 (refreshed 27 Dec against main and the open list), and the Maskin pages for pricing, the CTO release review and What is Skjald today. docs/release-review/00 to 07 were not available (untracked in Sebastian's checkout), so findings only in those files are not here.
