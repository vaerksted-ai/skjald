import StoreKit
import Tauri
import UIKit

struct SkProductsArgs: Decodable {
  let ids: [String]
}

struct SkPurchaseArgs: Decodable {
  let id: String
  /// The signed-in Skjald Cloud account's UUID; passed to StoreKit as `appAccountToken`.
  let appAccountToken: String?
}

struct SkProductInfo: Encodable {
  let id: String
  let displayName: String
  let displayPrice: String
  /// The decimal amount ("39"), locale-independent. For logic; never shown.
  let price: String
  let currencyCode: String
  let periodUnit: String?
  let periodValue: Int?

  init(_ product: Product) {
    id = product.id
    displayName = product.displayName
    displayPrice = product.displayPrice
    price = NSDecimalNumber(decimal: product.price).stringValue
    currencyCode = product.priceFormatStyle.currencyCode
    let period = product.subscription?.subscriptionPeriod
    periodUnit = period.map { SkProductInfo.unitName($0.unit) }
    periodValue = period?.value
  }

  private static func unitName(_ unit: Product.SubscriptionPeriod.Unit) -> String {
    switch unit {
    case .day: return "day"
    case .week: return "week"
    case .month: return "month"
    case .year: return "year"
    @unknown default: return "month"
    }
  }
}

struct SkProductsReply: Encodable {
  let products: [SkProductInfo]
}

struct SkPurchaseReply: Encodable {
  let state: String
  let productId: String
  let transactionId: String?
  let expiresAt: String?
  /// StoreKit's signed transaction (JWS) for a verified purchase, which Skjald Cloud verifies
  /// server-side against Apple's root certificates. Nil unless the purchase succeeded.
  let signedTransaction: String?
}

struct SkEntitlement: Encodable {
  let productId: String
  let expiresAt: String?
  let willRenew: Bool
  let isInTrial: Bool
  /// The JWS of the transaction behind this entitlement (see SkPurchaseReply).
  let signedTransaction: String?
}

struct SkEntitlementsReply: Encodable {
  let active: [SkEntitlement]
}

/// iOS-only: StoreKit 2 for the Skjald Cloud subscription.
///
/// Only `.verified` results are ever treated as entitled, and only verified
/// transactions are finished. Verification is StoreKit's on-device JWS check;
/// there is no server.
///
/// Events are delivered by long-poll, like `RecordingSessionPlugin`: the app's
/// Rust side calls `nextEvent` from a dedicated thread, and this plugin
/// resolves that call when `Transaction.updates` reports anything. The listener
/// starts in `init`, at app launch, so a purchase that finished outside the app
/// (Ask to Buy approved, a renewal, a refund, family sharing) is not missed.
class StoreKitPlugin: Plugin {
  private static let subscriptionsURL = "https://apps.apple.com/account/subscriptions"

  private let lock = NSLock()
  /// Set when an update arrives with nobody polling. Updates coalesce: the
  /// event only says "re-read the entitlements", so one is as good as many.
  private var changePending = false
  private var waiting: Invoke?
  private var updatesTask: Task<Void, Never>?

  override init() {
    super.init()
    updatesTask = Task.detached(priority: .background) { [weak self] in
      for await result in Transaction.updates {
        if case .verified(let transaction) = result {
          await transaction.finish()
        }
        self?.pushChange()
      }
    }
  }

  deinit {
    updatesTask?.cancel()
  }

  // MARK: Events

  private func pushChange() {
    lock.lock()
    defer { lock.unlock() }
    if let invoke = waiting {
      waiting = nil
      invoke.resolve(["kind": "entitlement_changed"])
    } else {
      changePending = true
    }
  }

  /// Resolves with the next event, now if one is pending, else when it happens.
  /// There is exactly one poller (the app's event thread).
  @objc public func nextEvent(_ invoke: Invoke) {
    lock.lock()
    defer { lock.unlock() }
    if changePending {
      changePending = false
      invoke.resolve(["kind": "entitlement_changed"])
    } else {
      waiting = invoke
    }
  }

  // MARK: Products

  /// The store's own name and localized price for each id, in the order asked.
  /// Ids the store does not know are left out.
  @objc public func products(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SkProductsArgs.self)
    Task {
      do {
        let found = try await Product.products(for: args.ids)
        let ordered = args.ids.compactMap { id in found.first { $0.id == id } }
        invoke.resolve(SkProductsReply(products: ordered.map(SkProductInfo.init)))
      } catch {
        invoke.reject(error.localizedDescription)
      }
    }
  }

  // MARK: Purchase

  /// Buys one product. Resolves with the outcome; only a thrown StoreKit failure
  /// rejects. `success` means a verified transaction, already finished.
  @objc public func purchase(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SkPurchaseArgs.self)
    var accountToken: UUID?
    if let raw = args.appAccountToken, !raw.isEmpty {
      guard let uuid = UUID(uuidString: raw) else {
        invoke.reject("The account token is not a valid UUID")
        return
      }
      accountToken = uuid
    }
    Task {
      do {
        guard let product = try await Product.products(for: [args.id]).first else {
          invoke.reject("The store has no product \(args.id)")
          return
        }
        let outcome = try await StoreKitPlugin.buy(product, accountToken: accountToken)
        invoke.resolve(outcome)
      } catch {
        invoke.reject(error.localizedDescription)
      }
    }
  }

  private static func buy(_ product: Product, accountToken: UUID?) async throws -> SkPurchaseReply {
    func reply(_ state: String, _ transaction: Transaction? = nil, jws: String? = nil) -> SkPurchaseReply {
      SkPurchaseReply(
        state: state,
        productId: product.id,
        transactionId: transaction.map { String($0.id) },
        expiresAt: transaction?.expirationDate.map(iso8601),
        signedTransaction: jws
      )
    }
    let result: Product.PurchaseResult
    do {
      var options: Set<Product.PurchaseOption> = []
      if let accountToken { options.insert(.appAccountToken(accountToken)) }
      result = try await product.purchase(options: options)
    } catch StoreKitError.userCancelled {
      return reply("cancelled")
    }
    switch result {
    case .success(let verification):
      guard case .verified(let transaction) = verification else {
        // Not entitled, and not finished: StoreKit could not vouch for it.
        return reply("unverified")
      }
      await transaction.finish()
      return reply("success", transaction, jws: verification.jwsRepresentation)
    case .pending:
      return reply("pending")
    case .userCancelled:
      return reply("cancelled")
    @unknown default:
      return reply("cancelled")
    }
  }

  // MARK: Entitlements

  /// `AppStore.sync()` asks the App Store to send this Apple ID's purchases
  /// again (it may ask the person to sign in), then reads the entitlements.
  /// Dismissing the sign-in is not an error: the entitlements are read as they are.
  @objc public func restore(_ invoke: Invoke) {
    Task {
      do {
        try await AppStore.sync()
      } catch StoreKitError.userCancelled {
        // Fall through to whatever is entitled now.
      } catch {
        invoke.reject(error.localizedDescription)
        return
      }
      invoke.resolve(SkEntitlementsReply(active: await StoreKitPlugin.activeEntitlements()))
    }
  }

  @objc public func entitlements(_ invoke: Invoke) {
    Task {
      invoke.resolve(SkEntitlementsReply(active: await StoreKitPlugin.activeEntitlements()))
    }
  }

  /// Verified, not revoked, auto-renewable. One entry per product: with a
  /// family-shared and an own subscription to the same product, the later expiry.
  private static func activeEntitlements() async -> [SkEntitlement] {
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
    var active: [SkEntitlement] = []
    for transaction in latest.values {
      active.append(
        SkEntitlement(
          productId: transaction.productID,
          expiresAt: transaction.expirationDate.map(iso8601),
          willRenew: await willRenew(transaction.productID),
          // An introductory offer; a free trial when the product is set up with one.
          isInTrial: transaction.offerType == .introductory,
          signedTransaction: signed[transaction.productID]
        ))
    }
    return active.sorted { $0.productId < $1.productId }
  }

  /// Whether the subscription renews, from the subscription's verified renewal
  /// info. When the store cannot be asked (offline) it says true: the
  /// entitlement itself is already established, and this only words a line.
  private static func willRenew(_ productId: String) async -> Bool {
    guard
      let product = try? await Product.products(for: [productId]).first,
      let subscription = product.subscription,
      let statuses = try? await subscription.status
    else { return true }
    for status in statuses {
      if case .verified(let renewal) = status.renewalInfo {
        return renewal.willAutoRenew
      }
    }
    return true
  }

  // MARK: Manage subscriptions

  /// The system's subscription sheet, over the foreground window. If it cannot
  /// be shown, the App Store's subscriptions page in the browser.
  @objc public func manageSubscriptions(_ invoke: Invoke) {
    Task { @MainActor in
      let scene = UIApplication.shared.connectedScenes
        .compactMap { $0 as? UIWindowScene }
        .first { $0.activationState == .foregroundActive }
      if let scene = scene {
        do {
          try await AppStore.showManageSubscriptions(in: scene)
          invoke.resolve([:])
          return
        } catch {
          // Fall back to the page below.
        }
      }
      guard let url = URL(string: StoreKitPlugin.subscriptionsURL), await UIApplication.shared.open(url) else {
        invoke.reject("Could not open subscription management")
        return
      }
      invoke.resolve([:])
    }
  }
}

private func iso8601(_ date: Date) -> String {
  ISO8601DateFormatter().string(from: date)
}

@_cdecl("init_plugin_storekit")
func initPlugin() -> Plugin {
  return StoreKitPlugin()
}
