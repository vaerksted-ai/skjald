# Skjald Cloud purchase: the real sandbox test, step by step

A purchase through the real App Store **cannot be automated here**: it needs a signed build on a device, an Apple ID, Apple's
servers and a service Apple can reach. This is the script for the one person who can run it. Everything that *could* be proven
without a device is listed at the end ("What is already proven") so you know what this run is for.

What the run proves, and nothing else does: Apple's real certificates and payloads verify in `cloud/` (`PUT /v1/entitlements/apple`
and `POST /v1/apple/notifications`), the paywall sheet works against the real store, and the renewal/expiry notifications arrive.

The product ids this script checks (the same as `skjald-ios/Sources/Features/Plans/PlanConfig.swift` and
`skjald-ios/Skjald.storekit`). The Cloud plans are for iPhone and iPad only:

| Product | Id | Price | Cloud hours a month |
|---|---|---|---|
| Cloud 39 | 3005 | 39 DKK | 6 h |
| Cloud 79 | 3006 | 79 DKK | 14 h |
| Cloud Unlimited | 3007 | 149 DKK | shown as unlimited; the 60 h fair use is stated only in the terms, never as an hour meter in the app |
| Top-up (consumable) | 3008 | 70 DKK | 10 h, one pack per purchase |

3002, 3003 and 3004 (the older Personal Cloud, Business and Skjald Entry products) are retired: not sold, still mapped on the
server while anyone holds one. They do not appear in any step below. The steps use 3005/3006/3007 for the subscription and 3008
for the top-up.

## 0. Before you start

- **Paid Apple Developer Program**, the Paid Applications agreement signed (tax and banking), the app record `skjald.vaerksted.ai`,
  one subscription group with **3005** (Cloud 39, 1 month, 39 DKK), **3006** (Cloud 79, 1 month, 79 DKK) and **3007** (Cloud Unlimited,
  1 month, 149 DKK), plus the consumable **3008** (top-up, 70 DKK), each with a localisation and a review screenshot. **No introductory offer, no free trial, on any of them** (the rule; also
  in `Skjald.storekit`). Cloud Unlimited is level 1 in the group, Cloud 79 level 2, Cloud 39 level 3 (`groupNumber` in `Skjald.storekit`).
- **Sandbox Apple Account**: App Store Connect > Users and Access > Sandbox > Test Accounts > +. Use a new address you control
  that is not an Apple ID. Pick the DK territory so the price is in DKK.
- **The service**, reachable over HTTPS from the phone and from Apple (a tunnel is fine for sandbox). `cloud/` env:
  `APPLE_ROOT_CERTS_DIR` (a folder with Apple's roots as `.cer`: Apple Root CA - G3 is the one that matters, from
  https://www.apple.com/certificateauthority/), `APPLE_BUNDLE_ID=skjald.vaerksted.ai`, `APPLE_ALLOW_SANDBOX=true`,
  `APPLE_PRODUCT_TIERS={"3005":"cloud39","3006":"cloud79","3007":"cloudunlimited"}` (keep the retired 3002/3003/3004 mapped as in
  `cloud/deploy/.env.prod.example`; read by `productTierId` in `cloud/src/tiers.ts`) and `APPLE_TOPUP_PRODUCT_ID=3008`,
  `APPLE_APP_ID=<the numeric Apple id of the app>` (needed for
  Production transactions, i.e. after release), `TRIAL_WORDS=0`. Check `GET /ready` and that the log has **no**
  `apple_verifier_unavailable` line (that line means the roots folder is empty or no environment is enabled).
- **App Store Server Notifications**: App Store Connect > the app > App Information > App Store Server Notifications: **Sandbox Server
  URL** `https://<host>/v1/apple/notifications`, version 2. (Production URL later.)
- **A build for a device**: TestFlight (best: it is the real signing path) or Xcode with your team. Build with
  `NEXT_PUBLIC_SKJALD_CLOUD=1`-equivalent for the native app (the plan sheet visible) and the service address of the step above.
  **A TestFlight build always buys in the Sandbox**: no money moves, and the purchase sheet says "[Environment: Sandbox]".
  A build run from Xcode with a `.storekit` scheme setting does **not** touch Apple at all (local file, environment "Xcode"): clear
  the StoreKit Configuration in the scheme, or the test below tests nothing. (The service refuses an "Xcode" transaction with 422 on
  purpose.)
- Watch the service log from the start: `docker logs -f skjald-api` or Coolify's log view. You are looking for the lines named in
  each step. Never paste a signed transaction anywhere; the service does not log them.
- Have a second Skjald account ready (another Sign in with Apple, or the email-code sign-in) for the conflict step.

On the phone: **Settings > Developer > Sandbox Apple Account** (visible after you have run a development or TestFlight build; iOS 18
and later). Sign in with the Sandbox Apple Account there. On TestFlight builds the purchase sheet asks for a password: it takes the
sandbox account's.

## 1. Purchase (the happy path)

1. Open the app, **Settings > Skjald Cloud > See plans**. *Expect* the sheet "Processing in Skjald Cloud.", three
   cards (Cloud 39, Cloud 79, Cloud Unlimited) with the **store's** price ("39,00 kr." / "79,00 kr." / "149,00 kr.", each with "a
   month, incl. VAT"), "6 hours a month", "14 hours a month" and "Unlimited hours" (no hour count and no meeting limit on any card;
   the 60 h fair use is in the terms only). A card with
   "not for sale yet" means the store did not return the product: wait up to an hour after creating products in App Store Connect,
   check the product is "Ready to Submit" and the agreements are active.
2. Pick **Cloud 39**. The button reads **Continue with Apple** (signed out) or **Subscribe** (signed in).
3. Tap it. Apple's sign-in sheet; finish. *Expect* the Apple purchase sheet, "[Environment: Sandbox]", "39,00 kr. per month",
   **no free-trial line**. Confirm with the sandbox password / Face ID.
4. *Expect in the app*: the sheet closes or the plan shows **Cloud 39**, "renews" with a date, no red notice.
5. *Expect in the service log*, in this order: `req ... PUT /v1/entitlements/apple status=200`, and within seconds
   `apple_notification type=SUBSCRIBED ... outcome=applied` (the sandbox server notification; if it does not arrive within 10 minutes
   check the URL in App Store Connect and that Apple can reach the host).
6. *Expect* `GET /v1/me` (Settings > Skjald Cloud) to show the tier `cloud39`, status `active`, words limit of the tier (54 000 words, 6 h).
   In Postgres: `select original_transaction_id, product_id, tier_id, status, environment, period_end, will_renew, account_id from subscriptions order by updated_at desc limit 3;`
   -> `environment = sandbox`, `product_id = 3005`, `account_id` set.
7. Repeat on a second account with **Cloud 79**; expect `tier_id = cloud79`, product 3006, 79 kr and a words limit of 126 000 (14 h).
8. Repeat on a third account with **Cloud Unlimited**; expect `tier_id = cloudunlimited`, product 3007, "149,00 kr. per month", a
   words limit of 540 000 (the 60 h fair-use line) and no hour count anywhere in the app.
9. **Top-up** (needs one of the plans above): on the sheet buy the 10 hour pack. *Expect* "70,00 kr.", a consumable purchase (no
   renewal date), the service log line for the top-up registration, and 10 h more Cloud this month (product 3008).

If step 5 shows `PUT ... status=422`: the signature, the root certificates, the environment or the bundle id did not verify, or the
product id is not in `APPLE_PRODUCT_TIERS`. (The verifier deliberately logs nothing about why.) Check `APPLE_ROOT_CERTS_DIR` first,
then `APPLE_ALLOW_SANDBOX`, then the product map. If the app says "The purchase went through, but Skjald Cloud could not be told
about it yet" the PUT failed (service down, 5xx, 422): fix the cause, then **Restore** (step 4 below).

## 2. Cancelled, pending, failed

- Start a purchase and **Cancel** on Apple's sheet: *Expect* no notice, nothing bought, no `PUT` in the log.
- Apple sandbox testers have no Ask to Buy. To see "Waiting for approval" you need a **Family Sharing** child account in the sandbox
  (not available to every tester) or an Xcode run; otherwise mark this check as not run. The text is `PlanLogic.pendingNotice`.
- Switch the phone to Airplane mode, tap Subscribe: *Expect* Apple's own error, nothing bought, a retry works afterwards.
- Sign out of the sandbox account in Settings > Developer and tap Subscribe: *Expect* Apple asks for a sign-in again.

## 3. Account conflict (409)

1. On account B (second Skjald account) on the **same Apple ID/sandbox account** that bought for account A, open the sheet and tap
   **Restore** (the sheet's bottom row). *Expect* the notice "This purchase is already used by another Skjald account. Sign in to that
   account, or contact support."; the service log shows `PUT /v1/entitlements/apple status=409`; B has no plan.
2. Sign back in to A: the plan is still A's.

## 4. Restore

- **With a purchase**: delete the app, reinstall, sign in to A, open the sheet, tap **Restore**. *Expect* an Apple sign-in prompt only
  if the session is gone, then the plan returns and `PUT ... 200` appears again (idempotent: still one `subscriptions` row for that
  `original_transaction_id`).
- **Without a purchase**: a fresh sandbox account (or one after "Clear purchase history", step 7) taps **Restore**. *Expect* "There is
  no Skjald Cloud subscription to restore on this Apple ID." and no `PUT` in the log.

## 5. Renewal and expiry (sandbox speeds)

Apple compresses time in the sandbox: a **1 month subscription renews every 5 minutes**, **up to 6 times**, and then it expires (the
sixth period ends the subscription). Auto-renew can be switched off in Settings > Developer > Sandbox Apple Account > Manage.

1. Leave the phone with the app closed after step 1. After ~5 minutes *expect* `apple_notification type=DID_RENEW outcome=applied`
   and `period_end` moving ~5 minutes forward in `subscriptions`. Open the app: the plan is still Cloud 39 and "renews" has
   moved. A restart is not needed: the app also listens for `Transaction.updates`.
2. Turn off auto-renew (Manage). *Expect* `DID_CHANGE_RENEWAL_STATUS` / `AUTO_RENEW_DISABLED`, `will_renew = false`, the app still
   Cloud 39 until the period ends, the account line says it ends rather than renews.
3. Wait for the end of the period. *Expect* `EXPIRED` (subtype `VOLUNTARY`), `status = expired`, the app back on Free after it is
   opened; `GET /v1/me` has `tier: null`. Cloud processing for that account now answers `no_plan`.
4. Buy again from the sheet. *Expect* `SUBSCRIBED`, a plan again.
5. **Billing retry / grace** (`DID_FAIL_TO_RENEW`): the sandbox does not reproduce it reliably. Not part of this run.

## 6. Upgrade and downgrade

Buy Cloud 39, then in the sheet pick Cloud 79 (level 2): an **upgrade is effective at once** (`DID_CHANGE_RENEWAL_PREF`
with the new product in the transaction; the plan becomes Cloud 79). Downgrading is effective at the next renewal. Do the same from
Cloud 79 to Cloud Unlimited (level 1, an upgrade) and from Cloud 79 back to Cloud 39 (a downgrade, level 3). Record what you
see; the logic is Apple's, the service follows the notifications.

## 7. Refund, revoke

**A refund cannot be provoked in the sandbox**, and Apple support does not refund sandbox purchases. What to do instead:

- The service handles `REFUND` and `REVOKE` (status `revoked`, plan gone at once, a stale copy of the transaction cannot bring it back).
  That is exercised in `cloud/test/apple-real-verifier.test.ts` with payloads signed like Apple's, **not** with a real Apple one.
- The first real refund will be a production one: have a tester buy for real, then ask for a refund at `https://reportaproblem.apple.com`
  (or ask Apple support). *Expect* `apple_notification type=REFUND`, the account on Free within seconds, nothing else touched.
- Sandbox testers: App Store Connect > Sandbox > Test Accounts > select the tester > **Clear Purchase History** resets what Restore
  finds; "Interrupted Purchase Flows" and "Subscription Renewal Rate" are set on the same page.
- For a *local* refund, Xcode > Debug > StoreKit > Manage Transactions (Xcode run with a StoreKit Configuration, which the service
  refuses as environment "Xcode"). That tests the app only.

## 8. Account deletion

Settings > Skjald Cloud > **Delete Skjald Cloud account** > confirm. *Expect* the service log `req ... DELETE /v1/accounts/me status=204`,
`apple_revoke_ok` when Sign in with Apple tokens are stored (otherwise `apple_refresh_token_not_stored`), the app signed out and on
Free, and the `subscriptions` rows of that account gone (they cascade from the account). The dialog says "This does not cancel the
subscription": **Apple keeps billing** until the person cancels in Settings > Apple ID > Subscriptions. Check the dialog says so.

**Edge case to decide (found by reading `bindTransaction`, not yet run against Apple):** after deleting, the person signs up again
as a new account and taps Restore. The Apple transaction still carries the *old* account's `appAccountToken`, the new account has a
new one, so the service answers `409 "This purchase was made by another account"` and the sheet says "already used by another Skjald
account". A person who deleted the account but kept paying cannot use the subscription on a new account. The test
`cloud/test/apple-real-verifier.test.ts` ("409 ... another account's token") shows the rule working as designed. Whether to allow
re-binding after the original account is gone is a product call; run this step and write down what you see.

## 9. What to check in the service logs, in one list

| Log line / row | Meaning |
|---|---|
| `req ... path=/v1/entitlements/apple status=200/409/422` | the app's registration; 422 = did not verify or unknown product |
| `apple_notification type=... outcome=applied/duplicate/stale/ignored` | a verified notification; `duplicate` and `stale` are normal |
| `apple_notification_verify_error` | an unexpected exception while verifying (not a plain bad signature) |
| `apple_product_unmapped productId=...` | a product id missing from `APPLE_PRODUCT_TIERS`: the plan would be empty |
| `apple_notification_owner_conflict` | a notification for a subscription owned by another account (should never happen) |
| `apple_verifier_unavailable` | roots folder empty or no environment enabled: nothing will verify |
| `select type, subtype, received_at from apple_notifications order by received_at` | every notification Apple sent |
| App Store Connect > Users and Access > Integrations, or the App Store Server API `GET /inApps/v1/notifications/history` | what Apple sent and whether the service answered 200 |

Apple's own "Request a Test Notification" (App Store Server API `POST /inApps/v1/notifications/test`) produces a `TEST`
notification: *expect* `outcome=ignored`, status 200. It is the quickest check that the URL, TLS and the root certificates work,
before anyone buys.

## 10. What is already proven (no device) and what is not

Proven by running (see the PR for commands and results):

- `skjald-ios/scripts/test-plans.sh` (host Mac only): the plan rules in `Sources/Features/Plans` (plan from entitlements, purchase
  outcomes, the account token, conflicts, the sheet's wording in three languages, what a Cloud plan opens, the meeting gate). It
  does not read `Skjald.storekit`, so the store file's "no introductory offer, no other offer, not family shareable" rule is checked
  by eye in step 0, not by a test here.
- `cloud/test/apple-real-verifier.test.ts` (19 tests, embedded Postgres, the real `AppleSignedDataVerifier` through the real routes,
  JWS signed with an Apple-shaped certificate chain built for the test; its fixtures use the retired products 3002/3003, so
  the rules are proven but 3005 to 3008 are not exercised by name): register a purchase, Production and Sandbox, idempotent
  Restore, 409 for another account and for another account's `appAccountToken`, lapse (expired then renewed), revocation final,
  422 for an untrusted chain / missing Apple extensions / tampering / two-certificate chain / other bundle / "Xcode" environment /
  unknown product, and the notification route with SUBSCRIBED, DID_RENEW, AUTO_RENEW_DISABLED, REFUND, EXPIRED.

Not proven, by design of this environment: that **Apple's** certificates and payloads verify (the test root is ours), the StoreKit
test session (`Tests/StoreKit`, 26 tests: they typecheck against the iOS SDK but StoreKitTest cannot save its configuration
headless, see the file header; run them from Xcode with Cmd-U), the sheet on a device, TestFlight sandbox behaviour, notification
delivery from Apple, refunds. This document is how they get proven.
