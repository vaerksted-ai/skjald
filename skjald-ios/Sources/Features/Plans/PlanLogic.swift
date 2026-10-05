import Foundation

/// The pure rules of the Skjald Cloud plans (frontend/src/services/storeKitPlanService.ts and lib/cloudState.ts):
/// no StoreKit and no UIKit, so `scripts/test-plans.sh` runs them on the Mac.
///
/// Skjald has three plans. **Free** needs no account and no purchase: everything is processed on the device.
/// **Personal Cloud** and **Business** are auto-renewing monthly subscriptions in one App Store Connect group
/// ("Skjald Cloud Subscriptions"). The plan is whichever of them StoreKit reports a verified, active
/// entitlement for. The entitlement is checked on the device (StoreKit 2's JWS verification); the service
/// learns of it from the signed transaction.
enum SkjaldTier: String, CaseIterable, Equatable {
    case personal, business

    /// The App Store product id, as in App Store Connect (Skjald > Subscriptions). It must match
    /// `Skjald.storekit` for local testing, and the cloud service maps it to a usage tier in `APPLE_PRODUCT_TIERS`.
    var productID: String {
        switch self {
        case .personal: return "3002"
        case .business: return "3003"
        }
    }

    /// The name in App Store Connect and on the paywall.
    var name: String {
        switch self {
        case .personal: return "Personal Cloud"
        case .business: return "Business"
        }
    }

    /// One line for the paywall's card (the App Store's own description of the product).
    var blurb: String {
        switch self {
        case .personal: return "Cloud transcriptions and processing"
        case .business: return "Great for individuals or small teams"
        }
    }

    /// What is not built yet, said where it is sold. Nil: nothing to warn about.
    var caveat: String? {
        switch self {
        case .personal: return nil
        case .business: return "Not available yet: meetings shared with a team, participant records, remote call capture and usability tests."
        }
    }

    /// Higher is more: Business includes what Personal does.
    var rank: Int { self == .personal ? 1 : 2 }

    static func tier(forProduct id: String) -> SkjaldTier? { allCases.first { $0.productID == id } }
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
    enum Kind: Equatable { case free, personal, business }
    var kind: Kind
    /// The local day (`YYYY-MM-DD`) the paid period ends.
    var renewsOn: String?
    var autoRenews: Bool

    static let free = PlanState(kind: .free, renewsOn: nil, autoRenews: false)

    var isPaid: Bool { kind != .free }

    /// "Free", "Personal Cloud" or "Business".
    var name: String {
        switch kind {
        case .free: return "Free"
        case .personal: return SkjaldTier.personal.name
        case .business: return SkjaldTier.business.name
        }
    }

    var tier: SkjaldTier? {
        switch kind {
        case .free: return nil
        case .personal: return .personal
        case .business: return .business
        }
    }
}

enum PlanLogic {
    /// The highest paid tier `entitlements` holds an active entitlement for; Free when there is none.
    static func plan(from entitlements: [StoreEntitlement], timeZone: TimeZone = .current) -> PlanState {
        let held = entitlements.compactMap { e in SkjaldTier.tier(forProduct: e.productId).map { (tier: $0, entitlement: e) } }
        guard let best = held.max(by: { $0.tier.rank < $1.tier.rank }) else { return .free }
        return PlanState(kind: best.tier == .business ? .business : .personal,
                         renewsOn: localDay(best.entitlement.expiresAt, timeZone: timeZone),
                         autoRenews: best.entitlement.willRenew)
    }

    /// The entitlement to register with the account after a restore: the one behind the plan.
    static func entitlement(for plan: PlanState, in entitlements: [StoreEntitlement]) -> StoreEntitlement? {
        guard let tier = plan.tier else { return nil }
        return entitlements.first { $0.productId == tier.productID }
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

    // MARK: The paywall's buttons

    struct TierButton: Equatable {
        var title: String
        var enabled: Bool
    }

    /// The Subscribe button of a tier's card. Only a tier the store knows (it has a price) can be bought; the plan
    /// you have, or one your plan already includes, cannot be bought again; a purchase in progress blocks the rest.
    static func button(for tier: SkjaldTier, plan: PlanState, price: String?, busy: Bool) -> TierButton {
        if plan.tier == tier { return TierButton(title: "Your plan", enabled: false) }
        if let held = plan.tier, held.rank > tier.rank { return TierButton(title: "Included in \(held.name)", enabled: false) }
        guard let price else { return TierButton(title: "Not available yet", enabled: false) }
        return TierButton(title: "Subscribe \u{B7} \(price) a month", enabled: !busy)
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
