import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

let utc = TimeZone(identifier: "UTC")!
let copenhagen = TimeZone(identifier: "Europe/Copenhagen")!
let cloud = StoreEntitlement(productId: SkjaldPlan.productID, expiresAt: "2026-11-04T10:00:00Z", willRenew: true,
                             isInTrial: false, signedTransaction: "jws")
let other = StoreEntitlement(productId: "something.else", expiresAt: "2027-01-01T00:00:00Z", willRenew: true)

// Plan from entitlements
check(PlanLogic.plan(from: []) == .free, "nothing is free")
check(PlanLogic.plan(from: [other]) == .free, "another product is not Cloud")
let plan = PlanLogic.plan(from: [other, cloud], timeZone: utc)
check(plan.kind == .cloud && plan.renewsOn == "2026-11-04" && plan.autoRenews, "Cloud with its renewal day")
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
