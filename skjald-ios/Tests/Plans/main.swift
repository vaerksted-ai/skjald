import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

let utc = TimeZone(identifier: "UTC")!
let copenhagen = TimeZone(identifier: "Europe/Copenhagen")!
let cloud = StoreEntitlement(productId: SkjaldTier.personal.productID, expiresAt: "2026-11-04T10:00:00Z", willRenew: true,
                             isInTrial: false, signedTransaction: "jws")
let business = StoreEntitlement(productId: SkjaldTier.business.productID, expiresAt: "2026-12-01T10:00:00Z", willRenew: true,
                                isInTrial: false, signedTransaction: "jws-business")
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

// The paywall's buttons
let free = PlanState.free
let onPersonal = PlanLogic.plan(from: [cloud], timeZone: utc)
let onBusiness = PlanLogic.plan(from: [business], timeZone: utc)
check(PlanLogic.button(for: .personal, plan: free, price: "49,00 kr.", busy: false) == PlanLogic.TierButton(title: "Subscribe \u{B7} 49,00 kr. a month", enabled: true), "subscribe shows the store's price")
check(!PlanLogic.button(for: .personal, plan: free, price: "49,00 kr.", busy: true).enabled, "busy blocks it")
check(PlanLogic.button(for: .business, plan: free, price: nil, busy: false) == PlanLogic.TierButton(title: "Not available yet", enabled: false), "no price, nothing to buy")
check(PlanLogic.button(for: .personal, plan: onPersonal, price: "49,00 kr.", busy: false) == PlanLogic.TierButton(title: "Your plan", enabled: false), "the plan you have")
check(PlanLogic.button(for: .business, plan: onPersonal, price: "99,00 kr.", busy: false).enabled, "Business can be bought on top of Personal")
check(PlanLogic.button(for: .personal, plan: onBusiness, price: "49,00 kr.", busy: false) == PlanLogic.TierButton(title: "Included in Business", enabled: false), "Business includes Personal")

// What the paywall says
check(PlanLogic.notice(for: .started) == nil, "worked: the card changes")
check(PlanLogic.notice(for: .started, registered: false) == PlanLogic.registerFailedNotice, "bought but not registered")
check(PlanLogic.notice(for: .cancelled) == nil, "cancelling is not an error")
check(PlanLogic.notice(for: .signInRequired) == PlanLogic.signInNotice, "sign in first")
check(PlanLogic.notice(for: .accountConflict) == PlanLogic.conflictNotice, "conflict")
check(PlanLogic.notice(for: .pending) == PlanLogic.pendingNotice, "pending")
check(PlanLogic.notice(for: .unverified) == PlanLogic.unverifiedNotice, "unverified")

if failures == 0 { print("plans: all passed") }
exit(failures == 0 ? 0 : 1)
