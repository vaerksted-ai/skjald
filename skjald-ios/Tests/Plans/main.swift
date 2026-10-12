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
check(SkjaldTier.tier(forProduct: "3003") == .business && SkjaldTier.tier(forProduct: "nope") == nil, "product id to tier")
check(SkjaldTier.business.rank > SkjaldTier.personal.rank, "Business ranks above Personal")
check(SkjaldTier.personal.caveat == nil && SkjaldTier.business.caveat != nil, "only Business says what is not built")
check(SkjaldTier.personal.name == "Personal Cloud" && SkjaldTier.business.name == "Business", "names as in App Store Connect")
let plan = PlanLogic.plan(from: [other, cloud], timeZone: utc)
check(plan.kind == .personal && plan.renewsOn == "2026-11-04" && plan.autoRenews, "Personal with its renewal day")
check(plan.isPaid && plan.name == "Personal Cloud" && plan.tier == .personal, "Personal is paid and named")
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
check(PlanLogic.hoursLabel(.personal) == "10 H / MONTH" && PlanLogic.hoursLabel(.business) == "40 H / MONTH", "allowance in hours")
check(PlanLogic.cardSpoken(.personal, price: "49,00 kr.") == "Personal Cloud, 49,00 kr., 10 hours a month", "card read aloud")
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
check(PlanConfig.hours(for: .personal) == 10 && PlanConfig.hours(for: .business) == 40 && PlanConfig.wordsPerAudioMinute == 150, "placeholders from DECISIONS")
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
        // groupNumber: 1 is the highest level in App Store Connect; Business (rank 2) must outrank Personal.
        check((sub["groupNumber"] as! Int) == (level == 2 ? 1 : 2), "\(id) group level matches the tier rank")
    }
    check(Dictionary(uniqueKeysWithValues: subs.map { ($0["productID"] as! String, $0["displayPrice"] as! String) }) == ["3002": "49", "3003": "119"], "prices in the store file")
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
            check(text.contains("APPLE_PRODUCT_TIERS={\"3002\":\"personal\",\"3003\":\"business\"}"), "\(rel) maps 3002 to personal and 3003 to business")
        }
    }
}

if failures == 0 { print("plans: all passed") }
exit(failures == 0 ? 0 : 1)
