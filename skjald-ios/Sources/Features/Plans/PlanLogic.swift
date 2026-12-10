import Foundation

/// The pure rules of the Skjald Cloud plans (frontend/src/services/storeKitPlanService.ts and lib/cloudState.ts):
/// no StoreKit and no UIKit, so `scripts/test-plans.sh` runs them on the Mac.
///
/// Skjald has four plans. **Free** needs no account and no purchase: everything is processed on the device, with no
/// limit on meetings (see `MeetingRules`). **Minimum**, **Standard** and **Business**
/// are auto-renewing monthly subscriptions in one App Store Connect group ("Skjald Cloud Subscriptions"). The plan
/// is whichever of them StoreKit reports a verified, active entitlement for. The entitlement is checked on the device (StoreKit 2's JWS verification); the service
/// learns of it from the signed transaction.
enum SkjaldTier: String, CaseIterable, Equatable {
    case entry, personal, business

    /// The App Store product id, as in App Store Connect (Skjald > Subscriptions). It must match
    /// `Skjald.storekit` for local testing, and the cloud service maps it to a usage tier in `APPLE_PRODUCT_TIERS`.
    var productID: String {
        switch self {
        case .entry: return "3004"   // ASSUMED until the product exists in App Store Connect
        case .personal: return "3002"
        case .business: return "3003"
        }
    }

    /// The name in App Store Connect and on the paywall. Standard was Personal Cloud until 20 Nov 2026; the product ids and the code names stay.
    var name: String {
        switch self {
        case .entry: return PlanCopy.entryName
        case .personal: return "Standard"
        case .business: return "Business"
        }
    }

    /// The plan one step up, which the month's paywall offers; nil for Business, the top.
    var next: SkjaldTier? {
        switch self {
        case .entry: return .personal
        case .personal: return .business
        case .business: return nil
        }
    }

    /// One line for the paywall's card (the App Store's own description of the product).
    var blurb: String {
        switch self {
        case .entry: return PlanCopy.cardLine()
        case .personal: return "Cloud transcriptions and processing"
        case .business: return "Great for individuals or small teams"
        }
    }

    /// Higher is more: Business includes what Standard does, and Standard what Minimum does.
    var rank: Int {
        switch self {
        case .entry: return 1
        case .personal: return 2
        case .business: return 3
        }
    }

    static func tier(forProduct id: String) -> SkjaldTier? { allCases.first { $0.productID == id } }
}

/// One active subscription, as StoreKit reports it.
struct StoreEntitlement: Equatable {
    var productId: String
    /// ISO 8601.
    var expiresAt: String?
    var willRenew: Bool
    /// StoreKit's signed transaction (JWS), which the service verifies against Apple's roots.
    var signedTransaction: String?
    /// ISO 8601: when the person first bought this product. The entry plan's monthly period is counted from it,
    /// the same rule as the service (`periodFor` in cloud/src/quota.ts).
    var originalPurchaseAt: String? = nil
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
    enum Kind: Equatable { case free, entry, personal, business }
    var kind: Kind
    /// The local day (`YYYY-MM-DD`) the paid period ends.
    var renewsOn: String?
    var autoRenews: Bool
    /// ISO 8601: when the person first bought the product behind this plan; nil for Free.
    var purchasedAt: String? = nil

    static let free = PlanState(kind: .free, renewsOn: nil, autoRenews: false)

    var isPaid: Bool { kind != .free }

    /// "Free", "Minimum", "Standard" or "Business".
    var name: String {
        switch kind {
        case .free: return "Free"
        case .entry: return SkjaldTier.entry.name
        case .personal: return SkjaldTier.personal.name
        case .business: return SkjaldTier.business.name
        }
    }

    var tier: SkjaldTier? {
        switch kind {
        case .free: return nil
        case .entry: return .entry
        case .personal: return .personal
        case .business: return .business
        }
    }

    /// The plan a tier gives.
    static func kind(of tier: SkjaldTier) -> Kind {
        switch tier {
        case .entry: return .entry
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
        return PlanState(kind: PlanState.kind(of: best.tier),
                         renewsOn: localDay(best.entitlement.expiresAt, timeZone: timeZone),
                         autoRenews: best.entitlement.willRenew,
                         purchasedAt: best.entitlement.originalPurchaseAt)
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

    /// The instant of an ISO 8601 string; nil for anything else.
    static func instant(_ iso: String?) -> Date? { iso.flatMap(parse) }

    private static func parse(_ iso: String) -> Date? {
        let plain = ISO8601DateFormatter()
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return plain.date(from: iso) ?? fractional.date(from: iso)
    }

    /// How a purchase of `tier` goes. Standard and Business are for Skjald Cloud, so a purchase is tied to the
    /// account by `appAccountToken` and needs a sign-in first. The entry plan also works with no account at all (a
    /// person who only records on the phone has no reason to make one): StoreKit alone vouches for it, and it is
    /// registered with the service only if the person signs in for Cloud.
    enum PurchaseRoute: Equatable {
        case withAccount(token: String)
        case withoutAccount
        case signInRequired
    }

    static func purchaseRoute(for tier: SkjaldTier, signedIn: Bool, appAccountToken: String?) -> PurchaseRoute {
        if let token = purchaseToken(signedIn: signedIn, appAccountToken: appAccountToken) { return .withAccount(token: token) }
        return tier == .entry ? .withoutAccount : .signInRequired
    }

    /// Whether buying `tier` starts with Sign in with Apple when nobody is signed in.
    static func needsSignIn(_ tier: SkjaldTier) -> Bool { tier != .entry }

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

    // MARK: The sheet's plan cards

    /// "7 H / MONTH": the card's allowance, in hours (the service counts words; see `PlanConfig`).
    static func hoursLabel(_ tier: SkjaldTier) -> String { "\(PlanConfig.hours(for: tier)) H / MONTH" }

    /// What a card promises each month: hours of Cloud for Standard and Business, meetings for Minimum.
    static func allowanceLabel(_ tier: SkjaldTier) -> String {
        tier == .entry ? PlanCopy.meetingsLabel(PlanConfig.entryMeetingsPerMonth) : hoursLabel(tier)
    }

    /// What a card reads aloud: "Standard, 49 kr, 7 hours a month".
    static func cardSpoken(_ tier: SkjaldTier, price: String?) -> String {
        let what = tier == .entry ? PlanCopy.meetingsSpoken(PlanConfig.entryMeetingsPerMonth) : "\(PlanConfig.hours(for: tier)) hours a month"
        return "\(tier.name), \(price ?? "not for sale yet"), \(what)"
    }

    /// The Continue button's wording: signed out it signs in first, signed in it only subscribes; after a
    /// failed purchase it says so. `price` nil (the store does not know the tier) disables it. The entry plan
    /// only subscribes, signed in or not (`signInFirst` is false for it).
    static func continueTitle(signedIn: Bool, failed: Bool, signInFirst: Bool = true) -> String {
        if failed { return "Try again" }
        return signedIn || !signInFirst ? "Subscribe" : "Continue with Apple"
    }

    /// The line under the button.
    static func continueLine(price: String?, signedIn: Bool, signInFirst: Bool = true) -> String {
        guard let price else { return "This plan is not for sale yet." }
        let what = signedIn || !signInFirst ? "Subscribes" : "Signs you in and subscribes"
        return "\(what): \(price) a month, cancel any time in the App Store."
    }

    /// The three ruled points on the sheet.
    static var sheetPoints: [String] {
        [
            "Write-ups in about a minute, on any phone",
            "Audio deleted after transcription, results expire in \(PlanConfig.retentionLabel)",
            "Every other meeting stays on the phone",
        ]
    }

    static let sheetTitle = "Faster write-ups, only for the meetings you choose."

    /// The sheet while no Cloud plan is for sale (`PlanConfig.cloudPlansForSale` is off): the truth about on-device use and
    /// Cloud, with no plan, price or meeting count.
    static let closedTitle = "On your device, Skjald is free."
    static let closedPoints = [
        "Recording, transcribing and writing up meetings on this device is free, with no limit on meetings and no account",
        "Skjald Cloud is optional and in early access. No Cloud plan is for sale yet",
        "Audio stays on this device unless you choose Cloud for a meeting",
    ]
    static let restoreNothingNotice = nothingToRestoreNotice

    // MARK: Allowance (the Cloud page)

    struct Allowance: Equatable {
        /// Whole minutes of audio left this period.
        var minutesLeft: Int
        /// 0...1, how much of the period's words are used.
        var usedFraction: Double

        /// "6 H 48 MIN LEFT", "48 MIN LEFT", "0 MIN LEFT".
        var label: String {
            let h = minutesLeft / 60, m = minutesLeft % 60
            return h > 0 ? "\(h) H \(m) MIN LEFT" : "\(m) MIN LEFT"
        }

        /// "6 hours 48 minutes left", for VoiceOver.
        var spoken: String {
            let h = minutesLeft / 60, m = minutesLeft % 60
            let parts = [h > 0 ? "\(h) \(h == 1 ? "hour" : "hours")" : nil, "\(m) \(m == 1 ? "minute" : "minutes")"]
            return parts.compactMap { $0 }.joined(separator: " ") + " left this month"
        }
    }

    /// The hours left from the service's words: left / words per minute, rounded down. Nil without a limit (a beta
    /// key has no plan and no allowance).
    static func allowance(usedWords: Double, limitWords: Double) -> Allowance? {
        guard limitWords > 0 else { return nil }
        let left = max(0, limitWords - usedWords)
        return Allowance(minutesLeft: Int(left / Double(PlanConfig.wordsPerAudioMinute)),
                         usedFraction: min(1, max(0, usedWords / limitWords)))
    }

    /// "8 Nov" from a local day `YYYY-MM-DD`; nil for anything else.
    static func shortDay(_ day: String?) -> String? {
        guard let day else { return nil }
        let p = day.split(separator: "-")
        guard p.count == 3, let m = Int(p[1]), let d = Int(p[2]), (1...12).contains(m) else { return nil }
        let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        return "\(d) \(names[m - 1])"
    }

    /// "Signed in with Apple · renews 8 Nov". Apple's private relay address is how an Apple sign-in shows; any other
    /// address is named, none says "Signed in". A subscription that will not renew says when it ends.
    static func accountLine(email: String?, renewsOn: String?, willRenew: Bool) -> String {
        var parts: [String] = []
        if let email, !email.isEmpty {
            parts.append(email.lowercased().hasSuffix("privaterelay.appleid.com") ? "Signed in with Apple" : "Signed in as \(email)")
        } else {
            parts.append("Signed in")
        }
        if let day = shortDay(renewsOn) { parts.append("\(willRenew ? "renews" : "ends") \(day)") }
        return parts.joined(separator: " \u{B7} ")
    }

    // MARK: Write-ups

    /// Where write-ups happen, in the order of the control.
    enum WriteMode: String, CaseIterable, Equatable {
        case device, ask, cloud, cloudOnly = "cloud_only"

        var label: String {
            switch self {
            case .device: return "On phone"
            case .ask: return "Ask each time"
            case .cloud: return "Cloud"
            case .cloudOnly: return "Cloud only"
            }
        }

        /// The one line under the control.
        func explanation(device: String) -> String {
            switch self {
            case .device: return "Every meeting is written up on this \(device). Nothing leaves it."
            case .ask: return "After Done, Skjald asks once per meeting. Long meetings suggest Cloud; short ones stay on the \(device)."
            case .cloud: return "New meetings are written up in Skjald Cloud. The models on this \(device) stay as a back-up."
            case .cloudOnly: return "New meetings are written up in Skjald Cloud and no model is kept on this \(device). Without a plan they wait here."
            }
        }

        var needsConnection: Bool { self == .ask || self == .cloud }
    }

    /// Whether a segment can be picked. Cloud and Ask each time need a connection (signed in); Cloud only does
    /// not, because onboarding sets it before anyone has signed in. Nothing is selectable while the plan is missing
    /// for the modes that send audio.
    static func selectable(_ mode: WriteMode, signedIn: Bool) -> Bool { !mode.needsConnection || signedIn }

    /// Picking Cloud only offers to free the models' space.
    static func offersModelRemoval(_ mode: WriteMode, removableMb: Int) -> Bool { mode == .cloudOnly && removableMb > 0 }

    /// "Remove downloaded models (1.7 GB)".
    static func removeModelsTitle(removableMb: Int) -> String {
        let size = removableMb >= 1000 ? String(format: "%.1f GB", Double(removableMb) / 1000) : "\(removableMb) MB"
        return "Remove downloaded models (\(size))"
    }

    /// Whether the plan sheet should open by itself for someone who chose Cloud only: their take is done and they
    /// have no connected plan yet, so it waits on the phone (DECISIONS 2).
    static func cloudOnlyNeedsPlan(chosen: String, signedIn: Bool, hasPlan: Bool) -> Bool {
        chosen == WriteMode.cloudOnly.rawValue && !(signedIn && hasPlan)
    }

    /// Whether the processing screen offers Cloud for this meeting: write-ups are on Ask each time, the meeting was
    /// not answered yet, and it is long or this phone is short of memory.
    static func offersCloud(mode: String, answered: Bool, minutes: Double, ramMib: UInt64) -> Bool {
        guard mode == WriteMode.ask.rawValue, !answered else { return false }
        return minutes > Double(PlanConfig.suggestMinMinutes) || ramMib < PlanConfig.suggestBelowRamMib
    }

    /// What the offer card says about what leaves. A meeting with a transcript sends the text (`POST /v1/outcomes`)
    /// and keeps the audio; one without a transcript uploads the audio.
    static func offerBody(hasTranscript: Bool, device: String) -> String {
        if hasTranscript {
            return "This meeting's transcript is sent to Skjald Cloud and the write-up comes back. The audio stays on this \(device). Your other meetings stay here."
        }
        return "This meeting's audio is uploaded, transcribed and written up. Skjald deletes the result from the server once it has it, and the server expires anything left after \(PlanConfig.retentionWords). Your other meetings stay here."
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
