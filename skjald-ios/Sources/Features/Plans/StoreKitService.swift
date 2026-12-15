import Foundation
import StoreKit
import UIKit

/// StoreKit 2 for the Skjald subscriptions (Cloud 29 and Cloud 59) (the Tauri app's `tauri-plugin-storekit`, without the
/// IPC). Only `.verified` results are ever treated as entitled, and only verified transactions are
/// finished. Verification is StoreKit's on-device JWS check; the signed transaction is also handed to
/// Skjald Cloud, which verifies it against Apple's roots.
enum StoreKitService {
    struct Offer: Equatable {
        var displayPrice: String
    }

    struct Purchase: Equatable {
        var state: PurchaseState
        var signedTransaction: String?
    }

    /// A bought top-up the service has not yet been told about (StoreKit keeps it until it is finished).
    struct PendingTopup: Equatable {
        var id: UInt64
        var signedTransaction: String
        /// Refunded: nothing to add, only to finish.
        var revoked: Bool
    }

    private static let subscriptionsURL = PlanConfig.subscriptionsURL

    // MARK: Products

    /// The store's own localized price for each tier it knows. A tier the store does not know (or cannot be
    /// asked about) is left out, and the paywall then offers nothing to buy for it.
    static func offers() async -> [SkjaldTier: Offer] {
        guard let products = try? await Product.products(for: SkjaldTier.allCases.map(\.productID)) else { return [:] }
        var found: [SkjaldTier: Offer] = [:]
        for product in products {
            if let tier = SkjaldTier.tier(forProduct: product.id) { found[tier] = Offer(displayPrice: product.displayPrice) }
        }
        return found
    }

    // MARK: Purchase

    /// Buys `tier`, tied to the account by `appAccountToken` when there is one (both plans need an account:
    /// `PlanLogic.purchaseRoute`). Only a thrown StoreKit failure throws; `.success` means a verified
    /// transaction, already finished.
    static func purchase(_ tier: SkjaldTier, accountToken: UUID?) async throws -> Purchase {
        guard let product = try await Product.products(for: [tier.productID]).first else {
            throw StoreError("The store has no product \(tier.productID).")
        }
        let result: Product.PurchaseResult
        do {
            var options: Set<Product.PurchaseOption> = []
            if let accountToken { options.insert(.appAccountToken(accountToken)) }
            result = try await product.purchase(options: options)
        } catch StoreKitError.userCancelled {
            return Purchase(state: .cancelled, signedTransaction: nil)
        }
        switch result {
        case .success(let verification):
            guard case .verified(let transaction) = verification else {
                // Not entitled, and not finished: StoreKit could not vouch for it.
                return Purchase(state: .unverified, signedTransaction: nil)
            }
            await transaction.finish()
            return Purchase(state: .success, signedTransaction: verification.jwsRepresentation)
        case .pending:
            return Purchase(state: .pending, signedTransaction: nil)
        case .userCancelled:
            return Purchase(state: .cancelled, signedTransaction: nil)
        @unknown default:
            return Purchase(state: .cancelled, signedTransaction: nil)
        }
    }

    // MARK: Top-up (a consumable)

    /// The store's own localized price of one top-up pack ("60,00 kr."), nil when the store does not know the product.
    static func topupPrice() async -> String? {
        guard let products = try? await Product.products(for: [PlanConfig.topupProductID]) else { return nil }
        return products.first?.displayPrice
    }

    /// Buys one top-up pack, tied to the account by `appAccountToken`. Unlike a subscription, a consumable is **not finished
    /// here**: StoreKit keeps handing it out until `finishTopup`, and that happens only after the service has put the hours on
    /// the account, so a purchase that could not be registered (offline, signed out) is never lost.
    static func purchaseTopup(accountToken: UUID) async throws -> Purchase {
        guard let product = try await Product.products(for: [PlanConfig.topupProductID]).first else {
            throw StoreError("The store has no product \(PlanConfig.topupProductID).")
        }
        let result: Product.PurchaseResult
        do {
            result = try await product.purchase(options: [.appAccountToken(accountToken)])
        } catch StoreKitError.userCancelled {
            return Purchase(state: .cancelled, signedTransaction: nil)
        }
        switch result {
        case .success(let verification):
            guard case .verified = verification else { return Purchase(state: .unverified, signedTransaction: nil) }
            return Purchase(state: .success, signedTransaction: verification.jwsRepresentation)
        case .pending:
            return Purchase(state: .pending, signedTransaction: nil)
        case .userCancelled:
            return Purchase(state: .cancelled, signedTransaction: nil)
        @unknown default:
            return Purchase(state: .cancelled, signedTransaction: nil)
        }
    }

    /// The verified top-ups StoreKit still holds as unfinished: bought, but not yet registered with the account.
    static func unfinishedTopups() async -> [PendingTopup] {
        var found: [PendingTopup] = []
        for await result in Transaction.unfinished {
            guard case .verified(let transaction) = result, transaction.productID == PlanConfig.topupProductID else { continue }
            found.append(PendingTopup(id: transaction.id, signedTransaction: result.jwsRepresentation, revoked: transaction.revocationDate != nil))
        }
        return found
    }

    /// Tells StoreKit the top-up is dealt with, so it is not handed out again.
    static func finishTopup(_ id: UInt64) async {
        for await result in Transaction.unfinished {
            if case .verified(let transaction) = result, transaction.id == id {
                await transaction.finish()
                return
            }
        }
    }

    // MARK: Entitlements

    /// `AppStore.sync()` asks the App Store to send this Apple ID's purchases again (it may ask the
    /// person to sign in), then reads the entitlements. Dismissing the sign-in is not an error.
    static func restore() async throws -> [StoreEntitlement] {
        do {
            try await AppStore.sync()
        } catch StoreKitError.userCancelled {
            // Fall through to whatever is entitled now.
        }
        return await entitlements()
    }

    /// Verified, not revoked, auto-renewable. One entry per product: with a family-shared and an own
    /// subscription to the same product, the later expiry.
    static func entitlements() async -> [StoreEntitlement] {
        var latest: [String: Transaction] = [:]
        var signed: [String: String] = [:]
        for await result in Transaction.currentEntitlements {
            guard case .verified(let transaction) = result,
                  transaction.revocationDate == nil,
                  transaction.productType == .autoRenewable
            else { continue }
            let known = latest[transaction.productID]
            if known == nil || (transaction.expirationDate ?? .distantFuture) > (known?.expirationDate ?? .distantFuture) {
                latest[transaction.productID] = transaction
                signed[transaction.productID] = result.jwsRepresentation
            }
        }
        var active: [StoreEntitlement] = []
        let format = ISO8601DateFormatter()
        for transaction in latest.values {
            active.append(StoreEntitlement(
                productId: transaction.productID,
                expiresAt: transaction.expirationDate.map(format.string(from:)),
                willRenew: await willRenew(transaction.productID),
                signedTransaction: signed[transaction.productID],
                originalPurchaseAt: format.string(from: transaction.originalPurchaseDate)))
        }
        return active.sorted { $0.productId < $1.productId }
    }

    /// Whether the subscription renews, from the verified renewal info. When the store cannot be asked
    /// (offline) it says true: the entitlement is already established, and this only words a line.
    private static func willRenew(_ productId: String) async -> Bool {
        guard let product = try? await Product.products(for: [productId]).first,
              let subscription = product.subscription,
              let statuses = try? await subscription.status
        else { return true }
        for status in statuses {
            if case .verified(let renewal) = status.renewalInfo { return renewal.willAutoRenew }
        }
        return true
    }

    // MARK: Updates

    /// A purchase that finished outside the app (Ask to Buy approved, a renewal, a refund, family
    /// sharing) arrives here. Verified ones are finished; `onChange` says "read the entitlements again".
    static func listenForUpdates(onChange: @escaping @Sendable () -> Void) -> Task<Void, Never> {
        Task.detached(priority: .background) {
            for await result in Transaction.updates {
                // A top-up is finished only once the service has the hours (`finishTopup`), never here.
                if case .verified(let transaction) = result, transaction.productID != PlanConfig.topupProductID { await transaction.finish() }
                onChange()
            }
        }
    }

    // MARK: Manage

    /// The system's subscription sheet, over the foreground window; the App Store's subscriptions page
    /// in the browser if it cannot be shown.
    @MainActor
    static func manageSubscriptions() async {
        let scene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
        if let scene {
            do {
                try await AppStore.showManageSubscriptions(in: scene)
                return
            } catch {
                // Fall back to the page below.
            }
        }
        if let url = URL(string: subscriptionsURL) { _ = await UIApplication.shared.open(url) }
    }

    struct StoreError: LocalizedError {
        let message: String
        init(_ message: String) { self.message = message }
        var errorDescription: String? { message }
    }
}
