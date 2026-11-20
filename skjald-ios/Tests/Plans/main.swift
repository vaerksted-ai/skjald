import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

let utc = TimeZone(identifier: "UTC")!
let copenhagen = TimeZone(identifier: "Europe/Copenhagen")!
let cloud = StoreEntitlement(productId: SkjaldTier.personal.productID, expiresAt: "2026-11-04T10:00:00Z", willRenew: true,
                             signedTransaction: "jws")
let business = StoreEntitlement(productId: SkjaldTier.business.productID, expiresAt: "2026-12-01T10:00:00Z", willRenew: true,
                                signedTransaction: "jws-business")
let other = StoreEntitlement(productId: "something.else", expiresAt: "2027-01-01T00:00:00Z", willRenew: true)

// Plan from entitlements
check(PlanLogic.plan(from: []) == .free, "nothing is free")
check(PlanLogic.plan(from: [other]) == .free, "another product is not ours")
check(SkjaldTier.personal.productID == "3002" && SkjaldTier.business.productID == "3003", "product ids as in App Store Connect")
check(SkjaldTier.entry.productID == "3004" && SkjaldTier.tier(forProduct: "3004") == .entry, "the entry plan's product id (ASSUMED until App Store Connect has it)")
check(SkjaldTier.entry.next == .personal && SkjaldTier.personal.next == .business && SkjaldTier.business.next == nil, "the paywall offers the plan one step up, and Business has none")
check(SkjaldTier.entry.rank < SkjaldTier.personal.rank && SkjaldTier.personal.rank < SkjaldTier.business.rank, "Minimum is the lowest rank")
check(SkjaldTier.allCases == [.entry, .personal, .business], "the paywall lists the cards from the least to the most")
check(SkjaldTier.tier(forProduct: "3003") == .business && SkjaldTier.tier(forProduct: "nope") == nil, "product id to tier")
check(SkjaldTier.business.rank > SkjaldTier.personal.rank, "Business ranks above Personal")
check(SkjaldTier.personal.name == "Standard" && SkjaldTier.business.name == "Business", "names as in App Store Connect (Standard was Personal Cloud)")
let plan = PlanLogic.plan(from: [other, cloud], timeZone: utc)
check(plan.kind == .personal && plan.renewsOn == "2026-11-04" && plan.autoRenews, "Personal with its renewal day")
check(plan.isPaid && plan.name == "Standard" && plan.tier == .personal, "Standard is paid and named")
check(!PlanState.free.isPaid && PlanState.free.name == "Free" && PlanState.free.tier == nil, "Free is not paid")
check(PlanLogic.plan(from: [business], timeZone: utc).kind == .business, "Business is its own plan")
check(PlanLogic.plan(from: [cloud, business], timeZone: utc).kind == .business, "holding both, the higher tier is the plan")
check(PlanLogic.plan(from: [cloud, business], timeZone: utc).renewsOn == "2026-12-01", "and its renewal day is the one shown")
check(PlanLogic.entitlement(for: PlanLogic.plan(from: [cloud, business]), in: [cloud, business])?.signedTransaction == "jws-business", "the entitlement behind the plan is the one to register")
check(PlanLogic.entitlement(for: .free, in: [cloud]) == nil, "Free has none to register")
var cancelled = cloud; cancelled.willRenew = false
check(!PlanLogic.plan(from: [cancelled], timeZone: utc).autoRenews, "cancelled does not renew")
var noDate = cloud; noDate.expiresAt = nil
check(PlanLogic.plan(from: [noDate]).renewsOn == nil, "no expiry, no day")

// The local day, not the UTC day
check(PlanLogic.localDay("2026-11-04T23:30:00Z", timeZone: utc) == "2026-11-04", "UTC day")
check(PlanLogic.localDay("2026-11-04T23:30:00Z", timeZone: copenhagen) == "2026-11-05", "Copenhagen is already the next day")
check(PlanLogic.localDay("2026-11-04T10:00:00.250Z", timeZone: utc) == "2026-11-04", "fractional seconds")
check(PlanLogic.localDay("yesterday") == nil, "not a date")
check(PlanLogic.localDay(nil) == nil, "nil")

// Purchase results
check(PlanLogic.outcome(for: .success) == .started, "success")
check(PlanLogic.outcome(for: .pending) == .pending, "pending")
check(PlanLogic.outcome(for: .cancelled) == .cancelled, "cancelled")
check(PlanLogic.outcome(for: .unverified) == .unverified, "unverified is a failure")

// The account token
check(PlanLogic.purchaseToken(signedIn: true, appAccountToken: "abc") == "abc", "signed in")
check(PlanLogic.purchaseToken(signedIn: false, appAccountToken: "abc") == nil, "signed out")
check(PlanLogic.purchaseToken(signedIn: true, appAccountToken: nil) == nil, "a beta key has no account token")
check(PlanLogic.purchaseToken(signedIn: true, appAccountToken: "") == nil, "empty token")

// Conflicts
check(PlanLogic.isEntitlementConflict("HTTP 409"), "409")
check(PlanLogic.isEntitlementConflict("Already used by another Skjald account"), "another account")
check(!PlanLogic.isEntitlementConflict("The service could not be reached"), "offline is not a conflict")
check(!PlanLogic.isEntitlementConflict(nil), "nil")

// The sheet's plan cards: hours come from one config, prices from the store
check(PlanLogic.hoursLabel(.personal) == "7 H / MONTH" && PlanLogic.hoursLabel(.business) == "18 H / MONTH", "allowance in hours")
check(PlanLogic.cardSpoken(.personal, price: "49,00 kr.") == "Standard, 49,00 kr., 7 hours a month", "card read aloud")
check(PlanLogic.cardSpoken(.business, price: nil).contains("not for sale yet"), "no price says so")
check(PlanLogic.continueTitle(signedIn: false, failed: false) == "Continue with Apple", "signed out signs in first")
check(PlanLogic.continueTitle(signedIn: true, failed: false) == "Subscribe", "signed in only subscribes")
check(PlanLogic.continueTitle(signedIn: true, failed: true) == "Try again", "a failed purchase offers a retry")
check(PlanLogic.continueLine(price: "49,00 kr.", signedIn: false) == "Signs you in and subscribes: 49,00 kr. a month, cancel any time in the App Store.", "the line under the button")
check(PlanLogic.continueLine(price: "49,00 kr.", signedIn: true).hasPrefix("Subscribes: "), "signed in: no sign-in claim")
check(PlanLogic.continueLine(price: nil, signedIn: false) == "This plan is not for sale yet.", "no price, nothing promised")
check(PlanLogic.sheetPoints.count == 3 && PlanLogic.sheetPoints[1] == "Audio deleted after transcription, results expire in 24 h", "the ruled points take the retention from the config")
let allCopy = (PlanLogic.sheetPoints + [PlanLogic.sheetTitle, PlanLogic.continueLine(price: "1 kr", signedIn: false)]).joined().lowercased()
check(!allCopy.contains("trial") && !allCopy.contains("free for") && !allCopy.contains("!"), "no trial and no exclamation marks")
check(PlanConfig.hours(for: .personal) == 7 && PlanConfig.hours(for: .business) == 18 && PlanConfig.wordsPerAudioMinute == 150, "hours rounded down from the service tiers")
check(PlanConfig.retentionHours == 24 && PlanConfig.suggestMinMinutes == 45, "retention and suggestion threshold")

// Allowance: the service counts words, people see hours
let a1 = PlanLogic.allowance(usedWords: 32_400, limitWords: 90_000)!
check(a1.minutesLeft == 384 && a1.label == "6 H 24 MIN LEFT", "90 000 words is 10 h: 57 600 left is 6 h 24 min")
check(abs(a1.usedFraction - 0.36) < 0.0001, "36 % used")
check(PlanLogic.allowance(usedWords: 0, limitWords: 90_000)!.label == "10 H 0 MIN LEFT", "all of it left")
check(PlanLogic.allowance(usedWords: 89_999, limitWords: 90_000)!.label == "0 MIN LEFT", "less than a minute left")
check(PlanLogic.allowance(usedWords: 120_000, limitWords: 90_000)!.label == "0 MIN LEFT" && PlanLogic.allowance(usedWords: 120_000, limitWords: 90_000)!.usedFraction == 1, "over the limit is empty, not negative")
check(PlanLogic.allowance(usedWords: 5, limitWords: 0) == nil, "a beta key has no allowance")
check(a1.spoken == "6 hours 24 minutes left this month", "allowance read aloud")
check(PlanLogic.allowance(usedWords: 90_000 - 150 * 61, limitWords: 90_000)!.spoken == "1 hour 1 minute left this month", "singular units")

// The account line
check(PlanLogic.shortDay("2026-11-08") == "8 Nov" && PlanLogic.shortDay("nope") == nil && PlanLogic.shortDay(nil) == nil, "short day")
check(PlanLogic.accountLine(email: "x@privaterelay.appleid.com", renewsOn: "2026-11-08", willRenew: true) == "Signed in with Apple \u{B7} renews 8 Nov", "Apple sign-in")
check(PlanLogic.accountLine(email: "a@b.dk", renewsOn: "2026-11-08", willRenew: false) == "Signed in as a@b.dk \u{B7} ends 8 Nov", "a cancelled plan says when it ends")
check(PlanLogic.accountLine(email: nil, renewsOn: nil, willRenew: true) == "Signed in", "nothing known")

// Write-ups
check(PlanLogic.WriteMode.allCases.map(\.label) == ["On phone", "Ask each time", "Cloud", "Cloud only"], "the four labels, in order")
check(PlanLogic.WriteMode.allCases.map(\.rawValue) == ["device", "ask", "cloud", "cloud_only"], "the core's four words")
check(PlanLogic.selectable(.cloud, signedIn: false) == false && PlanLogic.selectable(.ask, signedIn: false) == false, "Cloud is never selectable while signed out")
check(PlanLogic.selectable(.device, signedIn: false) && PlanLogic.selectable(.cloudOnly, signedIn: false), "device and Cloud only need no connection")
check(PlanLogic.selectable(.cloud, signedIn: true), "signed in: Cloud can be picked")
check(PlanLogic.WriteMode.allCases.allSatisfy { !$0.explanation(device: "iPad").isEmpty && !$0.explanation(device: "iPad").contains("!") }, "one line each, no exclamation marks")
check(PlanLogic.WriteMode.device.explanation(device: "iPad").contains("iPad"), "the device is named")
check(PlanLogic.offersModelRemoval(.cloudOnly, removableMb: 1700) && !PlanLogic.offersModelRemoval(.cloud, removableMb: 1700) && !PlanLogic.offersModelRemoval(.cloudOnly, removableMb: 0), "removal only with Cloud only and something to remove")
check(PlanLogic.removeModelsTitle(removableMb: 1700) == "Remove downloaded models (1.7 GB)" && PlanLogic.removeModelsTitle(removableMb: 547) == "Remove downloaded models (547 MB)", "removal title")
check(PlanLogic.cloudOnlyNeedsPlan(chosen: "cloud_only", signedIn: false, hasPlan: false), "Cloud only, signed out: the sheet opens")
check(PlanLogic.cloudOnlyNeedsPlan(chosen: "cloud_only", signedIn: true, hasPlan: false), "Cloud only, signed in without a plan: the sheet opens")
check(!PlanLogic.cloudOnlyNeedsPlan(chosen: "cloud_only", signedIn: true, hasPlan: true), "Cloud only with a plan: no sheet")
check(!PlanLogic.cloudOnlyNeedsPlan(chosen: "device", signedIn: false, hasPlan: false), "other modes never open it by themselves")

// The offer while a meeting is written up
let gb8: UInt64 = 8 * 1024, gb4: UInt64 = 4 * 1024
check(PlanLogic.offersCloud(mode: "ask", answered: false, minutes: 74, ramMib: gb8), "long meeting, Ask each time")
check(!PlanLogic.offersCloud(mode: "ask", answered: false, minutes: 45, ramMib: gb8), "exactly the threshold is not longer")
check(PlanLogic.offersCloud(mode: "ask", answered: false, minutes: 10, ramMib: gb4), "short meeting on a small phone")
check(!PlanLogic.offersCloud(mode: "ask", answered: true, minutes: 74, ramMib: gb4), "already answered")
check(!PlanLogic.offersCloud(mode: "device", answered: false, minutes: 74, ramMib: gb4) && !PlanLogic.offersCloud(mode: "cloud", answered: false, minutes: 74, ramMib: gb4), "only Ask each time asks")
check(PlanLogic.offerBody(hasTranscript: true, device: "phone").contains("transcript is sent") && PlanLogic.offerBody(hasTranscript: true, device: "phone").contains("audio stays on this phone"), "a transcript goes up, not the audio")
check(PlanLogic.offerBody(hasTranscript: false, device: "iPad").contains("audio is uploaded") && PlanLogic.offerBody(hasTranscript: false, device: "iPad").contains("24 hours"), "a take with no transcript uploads audio")
check(!PlanLogic.offerBody(hasTranscript: true, device: "phone").contains("24"), "a rewrite promises no server retention")

// What the paywall says
check(PlanLogic.notice(for: .started) == nil, "worked: the card changes")
check(PlanLogic.notice(for: .started, registered: false) == PlanLogic.registerFailedNotice, "bought but not registered")
check(PlanLogic.notice(for: .cancelled) == nil, "cancelling is not an error")
check(PlanLogic.notice(for: .signInRequired) == PlanLogic.signInNotice, "sign in first")
check(PlanLogic.notice(for: .accountConflict) == PlanLogic.conflictNotice, "conflict")
check(PlanLogic.notice(for: .pending) == PlanLogic.pendingNotice, "pending")
check(PlanLogic.notice(for: .unverified) == PlanLogic.unverifiedNotice, "unverified")

// The words the core gives for the service's answers to PUT /v1/entitlements/apple (skjald-core/src/cloud/account.rs
// register_entitlement); the sheet tells a conflict from any other failure by them.
check(PlanLogic.isEntitlementConflict("Failed(message: \"This subscription is already in use on another account.\")"), "the core's 409 wording is a conflict")
check(!PlanLogic.isEntitlementConflict("Failed(message: \"This purchase could not be verified.\")"), "the core's 422 wording is not a conflict")
check(!PlanLogic.isEntitlementConflict("Failed(message: \"Skjald Cloud could not be reached.\")"), "offline is not a conflict")

// The store's catalogue (Skjald.storekit) against the app's tiers, and the owner's rule: no trial, no introductory offer.
if let dir = ProcessInfo.processInfo.environment["SKJALD_IOS_DIR"] {
    let data = try! Data(contentsOf: URL(fileURLWithPath: dir + "/Skjald.storekit"))
    let config = try! JSONSerialization.jsonObject(with: data) as! [String: Any]
    check((config["products"] as? [Any])?.isEmpty ?? true, "no one-time products")
    let groups = config["subscriptionGroups"] as! [[String: Any]]
    check(groups.count == 1, "one subscription group, so Personal and Business replace each other")
    let subs = groups.flatMap { $0["subscriptions"] as! [[String: Any]] }
    check(Set(subs.map { $0["productID"] as! String }) == Set(SkjaldTier.allCases.map(\.productID)), "the store file sells exactly the tiers' product ids")
    for sub in subs {
        let id = sub["productID"] as! String
        check(sub["introductoryOffer"] is NSNull, "\(id) has no introductory offer")
        check((sub["codeOffers"] as? [Any])?.isEmpty ?? true && (sub["adHocOffers"] as? [Any])?.isEmpty ?? true && (sub["winbackOffers"] as? [Any])?.isEmpty ?? true, "\(id) has no other offer")
        check(sub["recurringSubscriptionPeriod"] as? String == "P1M", "\(id) renews monthly")
        check(sub["familyShareable"] as? Bool == false, "\(id) is not family shareable")
        check(sub["type"] as? String == "RecurringSubscription", "\(id) is auto-renewing")
        let level = SkjaldTier.tier(forProduct: id)!.rank
        // groupNumber: 1 is the highest level in App Store Connect; Business must outrank Personal, and Personal Minimum.
        check((sub["groupNumber"] as! Int) == SkjaldTier.allCases.count - level + 1, "\(id) group level matches the tier rank")
    }
    check(Dictionary(uniqueKeysWithValues: subs.map { ($0["productID"] as! String, $0["displayPrice"] as! String) }) == ["3002": "49", "3003": "119", "3004": "19"], "prices in the store file")
    check(subs.allSatisfy { sub in
        let tier = SkjaldTier.tier(forProduct: sub["productID"] as! String)!
        let shown = ((sub["localizations"] as? [[String: Any]])?.first?["displayName"]) as? String
        return sub["referenceName"] as? String == tier.name && shown == tier.name
    }, "the store file names each product as the app does (Minimum, Standard, Business)")
    // No trial anywhere in the purchase code.
    let plansDir = dir + "/Sources/Features/Plans"
    for file in try! FileManager.default.contentsOfDirectory(atPath: plansDir) where file.hasSuffix(".swift") {
        let code = try! String(contentsOfFile: plansDir + "/" + file)
        for word in ["introductoryOffer", "isEligibleForIntroOffer", "promotionalOffer", "freeTrial", "free trial", "Free trial"] {
            // Prose that says there is none ("There is no trial and no introductory offer") is allowed; code is not.
            let hits = code.split(separator: "\n").filter { $0.contains(word) && !$0.trimmingCharacters(in: .whitespaces).hasPrefix("///") && !$0.trimmingCharacters(in: .whitespaces).hasPrefix("//") }
            check(hits.isEmpty, "\(file) must not use \(word): \(hits)")
        }
    }
    // The service maps the same ids (cloud/.env.example, cloud/deploy/.env.prod.example).
    for rel in ["/../cloud/.env.example", "/../cloud/deploy/.env.prod.example"] {
        if let text = try? String(contentsOfFile: dir + rel) {
            // The entry product (3004) is mapped by the service's own task; these two must stay as they are.
            check(text.contains("APPLE_PRODUCT_TIERS=") && text.contains("\"3002\":\"personal\"") && text.contains("\"3003\":\"business\""), "\(rel) maps 3002 to personal and 3003 to business")
        }
    }
}

// The entry plan's plan state, from the entitlement StoreKit reports
let entryEntitlement = StoreEntitlement(productId: "3004", expiresAt: "2026-12-15T10:00:00Z", willRenew: true, signedTransaction: "jws-entry",
                                        originalPurchaseAt: "2026-09-15T10:00:00Z")
let entryPlan = PlanLogic.plan(from: [entryEntitlement], timeZone: utc)
check(entryPlan.kind == .entry && entryPlan.isPaid && entryPlan.tier == .entry && entryPlan.name == PlanCopy.entryName, "Minimum is a paid plan with its own name")
check(entryPlan.renewsOn == "2026-12-15" && entryPlan.purchasedAt == "2026-09-15T10:00:00Z" && entryPlan.autoRenews, "Minimum keeps its renewal day and its purchase date")
check(PlanLogic.plan(from: [entryEntitlement, cloud], timeZone: utc).kind == .personal, "holding Minimum and Personal, the higher tier is the plan")
check(PlanLogic.plan(from: [entryEntitlement, business], timeZone: utc).kind == .business, "holding Minimum and Business, Business is the plan")
check(PlanLogic.entitlement(for: entryPlan, in: [entryEntitlement, cloud])?.signedTransaction == "jws-entry", "the entitlement behind Minimum is the one to register")
check(PlanLogic.plan(from: [cloud], timeZone: utc).purchasedAt == nil, "an entitlement without a purchase date gives none")

// The entry plan's numbers are one config, and its card
check(PlanConfig.freeMeetings == 3 && PlanConfig.entryMeetingsPerMonth == 7 && PlanConfig.entryHours == 2, "terms: 3 free meetings, 7 a month, 2 h of Cloud (the hours still ASSUMED)")
check(PlanConfig.personalMeetingsPerMonth == 30 && PlanConfig.businessMeetingsPerMonth == 100 && PlanConfig.meetingsPerMonth(for: .entry) == 7 && PlanConfig.meetingsPerMonth(for: .personal) == 30 && PlanConfig.meetingsPerMonth(for: .business) == 100, "meeting caps: Minimum 7, Standard 30, Business 100 (CCO, 20 Nov 2026)")
check(PlanConfig.hours(for: .entry) == 2 && PlanLogic.hoursLabel(.entry) == "2 H / MONTH", "the entry plan's Cloud hours come from the config")
check(PlanLogic.allowanceLabel(.entry) == "7 MEETINGS / MONTH" && PlanLogic.allowanceLabel(.personal) == "7 H / MONTH", "Minimum's card shows meetings, the others hours")
check(PlanLogic.cardSpoken(.entry, price: "19,00 kr.") == "Minimum, 19,00 kr., 7 meetings a month", "Minimum's card read aloud")
check(PlanLogic.cardSpoken(.entry, price: nil).contains("not for sale yet"), "no price says so")

// Buying: Minimum needs no account, the others do
check(PlanLogic.purchaseRoute(for: .entry, signedIn: false, appAccountToken: nil) == .withoutAccount, "Minimum can be bought with no account")
check(PlanLogic.purchaseRoute(for: .entry, signedIn: true, appAccountToken: "abc") == .withAccount(token: "abc"), "signed in, Minimum is tied to the account like the others")
check(PlanLogic.purchaseRoute(for: .entry, signedIn: true, appAccountToken: nil) == .withoutAccount, "a beta key has no token: Minimum still goes through")
check(PlanLogic.purchaseRoute(for: .personal, signedIn: false, appAccountToken: nil) == .signInRequired, "Personal still needs a sign-in")
check(PlanLogic.purchaseRoute(for: .business, signedIn: true, appAccountToken: nil) == .signInRequired, "Business still needs the account token")
check(PlanLogic.purchaseRoute(for: .business, signedIn: true, appAccountToken: "abc") == .withAccount(token: "abc"), "signed in, Business is tied to the account")
check(!PlanLogic.needsSignIn(.entry) && PlanLogic.needsSignIn(.personal) && PlanLogic.needsSignIn(.business), "only Minimum skips the sign-in")
check(PlanLogic.continueTitle(signedIn: false, failed: false, signInFirst: false) == "Subscribe", "Minimum only subscribes, signed out too")
check(PlanLogic.continueTitle(signedIn: false, failed: false) == "Continue with Apple", "the others still sign in first")
check(PlanLogic.continueTitle(signedIn: false, failed: true, signInFirst: false) == "Try again", "a failed Minimum purchase offers a retry")
check(PlanLogic.continueLine(price: "19,00 kr.", signedIn: false, signInFirst: false).hasPrefix("Subscribes: "), "Minimum makes no sign-in claim")
check(PlanLogic.continueLine(price: "49,00 kr.", signedIn: false) == "Signs you in and subscribes: 49,00 kr. a month, cancel any time in the App Store.", "the others unchanged")

// MARK: The meeting counter and the gate
let noon = ISO8601DateFormatter().date(from: "2026-11-20T12:00:00Z")!
func at(_ iso: String) -> Date { ISO8601DateFormatter().date(from: iso)! }
func entry(boughtOn iso: String) -> PlanState { PlanState(kind: .entry, renewsOn: nil, autoRenews: true, purchasedAt: iso) }
func isOpen(_ gate: MeetingGate, left: Int?) -> Bool { if case .open(let l, _) = gate { return l == left } else { return false } }

// Free: the first meetings are free, the next is blocked, in Device and Cloud mode alike (the gate does not look at the mode)
var ledger = MeetingLedger()
check(isOpen(MeetingRules.gate(plan: .free, ledger: ledger, now: noon), left: 3), "a new install has all 3 free meetings")
for n in 1...3 {
    ledger = MeetingRules.recordSaved(ledger, plan: .free, now: noon)
    check(ledger.freeUsed == n, "meeting \(n) is counted when saved")
}
check(MeetingRules.gate(plan: .free, ledger: ledger, now: noon) == .blocked(.freeUsed, resets: nil), "the 4th meeting shows the paywall")
check(MeetingRules.gate(plan: .free, ledger: MeetingLedger(freeUsed: 2), now: noon) == .open(left: 1, resets: nil), "2 used: 1 left, and the free meetings never reset")
check(MeetingRules.gate(plan: .free, ledger: MeetingLedger(freeUsed: 9), now: noon) == .blocked(.freeUsed, resets: nil), "over the limit stays blocked (a Watch recording came in late)")
check(MeetingRules.gate(plan: .free, ledger: MeetingLedger(freeUsed: 3), now: at("2030-01-01T00:00:00Z")) == .blocked(.freeUsed, resets: nil), "years later the free meetings are still used")

// Minimum: 7 meetings in each period, counted from the purchase day
let bought = entry(boughtOn: "2026-09-15T10:00:00Z")
var paid = MeetingLedger(freeUsed: 3)
check(isOpen(MeetingRules.gate(plan: bought, ledger: paid, now: noon), left: 7), "buying unlocks the 7 meetings, the free ones stay used")
for _ in 1...7 { paid = MeetingRules.recordSaved(paid, plan: bought, now: noon) }
check(paid.paidUsed == 7 && paid.freeUsed == 3, "paid meetings do not touch the free count")
check(MeetingRules.gate(plan: bought, ledger: paid, now: noon) == .blocked(.periodUsed, resets: at("2026-12-15T10:00:00Z"), tier: .entry), "the 8th meeting in the period shows the paywall, and when the count resets")
check(MeetingRules.gate(plan: bought, ledger: paid, now: at("2026-12-14T23:59:59Z")) == .blocked(.periodUsed, resets: at("2026-12-15T10:00:00Z"), tier: .entry), "still blocked the last second of the period")
check(isOpen(MeetingRules.gate(plan: bought, ledger: paid, now: at("2026-12-15T10:00:00Z")), left: 7), "the count resets on renewal")
check(MeetingRules.gate(plan: bought, ledger: MeetingLedger(freeUsed: 3, periodStart: paid.periodStart, paidUsed: 4), now: noon) == .open(left: 3, resets: at("2026-12-15T10:00:00Z")), "left, and the day it resets")
let renewed = MeetingRules.recordSaved(paid, plan: bought, now: at("2026-12-20T10:00:00Z"))
check(renewed.paidUsed == 1 && renewed.periodStart == at("2026-12-15T10:00:00Z").timeIntervalSince1970, "the first meeting of a new period starts the count at 1")
check(MeetingRules.gate(plan: bought, ledger: renewed, now: at("2026-12-20T10:00:00Z")) == .open(left: 6, resets: at("2027-01-15T10:00:00Z")), "and the next reset is a month on")

// The period is the service's rule: from the original purchase date, in UTC, the day clamped in short months
let jan31 = at("2026-01-31T08:00:00Z")
check(MeetingRules.period(anchor: jan31, now: at("2026-02-10T00:00:00Z")).end == at("2026-02-28T08:00:00Z"), "31 Jan + 1 month is 28 Feb")
check(MeetingRules.period(anchor: jan31, now: at("2026-03-01T00:00:00Z")).start == at("2026-02-28T08:00:00Z"), "1 Mar is inside the period that began 28 Feb")
check(MeetingRules.period(anchor: jan31, now: at("2026-03-31T08:00:00Z")).start == at("2026-03-31T08:00:00Z"), "31 Mar starts the next one (counted from the anchor, not from 28 Feb)")
check(MeetingRules.period(anchor: jan31, now: at("2026-01-31T08:00:00Z")).start == jan31, "the purchase instant is the start of the first period")
check(MeetingRules.period(anchor: at("2026-11-20T12:00:00Z"), now: at("2026-11-01T00:00:00Z")).start == at("2026-11-20T12:00:00Z"), "a clock before the purchase does not go back in time")
check(MeetingRules.period(anchor: at("2024-02-29T00:00:00Z"), now: at("2026-11-20T12:00:00Z")).start == at("2026-10-29T00:00:00Z"), "years on, a leap-day purchase still lands on a day")
check(isOpen(MeetingRules.gate(plan: entry(boughtOn: "garbage"), ledger: paid, now: noon), left: 7), "no readable purchase date: never refuse for a date the app lacks")

// Standard and Business count like Minimum, with their own caps: 30 and 100 meetings in each period
func paidPlan(_ e: StoreEntitlement, boughtOn iso: String) -> PlanState {
    var plan = PlanLogic.plan(from: [e], timeZone: utc)
    plan.purchasedAt = iso
    return plan
}
let standard = paidPlan(cloud, boughtOn: "2026-09-15T10:00:00Z")
let biz = paidPlan(business, boughtOn: "2026-09-15T10:00:00Z")
check(standard.kind == .personal && biz.kind == .business, "the two plans under test")
check(isOpen(MeetingRules.gate(plan: standard, ledger: MeetingLedger(freeUsed: 3), now: noon), left: 30), "Standard has 30 meetings a month, the free ones stay used")
check(isOpen(MeetingRules.gate(plan: biz, ledger: MeetingLedger(freeUsed: 3), now: noon), left: 100), "Business has 100 meetings a month")
var standardLedger = MeetingLedger(freeUsed: 3)
for _ in 1...30 { standardLedger = MeetingRules.recordSaved(standardLedger, plan: standard, now: noon) }
check(standardLedger.paidUsed == 30 && standardLedger.freeUsed == 3, "Standard meetings are counted when saved, apart from the free count")
check(MeetingRules.gate(plan: standard, ledger: standardLedger, now: noon) == .blocked(.periodUsed, resets: at("2026-12-15T10:00:00Z"), tier: .personal), "the 31st Standard meeting shows the paywall, and when the count resets")
check(isOpen(MeetingRules.gate(plan: standard, ledger: MeetingLedger(freeUsed: 3, periodStart: standardLedger.periodStart, paidUsed: 29), now: noon), left: 1), "29 used: 1 left")
check(isOpen(MeetingRules.gate(plan: standard, ledger: standardLedger, now: at("2026-12-15T10:00:00Z")), left: 30), "the Standard count resets on renewal")
var bizLedger = MeetingLedger(freeUsed: 3)
for _ in 1...100 { bizLedger = MeetingRules.recordSaved(bizLedger, plan: biz, now: noon) }
check(MeetingRules.gate(plan: biz, ledger: bizLedger, now: noon) == .blocked(.periodUsed, resets: at("2026-12-15T10:00:00Z"), tier: .business), "the 101st Business meeting shows the paywall")
check(isOpen(MeetingRules.gate(plan: biz, ledger: MeetingLedger(freeUsed: 3, periodStart: bizLedger.periodStart, paidUsed: 99), now: noon), left: 1), "99 used: 1 left")
check(isOpen(MeetingRules.gate(plan: PlanLogic.plan(from: [cloud], timeZone: utc), ledger: MeetingLedger(freeUsed: 3, periodStart: 1, paidUsed: 99), now: noon), left: 30), "no readable purchase date: Standard is never refused for a date the app lacks")
check(MeetingRules.recordSaved(MeetingLedger(), plan: standard, now: noon).freeUsed == 0, "a Standard meeting does not use the free meetings up")

// A lapsed Minimum plan is Free again, with the free meetings as they were
check(MeetingRules.gate(plan: .free, ledger: paid, now: noon) == .blocked(.freeUsed, resets: nil), "after the plan lapses the free meetings are still used up")
check(isOpen(MeetingRules.gate(plan: .free, ledger: MeetingLedger(freeUsed: 1, periodStart: 5, paidUsed: 7), now: noon), left: 2), "meetings paid for do not use up the free ones")

// The Keychain's copy and the app's own backup of it: whichever has used the most wins, so neither hands meetings back
let phone = MeetingLedger(freeUsed: 2, periodStart: 100, paidUsed: 3)
let pad = MeetingLedger(freeUsed: 3, periodStart: 100, paidUsed: 1)
check(phone.merged(with: pad) == MeetingLedger(freeUsed: 3, periodStart: 100, paidUsed: 3) && pad.merged(with: phone) == phone.merged(with: pad), "merging takes the most used, either way round")
check(phone.merged(with: MeetingLedger(freeUsed: 0, periodStart: 200, paidUsed: 1)) == MeetingLedger(freeUsed: 2, periodStart: 200, paidUsed: 1), "a newer period replaces an older one")
check(MeetingLedger().merged(with: phone) == phone && phone.merged(with: MeetingLedger()) == phone, "an empty ledger changes nothing")
let stored = try! JSONEncoder().encode(phone)
check(try! JSONDecoder().decode(MeetingLedger.self, from: stored) == phone, "the ledger survives being stored")

// The words: Product Marketing's strings, exactly, in three languages, with the numbers from the config
let dec14 = at("2026-12-14T12:00:00Z")
func line(_ gate: MeetingGate, _ l: PlanCopy.Language) -> String? { PlanCopy.meetingsLeftLine(gate, language: l, timeZone: utc) }
check(line(.open(left: 2, resets: nil), .en) == "2 free meetings left" && line(.open(left: 1, resets: nil), .en) == "1 free meeting left", "record_left_free en")
check(line(.open(left: 2, resets: nil), .da) == "2 gratis m\u{F8}der tilbage" && line(.open(left: 1, resets: nil), .da) == "1 gratis m\u{F8}de tilbage", "record_left_free da")
check(line(.open(left: 2, resets: nil), .sv) == "2 gratis m\u{F6}ten kvar" && line(.open(left: 1, resets: nil), .sv) == "1 gratis m\u{F6}te kvar", "record_left_free sv")
check(line(.open(left: 0, resets: nil), .en) == "0 free meetings left" && line(.open(left: 0, resets: nil), .da) == "0 gratis m\u{F8}der tilbage", "zero uses the plural")
check(line(.open(left: 7, resets: dec14), .en) == "7 meetings left \u{B7} resets 14 Dec" && line(.open(left: 1, resets: dec14), .en) == "1 meeting left \u{B7} resets 14 Dec", "record_left_paid en")
check(line(.open(left: 7, resets: dec14), .da) == "7 m\u{F8}der tilbage \u{B7} nulstilles 14. dec." && line(.open(left: 1, resets: dec14), .da) == "1 m\u{F8}de tilbage \u{B7} nulstilles 14. dec.", "record_left_paid da")
check(line(.open(left: 7, resets: dec14), .sv) == "7 m\u{F6}ten kvar \u{B7} \u{E5}terst\u{E4}lls 14 dec." && line(.open(left: 1, resets: dec14), .sv) == "1 m\u{F6}te kvar \u{B7} \u{E5}terst\u{E4}lls 14 dec.", "record_left_paid sv")
check(line(.open(left: nil, resets: nil), .en) == nil && line(.blocked(.freeUsed, resets: nil), .en) == nil, "no line without a limit, or when blocked")
check(MeetingGate.open(left: 3, resets: nil).afterThisMeeting == .open(left: 2, resets: nil) && MeetingGate.open(left: 1, resets: dec14).afterThisMeeting == .open(left: 0, resets: dec14) && MeetingGate.open(left: nil, resets: nil).afterThisMeeting == .open(left: nil, resets: nil), "the record screen counts the take that is starting as spoken for")
check(PlanCopy.paywallTitle(.freeUsed, language: .en) == "You\u{2019}ve used your free meetings" && PlanCopy.paywallTitle(.freeUsed, language: .da) == "Du har brugt dine gratis m\u{F8}der" && PlanCopy.paywallTitle(.freeUsed, language: .sv) == "Du har anv\u{E4}nt dina gratis m\u{F6}ten", "paywall_free_over titles")
check(PlanCopy.paywallBody(.freeUsed, resets: nil, language: .en) == "A plan is needed to record again. Earlier recordings and transcripts stay available to view and export.", "paywall_free_over body en")
check(PlanCopy.paywallBody(.freeUsed, resets: nil, language: .da) == "Du skal have et abonnement for at optage igen. Tidligere optagelser og transskriptioner kan stadig ses og eksporteres.", "paywall_free_over body da")
check(PlanCopy.paywallBody(.freeUsed, resets: nil, language: .sv) == "Du beh\u{F6}ver en prenumeration f\u{F6}r att spela in igen. Tidigare inspelningar och transkriptioner kan fortfarande visas och exporteras.", "paywall_free_over body sv")
check(PlanCopy.paywallAction(.freeUsed, language: .en) == "View plans" && PlanCopy.paywallAction(.freeUsed, language: .da) == "Se abonnementer" && PlanCopy.paywallAction(.freeUsed, language: .sv) == "Visa prenumerationer", "paywall_free_over buttons")
check(PlanCopy.notNow(language: .en) == "Not now" && PlanCopy.notNow(language: .da) == "Ikke nu" && PlanCopy.notNow(language: .sv) == "Inte nu", "the other button")
check(PlanCopy.paywallTitle(.periodUsed, language: .en) == "You\u{2019}ve reached this month\u{2019}s limit" && PlanCopy.paywallTitle(.periodUsed, language: .da) == "Du har n\u{E5}et m\u{E5}nedens gr\u{E6}nse" && PlanCopy.paywallTitle(.periodUsed, language: .sv) == "Du har n\u{E5}tt m\u{E5}nadens gr\u{E4}ns", "paywall_month_over titles")
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, language: .en, timeZone: utc) == "Your 7-meeting count resets 14 Dec.", "paywall_month_over body en, the limit from the config")
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, language: .da, timeZone: utc) == "Din gr\u{E6}nse p\u{E5} 7 m\u{F8}der nulstilles 14. dec.", "paywall_month_over body da")
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, language: .sv, timeZone: utc) == "Din gr\u{E4}ns p\u{E5} 7 m\u{F6}ten \u{E5}terst\u{E4}lls 14 dec.", "paywall_month_over body sv")
check(PlanCopy.paywallAction(.periodUsed, tier: .entry, language: .en) == "Upgrade to Standard" && PlanCopy.paywallAction(.periodUsed, tier: .entry, language: .da) == "Opgrader til Standard" && PlanCopy.paywallAction(.periodUsed, tier: .entry, language: .sv) == "Uppgradera till Standard", "paywall_month_over buttons: Minimum offers Standard")
check(PlanCopy.paywallAction(.periodUsed, tier: .personal, language: .en) == "Upgrade to Business" && PlanCopy.paywallAction(.periodUsed, tier: .personal, language: .da) == "Opgrader til Business" && PlanCopy.paywallAction(.periodUsed, tier: .personal, language: .sv) == "Uppgradera till Business", "Standard offers Business")
check(PlanCopy.paywallAction(.periodUsed, tier: .business, language: .en) == "OK" && PlanCopy.paywallAction(.periodUsed, tier: .business, language: .da) == "OK" && PlanCopy.paywallAction(.periodUsed, tier: .business, language: .sv) == "OK", "Business has no plan above it: only OK")
check(PlanCopy.offersUpgrade(.freeUsed, tier: nil) && PlanCopy.offersUpgrade(.periodUsed, tier: .entry) && PlanCopy.offersUpgrade(.periodUsed, tier: .personal) && !PlanCopy.offersUpgrade(.periodUsed, tier: .business), "the dialog offers an upgrade for everyone but Business")
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .personal, language: .en, timeZone: utc) == "Your 30-meeting count resets 14 Dec." && PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .business, language: .da, timeZone: utc) == "Din gr\u{E6}nse p\u{E5} 100 m\u{F8}der nulstilles 14. dec.", "the body counts the cap of the plan that is used up")
check(PlanCopy.cloudUsedUp(resets: dec14, language: .en, timeZone: utc) == "This meeting is processed on your device. Cloud is back 14 Dec." && PlanCopy.cloudUsedUp(resets: dec14, language: .da, timeZone: utc) == "Dette m\u{F8}de behandles p\u{E5} din enhed. Cloud er tilg\u{E6}ngelig igen den 14. dec." && PlanCopy.cloudUsedUp(resets: dec14, language: .sv, timeZone: utc) == "M\u{F6}tet behandlas p\u{E5} din enhet. Cloud \u{E4}r tillg\u{E4}ngligt igen 14 dec.", "cloud_used_up")
check(PlanCopy.cardLine(language: .en) == "7 meetings a month" && PlanCopy.cardLine(language: .da) == "7 m\u{F8}der om m\u{E5}neden" && PlanCopy.cardLine(language: .sv) == "7 m\u{F6}ten i m\u{E5}naden", "plan card line for Minimum, number from the config")
check(PlanCopy.cardLine(for: .personal, language: .en) == "30 meetings a month" && PlanCopy.cardLine(for: .business, language: .da) == "100 m\u{F8}der om m\u{E5}neden" && PlanCopy.cardLine(for: .business, language: .sv) == "100 m\u{F6}ten i m\u{E5}naden", "plan card lines for Standard and Business")
check(PlanCopy.cardPrice("19,00 kr.", language: .en) == "19,00 kr./month" && PlanCopy.cardPrice("19,00 kr.", language: .da) == "19,00 kr./m\u{E5}ned" && PlanCopy.cardPrice("19,00 kr.", language: .sv) == "19,00 kr./m\u{E5}nad", "plan_card_entry price, from the store")
check(SkjaldTier.entry.name == "Minimum" && SkjaldTier.entry.blurb == PlanCopy.cardLine(), "the plan is called Minimum in every language")
// Every string is filled in: no {placeholder} is left over, in any language, and no exclamation mark
for l in PlanCopy.Language.allCases {
    let all = [line(.open(left: 2, resets: nil), l), line(.open(left: 1, resets: dec14), l), PlanCopy.paywallTitle(.freeUsed, language: l), PlanCopy.paywallBody(.freeUsed, resets: nil, language: l),
               PlanCopy.paywallTitle(.periodUsed, language: l), PlanCopy.paywallBody(.periodUsed, resets: dec14, language: l, timeZone: utc), PlanCopy.paywallAction(.freeUsed, language: l),
               PlanCopy.paywallAction(.periodUsed, tier: .entry, language: l), PlanCopy.paywallAction(.periodUsed, tier: .business, language: l), PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .business, language: l, timeZone: utc), PlanCopy.notNow(language: l), PlanCopy.cloudUsedUp(resets: dec14, language: l, timeZone: utc), PlanCopy.cardLine(language: l), PlanCopy.cardLine(for: .business, language: l),
               PlanCopy.cardPrice("19 kr", language: l)].compactMap { $0 }.joined(separator: " ")
    check(!all.contains("{") && !all.contains("}") && !all.contains("!") && !all.contains(".."), "\(l): every placeholder is filled, no exclamation marks")
    check(!all.lowercased().contains("trial") && !all.lowercased().contains("free on device"), "\(l): no trial and no 'free on device'")
}
// The language follows the phone
check(PlanCopy.language(preferred: ["da-DK", "en-GB"]) == .da && PlanCopy.language(preferred: ["sv_SE"]) == .sv && PlanCopy.language(preferred: ["en-US"]) == .en, "Danish, Swedish and English")
check(PlanCopy.language(preferred: ["de-DE", "da-DK"]) == .da && PlanCopy.language(preferred: ["de-DE"]) == .en && PlanCopy.language(preferred: []) == .en, "the first known language wins, English otherwise")
// {date} is the person's own day, in the form the Danish "igen den {date}" assumes: day and month
check(PlanCopy.dateLabel(at("2026-12-14T23:30:00Z"), language: .da, timeZone: utc) == "14. dec." && PlanCopy.dateLabel(at("2026-12-14T23:30:00Z"), language: .da, timeZone: copenhagen) == "15. dec.", "the local day, not the UTC day")
check(PlanCopy.dateLabel(at("2026-03-01T12:00:00Z"), language: .sv, timeZone: utc) == "1 mars" && PlanCopy.dateLabel(at("2026-05-09T12:00:00Z"), language: .da, timeZone: utc) == "9. maj", "month names per language")
// Only the config holds the numbers: no other source file spells them out.
if let dir = ProcessInfo.processInfo.environment["SKJALD_IOS_DIR"] {
    let plansDir = dir + "/Sources/Features/Plans"
    for file in try! FileManager.default.contentsOfDirectory(atPath: plansDir) where file.hasSuffix(".swift") && file != "PlanConfig.swift" {
        let code = try! String(contentsOfFile: plansDir + "/" + file)
        let live = code.split(separator: "\n").filter { !$0.trimmingCharacters(in: .whitespaces).hasPrefix("//") }.joined(separator: "\n")
        for needle in ["freeMeetings = ", "entryMeetingsPerMonth = ", "entryHours = ", "personalMeetingsPerMonth = ", "businessMeetingsPerMonth = ", "personalHours = ", "businessHours = "] {
            check(!live.contains(needle), "\(file) must not define \(needle): the numbers live in PlanConfig")
        }
    }
}

if failures == 0 { print("plans: all passed") }
exit(failures == 0 ? 0 : 1)
