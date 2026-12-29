import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

let utc = TimeZone(identifier: "UTC")!
let copenhagen = TimeZone(identifier: "Europe/Copenhagen")!
let cloud = StoreEntitlement(productId: SkjaldTier.cloud39.productID, expiresAt: "2026-11-04T10:00:00Z", willRenew: true,
                             signedTransaction: "jws")
let business = StoreEntitlement(productId: SkjaldTier.cloud79.productID, expiresAt: "2026-12-01T10:00:00Z", willRenew: true,
                                signedTransaction: "jws-business")
let other = StoreEntitlement(productId: "something.else", expiresAt: "2027-01-01T00:00:00Z", willRenew: true)

// Plan from entitlements
check(PlanLogic.plan(from: []) == .free, "nothing is free")
check(PlanLogic.plan(from: [other]) == .free, "another product is not ours")
check(SkjaldTier.cloud39.productID == "3005" && SkjaldTier.cloud79.productID == "3006", "product ids as in App Store Connect")
check(SkjaldTier.cloudUnlimited.productID == "3007" && SkjaldTier.tier(forProduct: "3007") == .cloudUnlimited, "Cloud Unlimited is product 3007")
check(SkjaldTier.cloud39.next == .cloud79 && SkjaldTier.cloud79.next == .cloudUnlimited && SkjaldTier.cloudUnlimited.next == nil, "the sheet offers the plan one step up, and Cloud Unlimited has none")
check(SkjaldTier.cloud39.rank < SkjaldTier.cloud79.rank && SkjaldTier.cloud79.rank < SkjaldTier.cloudUnlimited.rank, "Cloud Unlimited ranks above Cloud 79, which ranks above Cloud 39")
check(SkjaldTier.allCases == [.cloud39, .cloud79, .cloudUnlimited], "the sheet lists the rows from the least to the most")
check(SkjaldTier.cloudUnlimited.isUnlimited && !SkjaldTier.cloud79.isUnlimited && SkjaldTier.cloudUnlimited.name == "Cloud Unlimited", "only Cloud Unlimited reads as unlimited")
check(SkjaldTier.tier(forProduct: "3006") == .cloud79 && SkjaldTier.tier(forProduct: "nope") == nil, "product id to tier")
check(SkjaldTier.tier(forProduct: "3002") == nil && SkjaldTier.tier(forProduct: "3003") == nil && SkjaldTier.tier(forProduct: "3004") == nil, "the old three products are not sold any more")
check(SkjaldTier.cloud39.name == "Cloud 39" && SkjaldTier.cloud79.name == "Cloud 79", "names as in App Store Connect")
let plan = PlanLogic.plan(from: [other, cloud], timeZone: utc)
check(plan.kind == .cloud39 && plan.renewsOn == "2026-11-04" && plan.autoRenews, "Cloud 39 with its renewal day")
check(plan.isPaid && plan.name == "Cloud 39" && plan.tier == .cloud39, "Cloud 39 is paid and named")
check(!PlanState.free.isPaid && PlanState.free.name == "Free" && PlanState.free.tier == nil, "Free is not paid")
check(PlanLogic.plan(from: [business], timeZone: utc).kind == .cloud79, "Cloud 79 is its own plan")
check(PlanLogic.plan(from: [cloud, business], timeZone: utc).kind == .cloud79, "holding both, the higher tier is the plan")
check(PlanLogic.plan(from: [cloud, business], timeZone: utc).renewsOn == "2026-12-01", "and its renewal day is the one shown")
let unlimitedEntitlement = StoreEntitlement(productId: SkjaldTier.cloudUnlimited.productID, expiresAt: "2026-12-20T10:00:00Z", willRenew: true, signedTransaction: "jws-unlimited")
check(PlanLogic.plan(from: [unlimitedEntitlement], timeZone: utc).kind == .cloudUnlimited && PlanLogic.plan(from: [unlimitedEntitlement], timeZone: utc).name == "Cloud Unlimited", "Cloud Unlimited is its own plan")
check(PlanLogic.plan(from: [cloud, business, unlimitedEntitlement], timeZone: utc).kind == .cloudUnlimited, "holding all three, Cloud Unlimited is the plan")
// No hour count and no meter for Cloud Unlimited, whoever reports the plan; the other plans keep both
check(!PlanLogic.showsAllowance(tierName: "Cloud Unlimited", storePlan: .free) && !PlanLogic.showsAllowance(tierName: nil, storePlan: PlanLogic.plan(from: [unlimitedEntitlement], timeZone: utc)), "Cloud Unlimited shows no allowance, by the service's name or by the store's plan")
check(PlanLogic.showsAllowance(tierName: "Cloud 79", storePlan: .free) && PlanLogic.showsAllowance(tierName: nil, storePlan: PlanLogic.plan(from: [cloud], timeZone: utc)) && PlanLogic.showsAllowance(tierName: nil, storePlan: .free), "the other plans show the hours left")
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

// The Cloud sheet: hours come from one config, prices from the store, words from PlanCopy in three languages
check(PlanCopy.hoursLine(.cloud39, language: .en) == "6 hours a month" && PlanCopy.hoursLine(.cloud79, language: .en) == "14 hours a month", "hours a month, en")
check(PlanCopy.hoursLine(.cloud39, language: .da) == "6 timer om m\u{E5}neden" && PlanCopy.hoursLine(.cloud79, language: .sv) == "14 timmar i m\u{E5}naden", "hours a month, da and sv")
check(PlanCopy.hoursLine(.cloudUnlimited, language: .en) == "Unlimited hours" && PlanCopy.hoursLine(.cloudUnlimited, language: .da) == "Ubegr\u{E6}nsede timer" && PlanCopy.hoursLine(.cloudUnlimited, language: .sv) == "Obegr\u{E4}nsat antal timmar", "Cloud Unlimited names no hours, en da sv")
check(PlanCopy.rowSpoken(.cloudUnlimited, price: "149,00 kr.", language: .en) == "Cloud Unlimited, 149,00 kr. a month, incl. VAT, Unlimited hours", "the Cloud Unlimited row read aloud has no hours")
check(PlanConfig.cloudUnlimitedFairUseHours == 60 && PlanConfig.cloudUnlimitedFairUseHours * 60 * PlanConfig.wordsPerAudioMinute == 540_000, "the fair-use line is exactly the 540 000 words the service grants")
check(PlanCopy.priceLine("39,00 kr.", language: .en) == "39,00 kr. a month, incl. VAT" && PlanCopy.priceLine("39,00 kr.", language: .da) == "39,00 kr. om m\u{E5}neden, inkl. moms" && PlanCopy.priceLine("39,00 kr.", language: .sv) == "39,00 kr. i m\u{E5}naden, inkl. moms", "the store's price with VAT said")
check(PlanCopy.rowSpoken(.cloud39, price: "39,00 kr.", language: .en) == "Cloud 39, 39,00 kr. a month, incl. VAT, 6 hours a month", "row read aloud")
check(PlanCopy.rowSpoken(.cloud79, price: nil, language: .en).contains("not for sale yet"), "no price says so")
check(PlanCopy.subscribeTitle(failed: false, language: .en) == "Subscribe" && PlanCopy.subscribeTitle(failed: true, language: .en) == "Try again", "the button's two wordings")
check(PlanCopy.continueLine(.cloud39, price: "39,00 kr.", signedIn: false, language: .en) == "Signs you in and subscribes to Cloud 39: 39,00 kr. a month.", "the line under the button, signed out")
check(PlanCopy.continueLine(.cloud79, price: "79,00 kr.", signedIn: true, language: .en) == "Subscribes to Cloud 79: 79,00 kr. a month.", "signed in: no sign-in claim")
check(PlanCopy.continueLine(.cloud39, price: nil, signedIn: false, language: .en) == "This plan is not for sale yet.", "no price, nothing promised")
check(PlanCopy.sheetPoints(language: .en).count == 3 && PlanCopy.sheetPoints(language: .en)[1].contains("24 hours"), "the ruled points take the retention from the config")
check(PlanCopy.cancelLine(language: .en).contains("](" + PlanConfig.subscriptionsURL + ")") && PlanConfig.subscriptionsURL == "https://apps.apple.com/account/subscriptions", "the cancel line links to the App Store's subscription settings")
check(PlanCopy.disclosure(language: .en).count == 3 && PlanCopy.disclosure(language: .da).count == 3 && PlanCopy.disclosure(language: .sv).count == 3, "the auto-renewal disclosure, in each language")
check(PlanConfig.hours(for: .cloud39) == 6 && PlanConfig.hours(for: .cloud79) == 14 && PlanConfig.wordsPerAudioMinute == 150, "hours from the service tiers: 54 000 and 126 000 words at 150 a minute")
check(PlanConfig.hours(for: .cloud39) * 60 * PlanConfig.wordsPerAudioMinute == 54_000 && PlanConfig.hours(for: .cloud79) * 60 * PlanConfig.wordsPerAudioMinute == 126_000, "the hours are exactly the words the service grants")
check(PlanConfig.retentionHours == 24 && PlanConfig.suggestMinMinutes == 45, "retention and suggestion threshold")
// Never the words free, trial or meetings left on the sheet, in any language, and every placeholder is filled
for l in PlanCopy.Language.allCases {
    let sheet = ([PlanCopy.sheetTitle(language: l)] + PlanCopy.sheetPoints(language: l) + PlanCopy.disclosure(language: l)
        + [PlanCopy.cancelLine(language: l), PlanCopy.hoursLine(.cloud39, language: l), PlanCopy.hoursLine(.cloud79, language: l),
           PlanCopy.priceLine("39,00 kr.", language: l), PlanCopy.notForSale(language: l), PlanCopy.subscribeTitle(failed: false, language: l),
           PlanCopy.subscribeTitle(failed: true, language: l), PlanCopy.continueLine(.cloud39, price: "39,00 kr.", signedIn: false, language: l),
           PlanCopy.continueLine(.cloud79, price: "79,00 kr.", signedIn: true, language: l), PlanCopy.restore(language: l), PlanCopy.terms(language: l),
           PlanCopy.privacy(language: l), PlanCopy.close(language: l), PlanCopy.conflictNotice(language: l), PlanCopy.registerFailedNotice(language: l),
           PlanCopy.signInNotice(language: l), PlanCopy.pendingNotice(language: l), PlanCopy.unverifiedNotice(language: l), PlanCopy.unavailableNotice(language: l),
           PlanCopy.nothingToRestoreNotice(language: l)]).joined(separator: " ").lowercased()
    for word in ["free", "trial", "gratis", "meetings left", "meeting left", "m\u{F8}der tilbage", "m\u{F6}ten kvar", "!"] {
        check(!sheet.contains(word), "\(l): the Cloud sheet never says '\(word)'")
    }
    check(!sheet.contains("{") && !sheet.contains("}") && !sheet.contains(".."), "\(l): every placeholder is filled")
    check(sheet.contains("24"), "\(l): the retention is said")
}
// Webhooks and integrations need a plan: the rule, and the words
check(!PlanLogic.hasCloudPlan(tierName: nil, storePlan: .free, tokenKind: nil), "no plan: webhooks and integrations stay closed")
check(PlanLogic.hasCloudPlan(tierName: "Cloud 39", storePlan: .free, tokenKind: "jwt"), "a tier the service reports opens them (bought on the web)")
check(PlanLogic.hasCloudPlan(tierName: nil, storePlan: PlanLogic.plan(from: [cloud]), tokenKind: nil), "a StoreKit plan opens them")
check(PlanLogic.hasCloudPlan(tierName: nil, storePlan: .free, tokenKind: "static"), "a beta key opens them")
check(!PlanLogic.hasCloudPlan(tierName: nil, storePlan: .free, tokenKind: "jwt"), "a signed-in account with no plan is still closed")
for l in PlanCopy.Language.allCases {
    let gate = [PlanCopy.gateTitle(language: l), PlanCopy.gateBody(language: l), PlanCopy.seePlans(language: l), PlanCopy.gateSendNotice(language: l)].joined(separator: " ").lowercased()
    check(!gate.contains("{") && !gate.contains("!") && !gate.contains("free") && !gate.contains("gratis") && !gate.contains("trial"), "\(l): the gate's words are plain")
}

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
check(PlanLogic.freeAllowanceLine(trialWordsLeft: nil) == nil, "no free allowance known: nothing said")
check(PlanLogic.freeAllowanceLine(trialWordsLeft: 0) == nil, "used up: nothing said")
check(PlanLogic.freeAllowanceLine(trialWordsLeft: 100) == nil, "under a minute: nothing said")
check(PlanLogic.freeAllowanceLine(trialWordsLeft: 9000) == "Free to try: about 60 minutes of Cloud, once. A plan carries on after it.", "9 000 words is 60 minutes")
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
let gb6: UInt64 = 6 * 1024, gb7: UInt64 = 7 * 1024
check(PlanLogic.offersTrialCard(ramMib: gb6, hasPlan: false, signedIn: false, dismissed: false) == PlanConfig.trialCardOn, "trial card: weak phone, no plan, signed out, not dismissed (shown only while the switch is on)")
check(!PlanConfig.trialCardOn, "trial card: off for 1.1 until Cloud plans are for sale")
check(!PlanLogic.offersTrialCard(ramMib: gb7, hasPlan: false, signedIn: false, dismissed: false), "trial card: exactly 7 GiB is not weak")
check(!PlanLogic.offersTrialCard(ramMib: gb8, hasPlan: false, signedIn: false, dismissed: false), "trial card: strong phone")
check(!PlanLogic.offersTrialCard(ramMib: gb6, hasPlan: true, signedIn: false, dismissed: false), "trial card: has a Cloud plan")
check(!PlanLogic.offersTrialCard(ramMib: gb6, hasPlan: false, signedIn: true, dismissed: false), "trial card: signed in, trial running or used")
check(!PlanLogic.offersTrialCard(ramMib: gb6, hasPlan: false, signedIn: false, dismissed: true), "trial card: Not now is for good")
check(!PlanLogic.offersTrialCard(ramMib: gb6, hasPlan: nil, signedIn: false, dismissed: false) && !PlanLogic.offersTrialCard(ramMib: gb6, hasPlan: false, signedIn: nil, dismissed: false), "trial card: nothing while the account is unknown")
check(PlanLogic.trialCardBody(device: "phone").contains("3 hours") && PlanLogic.trialCardTerms.contains("once per Apple account") && PlanLogic.trialCardTerms.contains("No webhooks or integrations"), "trial card says the terms")
check(!PlanLogic.trialCardBody(device: "phone").contains("kr") && !PlanLogic.trialCardTerms.contains("kr"), "trial card names no price")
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
    let oneTime = (config["products"] as? [[String: Any]]) ?? []
    check(oneTime.map { $0["productID"] as? String } == [PlanConfig.topupProductID] && oneTime.first?["type"] as? String == "Consumable", "the only one-time product is the top-up consumable (3008)")
    let groups = config["subscriptionGroups"] as! [[String: Any]]
    check(groups.count == 1, "one subscription group, so the Cloud plans replace each other")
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
        // groupNumber: 1 is the highest level in App Store Connect; Cloud Unlimited outranks Cloud 79, which outranks Cloud 39.
        check((sub["groupNumber"] as! Int) == SkjaldTier.allCases.count - level + 1, "\(id) group level matches the tier rank")
    }
    check(Dictionary(uniqueKeysWithValues: subs.map { ($0["productID"] as! String, $0["displayPrice"] as! String) }) == ["3005": "39", "3006": "79", "3007": "149"], "prices in the store file")
    check(subs.allSatisfy { sub in
        let tier = SkjaldTier.tier(forProduct: sub["productID"] as! String)!
        let shown = ((sub["localizations"] as? [[String: Any]])?.first?["displayName"]) as? String
        return sub["referenceName"] as? String == tier.name && shown == tier.name
    }, "the store file names each product as the app does (Cloud 39, Cloud 79, Cloud Unlimited)")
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
            // The older three stay mapped so existing rows resolve; the two new ones are the plans the app sells.
            check(text.contains("APPLE_PRODUCT_TIERS=") && text.contains("\"3005\":\"cloud39\"") && text.contains("\"3006\":\"cloud79\"") && text.contains("\"3007\":\"cloudunlimited\"") && text.contains("\"3002\":\"personal\"") && text.contains("\"3003\":\"business\""), "\(rel) maps 3005 to cloud39, 3006 to cloud79 and 3007 to cloudunlimited, and keeps the older ones")
        }
    }
}

// The purchase date an entitlement carries, from StoreKit
let datedEntitlement = StoreEntitlement(productId: "3005", expiresAt: "2026-12-15T10:00:00Z", willRenew: true, signedTransaction: "jws-dated",
                                        originalPurchaseAt: "2026-09-15T10:00:00Z")
let datedPlan = PlanLogic.plan(from: [datedEntitlement], timeZone: utc)
check(datedPlan.renewsOn == "2026-12-15" && datedPlan.purchasedAt == "2026-09-15T10:00:00Z" && datedPlan.autoRenews, "a plan keeps its renewal day and its purchase date")
check(PlanLogic.entitlement(for: datedPlan, in: [datedEntitlement, business])?.signedTransaction == "jws-dated", "the entitlement behind Cloud 39 is the one to register")
check(PlanLogic.plan(from: [cloud], timeZone: utc).purchasedAt == nil, "an entitlement without a purchase date gives none")

// Buying: both plans are tied to the account
check(PlanLogic.purchaseRoute(signedIn: false, appAccountToken: nil) == .signInRequired, "signed out: sign in first")
check(PlanLogic.purchaseRoute(signedIn: true, appAccountToken: nil) == .signInRequired, "a beta key has no account token: nothing is bought")
check(PlanLogic.purchaseRoute(signedIn: true, appAccountToken: "abc") == .withAccount(token: "abc"), "signed in, the purchase is tied to the account")


// MARK: The meeting gate
// On-device use is free with no meeting limit (10 Dec 2026): the gate always lets the next take start, whatever the plan, and there is
// no counter to use up. Record, import and the Watch all ask this one rule.
func at(_ iso: String) -> Date { ISO8601DateFormatter().date(from: iso)! }
check(MeetingRules.gate() == .open(left: nil, resets: nil) && MeetingRules.gate().isOpen, "the gate is open, with no meetings left to count")
check(MeetingGate.open(left: nil, resets: nil).afterThisMeeting == .open(left: nil, resets: nil), "no limit stays no limit once a take is spoken for")
check(PlanCopy.meetingsLeftLine(MeetingRules.gate(), language: .en) == nil && PlanCopy.meetingsLeftLine(MeetingRules.gate(), language: .da) == nil && PlanCopy.meetingsLeftLine(MeetingRules.gate(), language: .sv) == nil, "the record screen shows no meetings-left line")

// 1.1 sells no plan: the sheet is closed and first run stays on this phone (CTO, 27 Dec 2026; Apple products 3005 to 3008 have no metadata)
check(!PlanConfig.sheetSellsPlans && !PlanConfig.cloudPlansForSale && !PlanConfig.trialCardOn, "1.1 sells no Cloud plan, and first run stays on this phone")
let closedCopy = (PlanLogic.closedPoints + [PlanLogic.closedTitle]).joined(separator: " ").lowercased()
check(PlanLogic.closedPoints.count == 3 && closedCopy.contains("free") && closedCopy.contains("no limit") && closedCopy.contains("optional") && closedCopy.contains("early access"), "the closed sheet (what 1.1 shows) says on-device is free with no limit, and Cloud is optional and in early access")
for word in ["19", "49", "119", "kr", "per month", "a month", "subscribe", "3 free", "free meetings"] {
    check(!closedCopy.contains(word), "the closed sheet does not mention '\(word)'")
}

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
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, language: .en, timeZone: utc) == "Your 6 hours of Cloud come back 14 Dec.", "paywall_month_over body en, the hours from the config")
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, language: .da, timeZone: utc) == "Dine 6 timers Cloud er tilbage 14. dec.", "paywall_month_over body da")
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, language: .sv, timeZone: utc) == "Dina 6 timmar Cloud \u{E4}r tillbaka 14 dec.", "paywall_month_over body sv")
check(PlanCopy.paywallAction(.periodUsed, tier: .cloud39, language: .en) == "Upgrade to Cloud 79" && PlanCopy.paywallAction(.periodUsed, tier: .cloud39, language: .da) == "Opgrader til Cloud 79" && PlanCopy.paywallAction(.periodUsed, tier: .cloud39, language: .sv) == "Uppgradera till Cloud 79", "paywall_month_over buttons: Cloud 39 offers Cloud 79")
check(PlanCopy.paywallAction(.periodUsed, tier: .cloud79, language: .en) == "Upgrade to Cloud Unlimited" && PlanCopy.paywallAction(.periodUsed, tier: .cloud79, language: .da) == "Opgrader til Cloud Unlimited" && PlanCopy.paywallAction(.periodUsed, tier: .cloud79, language: .sv) == "Uppgradera till Cloud Unlimited", "Cloud 79 offers Cloud Unlimited")
check(PlanCopy.paywallAction(.periodUsed, tier: .cloudUnlimited, language: .en) == "OK" && PlanCopy.paywallAction(.periodUsed, tier: .cloudUnlimited, language: .da) == "OK" && PlanCopy.paywallAction(.periodUsed, tier: .cloudUnlimited, language: .sv) == "OK", "Cloud Unlimited has no plan above it: only OK")
check(PlanCopy.offersUpgrade(.freeUsed, tier: nil) && PlanCopy.offersUpgrade(.periodUsed, tier: .cloud39) && PlanCopy.offersUpgrade(.periodUsed, tier: .cloud79) && !PlanCopy.offersUpgrade(.periodUsed, tier: .cloudUnlimited), "the dialog offers an upgrade for everyone but Cloud Unlimited")
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .cloud79, language: .en, timeZone: utc) == "Your 14 hours of Cloud come back 14 Dec." && PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .cloud79, language: .da, timeZone: utc) == "Dine 14 timers Cloud er tilbage 14. dec.", "the body names the hours of the plan that is used up")
for l in PlanCopy.Language.allCases {
    let t = PlanCopy.paywallTitle(.periodUsed, tier: .cloudUnlimited, language: l) + " " + PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .cloudUnlimited, language: l, timeZone: utc)
    check(!t.contains("{") && !t.contains("60") && !t.lowercased().contains("limit") && !t.lowercased().contains("hour") && !t.lowercased().contains("timer") && !t.lowercased().contains("timmar"), "\(l): Cloud Unlimited's month-over text names no hours and no limit")
}
check(PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .cloudUnlimited, language: .en, timeZone: utc) == "Cloud is back 14 Dec. Until then your meetings are processed on your device.", "Cloud Unlimited month-over body en")
check(PlanCopy.paywallTitle(.periodUsed, tier: .cloud79, language: .en) == "You\u{2019}ve reached this month\u{2019}s limit", "the other plans keep the limit title")
check(PlanLogic.isUnlimited(tierName: "Cloud Unlimited", storePlan: .free) && PlanLogic.isUnlimited(tierName: nil, storePlan: PlanLogic.plan(from: [unlimitedEntitlement], timeZone: utc)) && !PlanLogic.isUnlimited(tierName: "Cloud 79", storePlan: .free) && !PlanLogic.isUnlimited(tierName: nil, storePlan: .free), "isUnlimited by the service's name, else by the store's plan")
check(PlanCopy.cloudUsedUp(resets: dec14, language: .en, timeZone: utc) == "This meeting is processed on your device. Cloud is back 14 Dec." && PlanCopy.cloudUsedUp(resets: dec14, language: .da, timeZone: utc) == "Dette m\u{F8}de behandles p\u{E5} din enhed. Cloud er tilg\u{E6}ngelig igen den 14. dec." && PlanCopy.cloudUsedUp(resets: dec14, language: .sv, timeZone: utc) == "M\u{F6}tet behandlas p\u{E5} din enhet. Cloud \u{E4}r tillg\u{E4}ngligt igen 14 dec.", "cloud_used_up")
// Every string is filled in: no {placeholder} is left over, in any language, and no exclamation mark
for l in PlanCopy.Language.allCases {
    let all = [line(.open(left: 2, resets: nil), l), line(.open(left: 1, resets: dec14), l), PlanCopy.paywallTitle(.freeUsed, language: l), PlanCopy.paywallBody(.freeUsed, resets: nil, language: l),
               PlanCopy.paywallTitle(.periodUsed, language: l), PlanCopy.paywallBody(.periodUsed, resets: dec14, language: l, timeZone: utc), PlanCopy.paywallAction(.freeUsed, language: l),
               PlanCopy.paywallAction(.periodUsed, tier: .cloud39, language: l), PlanCopy.paywallAction(.periodUsed, tier: .cloud79, language: l), PlanCopy.paywallBody(.periodUsed, resets: dec14, tier: .cloud79, language: l, timeZone: utc), PlanCopy.notNow(language: l), PlanCopy.cloudUsedUp(resets: dec14, language: l, timeZone: utc)].compactMap { $0 }.joined(separator: " ")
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
// Only the config holds the numbers: no other source file spells them out.
if let dir = ProcessInfo.processInfo.environment["SKJALD_IOS_DIR"] {
    let plansDir = dir + "/Sources/Features/Plans"
    for file in try! FileManager.default.contentsOfDirectory(atPath: plansDir) where file.hasSuffix(".swift") && file != "PlanConfig.swift" {
        let code = try! String(contentsOfFile: plansDir + "/" + file)
        let live = code.split(separator: "\n").filter { !$0.trimmingCharacters(in: .whitespaces).hasPrefix("//") }.joined(separator: "\n")
        for needle in ["cloud39Hours = ", "cloud79Hours = ", "cloudUnlimitedFairUseHours = ", "subscriptionsURL = \"https"] {
            check(!live.contains(needle), "\(file) must not define \(needle): the numbers live in PlanConfig")
        }
    }
}

// The top-up: a consumable pack, with its own words in all three languages
check(PlanConfig.topupProductID == "3008" && PlanConfig.topupHours == 10, "the top-up is product 3008, a pack of 10 hours")
check(SkjaldTier.tier(forProduct: PlanConfig.topupProductID) == nil, "the top-up is not a plan")
check(PlanLogic.plan(from: [StoreEntitlement(productId: PlanConfig.topupProductID, expiresAt: nil, willRenew: false)]) == .free, "a top-up never makes a plan")
for language in [PlanCopy.Language.en, .da, .sv] {
    let words = [PlanCopy.topupTitle(language: language), PlanCopy.topupLine(price: "70,00 kr.", language: language), PlanCopy.topupBuy(language: language),
                 PlanCopy.topupDone(language: language), PlanCopy.topupRegisterFailed(language: language)]
    check(words.allSatisfy { !$0.isEmpty && !$0.contains("{") }, "the top-up words are whole in \(language)")
    check(PlanCopy.topupLine(price: "70,00 kr.", language: language).contains("70,00 kr.") && PlanCopy.topupLine(price: "70,00 kr.", language: language).contains("10"), "the line names the price and the hours in \(language)")
}

if failures == 0 { print("plans: all passed") }
exit(failures == 0 ? 0 : 1)
