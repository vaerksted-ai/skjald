import Foundation

/// The pure rules of the Skjald Cloud plan (frontend/src/services/storeKitPlanService.ts and
/// lib/cloudState.ts): no StoreKit and no UIKit, so `scripts/test-plans.sh` runs them on the Mac.
///
/// Skjald Cloud is an auto-renewing subscription. The plan is Cloud exactly while StoreKit reports a
/// verified, active entitlement for `SkjaldPlan.productID`. The entitlement is checked on the device
/// (StoreKit 2's JWS verification); the service learns of it from the signed transaction.
enum SkjaldPlan {
    /// The App Store product id of the monthly subscription. A PLACEHOLDER until the owner creates the
    /// product in App Store Connect; it must match `Skjald.storekit` for local testing, and it is the
    /// only place the id appears in the app.
    static let productID = "skjald.cloud.monthly"
}

/// One active subscription, as StoreKit reports it.
struct StoreEntitlement: Equatable {
    var productId: String
    /// ISO 8601.
    var expiresAt: String?
    var willRenew: Bool
    var isInTrial: Bool = false
    /// StoreKit's signed transaction (JWS), which the service verifies against Apple's roots.
    var signedTransaction: String?
}

enum PurchaseState: String, Equatable {
    case success, pending, cancelled, unverified
}

/// What the paywall does with a purchase result; unverified is a failure, not a plan.
enum StartOutcome: Equatable {
    case started, pending, cancelled, unverified
    /// Nobody is signed in: a purchase is tied to the account, so nothing is bought.
    case signInRequired
    /// The service refused the transaction: another Skjald account owns it.
    case accountConflict
}

struct PlanState: Equatable {
    enum Kind: Equatable { case free, cloud }
    var kind: Kind
    /// The local day (`YYYY-MM-DD`) the paid period ends.
    var renewsOn: String?
    var autoRenews: Bool

    static let free = PlanState(kind: .free, renewsOn: nil, autoRenews: false)
}

enum PlanLogic {
    /// Cloud iff `entitlements` holds an active entitlement for `productId`.
    static func plan(from entitlements: [StoreEntitlement], productId: String = SkjaldPlan.productID,
                     timeZone: TimeZone = .current) -> PlanState {
        guard let entitlement = entitlements.first(where: { $0.productId == productId }) else { return .free }
        return PlanState(kind: .cloud, renewsOn: localDay(entitlement.expiresAt, timeZone: timeZone),
                         autoRenews: entitlement.willRenew)
    }

    static func outcome(for state: PurchaseState) -> StartOutcome {
        switch state {
        case .success: return .started
        case .pending: return .pending
        case .cancelled: return .cancelled
        case .unverified: return .unverified
        }
    }

    /// The local calendar day of an ISO 8601 instant; nil for anything else.
    static func localDay(_ iso: String?, timeZone: TimeZone = .current) -> String? {
        guard let iso, let date = parse(iso) else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let c = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", c.year ?? 0, c.month ?? 0, c.day ?? 0)
    }

    private static func parse(_ iso: String) -> Date? {
        let plain = ISO8601DateFormatter()
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return plain.date(from: iso) ?? fractional.date(from: iso)
    }

    /// A purchase needs an account: Apple's transaction is tied to it by `appAccountToken`. The token to
    /// pass to StoreKit, or nil when nobody is signed in (a pasted beta key has no account, so no token).
    static func purchaseToken(signedIn: Bool, appAccountToken: String?) -> String? {
        guard signedIn, let token = appAccountToken, !token.isEmpty else { return nil }
        return token
    }

    /// Whether the service refused a transaction because another account owns it (HTTP 409).
    static func isEntitlementConflict(_ message: String?) -> Bool {
        let text = (message ?? "").lowercased()
        if text.contains("409") { return true }
        return ["another account", "another skjald account", "already used", "already bound", "already belongs",
                "already registered", "other account"].contains { text.contains($0) }
    }

    // MARK: Copy

    static let conflictNotice = "This purchase is already used by another Skjald account. Sign in to that account, or contact support."
    static let registerFailedNotice = "The purchase went through, but Skjald Cloud could not be told about it yet. Try Restore purchases."
    static let signInNotice = "Sign in to Skjald Cloud first. A purchase belongs to your account."
    static let pendingNotice = "Waiting for approval. Skjald Cloud turns on when the purchase is approved."
    static let unverifiedNotice = "The App Store could not confirm the purchase, so nothing was bought."
    static let unavailableNotice = "In-App Purchase is not available on this device."
    static let nothingToRestoreNotice = "There is no Skjald Cloud subscription to restore on this Apple ID."

    /// What the paywall says after a purchase; nil means it worked and the card changes instead.
    static func notice(for outcome: StartOutcome, registered: Bool = true) -> String? {
        switch outcome {
        case .started: return registered ? nil : registerFailedNotice
        case .pending: return pendingNotice
        case .cancelled: return nil
        case .unverified: return unverifiedNotice
        case .signInRequired: return signInNotice
        case .accountConflict: return conflictNotice
        }
    }
}
