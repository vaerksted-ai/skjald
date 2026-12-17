import StoreKit
import StoreKitTest
import XCTest
@testable import Skjald_Native

/// The Skjald Cloud plans against StoreKit's local test session and `Skjald.storekit` (the same products as App Store
/// Connect: Cloud 29 is 3005 and Cloud 59 is 3006). These run the real `StoreKitService` and `PlanLogic`; what is not
/// covered is the part that needs the network: registering the signed transaction with the Skjald Cloud account.
///
/// **Status: typechecks against the iOS Simulator SDK (swiftc -typecheck with StoreKitService + PlanLogic, 26 tests; an earlier version did not: it called a
/// `PlanLogic.button` that does not exist); not seen to pass.** The same failure reproduces on macOS in a plain XCTest bundle. Run from the command line on a headless Simulator, StoreKit's test session cannot
/// save its configuration ("[SKTestSession] Error saving configuration file ... SKInternalErrorDomain Code=3"), even for the
/// one-product `Minimal.storekit` in `StoreKitEnvironmentTests`, so every test fails with "The store has no product".
/// Run them from Xcode (the SkjaldNativeTests scheme, Cmd-U), where the StoreKit testing service is available.
///
///   xcodebuild test -project SkjaldNative.xcodeproj -scheme SkjaldNativeTests -destination 'id=<simulator>' CODE_SIGNING_ALLOWED=NO
final class StoreKitPlansTests: XCTestCase {
    private var session: SKTestSession!

    override func setUp() async throws {
        session = try SKTestSession(configurationFileNamed: "Skjald")
        session.resetToDefaultState()
        session.disableDialogs = true
        session.clearTransactions()
    }

    override func tearDown() async throws {
        session.clearTransactions()
        session = nil
    }

    // MARK: Products

    func testEveryTierIsOnSaleWithAPrice() async {
        let offers = await StoreKitService.offers()
        XCTAssertEqual(Set(offers.keys), [.cloud29, .cloud59, .cloudUnlimited])
        XCTAssertTrue(offers[.cloud29]?.displayPrice.contains("29") == true, "Cloud 29: \(String(describing: offers[.cloud29]))")
        XCTAssertTrue(offers[.cloud59]?.displayPrice.contains("59") == true, "Cloud 59: \(String(describing: offers[.cloud59]))")
        XCTAssertTrue(offers[.cloudUnlimited]?.displayPrice.contains("149") == true, "Cloud Unlimited: \(String(describing: offers[.cloudUnlimited]))")
    }

    func testNothingBoughtIsFree() async {
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan, .free)
    }

    // MARK: Purchase

    func testBuyingCloud29GivesTheCloud29PlanAndASignedTransaction() async throws {
        let token = UUID()
        let purchase = try await StoreKitService.purchase(.cloud29, accountToken: token)
        XCTAssertEqual(purchase.state, .success)
        let jws = try XCTUnwrap(purchase.signedTransaction)
        XCTAssertEqual(jws.split(separator: ".").count, 3, "a JWS has three parts")

        let entitlements = await StoreKitService.entitlements()
        let plan = PlanLogic.plan(from: entitlements)
        XCTAssertEqual(plan.kind, .cloud29)
        XCTAssertTrue(plan.autoRenews)
        XCTAssertNotNil(plan.renewsOn, "the paid period has an end")
        let held = try XCTUnwrap(PlanLogic.entitlement(for: plan, in: entitlements), "the entitlement behind the plan")
        XCTAssertEqual(held.signedTransaction?.split(separator: ".").count, 3, "and it carries a signed transaction to register")
    }

    func testThePurchaseIsTiedToTheAccount() async throws {
        let token = UUID()
        _ = try await StoreKitService.purchase(.cloud29, accountToken: token)
        var seen = false
        for await result in Transaction.currentEntitlements {
            guard case .verified(let transaction) = result, transaction.productID == SkjaldTier.cloud29.productID else { continue }
            XCTAssertEqual(transaction.appAccountToken, token, "appAccountToken is what binds the purchase to the Skjald account")
            seen = true
        }
        XCTAssertTrue(seen, "the transaction is among the entitlements")
    }

    func testBuyingCloud59GivesTheCloud59Plan() async throws {
        let purchase = try await StoreKitService.purchase(.cloud59, accountToken: UUID())
        XCTAssertEqual(purchase.state, .success)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .cloud59)
        XCTAssertEqual(plan.name, "Cloud 59")
    }

    /// The sheet offers Cloud 59 to someone on Cloud 29 and nothing to someone on Cloud 59 (`PlanSheet` compares ranks).
    func testTheSheetOffersOnlyWhatIsAboveThePlanBought() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.tier, .cloud29)
        XCTAssertGreaterThan(SkjaldTier.cloud59.rank, try XCTUnwrap(plan.tier).rank)
    }

    // MARK: Restore, expiry, refund

    func testRestoreFindsAnEarlierPurchase() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        let restored = try await StoreKitService.restore()
        XCTAssertEqual(PlanLogic.plan(from: restored).kind, .cloud29)
    }

    func testAnExpiredSubscriptionIsFreeAgain() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        try session.expireSubscription(productIdentifier: SkjaldTier.cloud29.productID)
        // StoreKit delivers the change through Transaction.updates; give it a moment.
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    func testARefundEndsThePlan() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        let transaction = try XCTUnwrap(session.allTransactions().first, "the test session recorded the purchase")
        try await session.refundTransaction(identifier: UInt(transaction.identifier))
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free, "a revoked transaction is not an entitlement")
    }

    // MARK: Not a success

    func testACancelledPurchaseBuysNothing() async throws {
        session.failTransactionsEnabled = true
        session.failureError = .paymentCancelled
        let purchase = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        XCTAssertEqual(purchase.state, .cancelled)
        XCTAssertNil(purchase.signedTransaction)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    func testAskToBuyIsPendingNotBought() async throws {
        session.askToBuyEnabled = true
        let purchase = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        XCTAssertEqual(purchase.state, .pending)
        XCTAssertNil(purchase.signedTransaction)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free, "nothing is entitled until it is approved")
    }

    // MARK: The store's catalogue: ids, groups, no trial

    /// The ids that App Store Connect, `Skjald.storekit`, `SkjaldTier` and the service's `APPLE_PRODUCT_TIERS` share.
    func testTheProductIdsAreThoseOfAppStoreConnect() async throws {
        XCTAssertEqual(SkjaldTier.cloud29.productID, "3005")
        XCTAssertEqual(SkjaldTier.cloud59.productID, "3006")
        let products = try await Product.products(for: ["3005", "3006"])
        XCTAssertEqual(Set(products.map(\.id)), ["3005", "3006"])
        XCTAssertEqual(Set(products.compactMap { $0.subscription?.subscriptionGroupID }).count, 1, "all tiers are in one group, so one can replace the other")
        for product in products {
            XCTAssertEqual(product.type, .autoRenewable)
            XCTAssertEqual(product.subscription?.subscriptionPeriod.unit, .month)
            XCTAssertEqual(product.subscription?.subscriptionPeriod.value, 1)
        }
    }

    /// The top-up is a consumable of 60 kr (10 hours), not a subscription: it is not one of the tiers.
    func testTheTopUpIsAConsumableOf60Kr() async throws {
        XCTAssertEqual(PlanConfig.topupProductID, "3008")
        XCTAssertNil(SkjaldTier.tier(forProduct: PlanConfig.topupProductID), "a top-up is not a plan")
        let products = try await Product.products(for: [PlanConfig.topupProductID])
        XCTAssertEqual(products.count, 1)
        XCTAssertEqual(products.first?.type, .consumable)
        XCTAssertEqual(products.first?.price, 60)
    }

    /// The owner's rule: no trial and no introductory offer, in the store or the app.
    func testThereIsNoTrialAndNoIntroductoryOffer() async throws {
        for product in try await Product.products(for: ["3005", "3006"]) {
            XCTAssertNil(product.subscription?.introductoryOffer, "\(product.id) has an introductory offer")
            XCTAssertTrue(product.subscription?.promotionalOffers.isEmpty ?? true, "\(product.id) has a promotional offer")
        }
    }

    func testFamilySharingIsOff() async throws {
        for product in try await Product.products(for: ["3005", "3006"]) {
            XCTAssertFalse(product.isFamilyShareable, "\(product.id): a subscription is for one person, and one Skjald account")
        }
    }

    // MARK: More ways a purchase ends

    func testAPurchaseThatFailsInTheStoreThrowsAndBuysNothing() async throws {
        session.failTransactionsEnabled = true
        session.failureError = .unknown
        do {
            let purchase = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
            // Some StoreKit versions report a failed payment as a cancellation; either way nothing may be bought.
            XCTAssertNotEqual(purchase.state, .success)
        } catch {
            // Thrown: the paywall shows its description (PlanModel.subscribe).
        }
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    func testAskToBuyApprovedLaterBecomesThePlan() async throws {
        session.askToBuyEnabled = true
        let purchase = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        XCTAssertEqual(purchase.state, .pending)
        let pending = try XCTUnwrap(session.allTransactions().first { $0.pendingAskToBuyConfirmation }, "the session holds the pending purchase")
        let arrived = expectation(description: "the approval arrives through Transaction.updates")
        let listener = StoreKitService.listenForUpdates { arrived.fulfill() }
        defer { listener.cancel() }
        try session.approveAskToBuyTransaction(identifier: pending.identifier)
        await fulfillment(of: [arrived], timeout: 10)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .cloud29, "the approval gives the plan, with no tap in the app")
    }

    func testADeclinedAskToBuyBuysNothing() async throws {
        session.askToBuyEnabled = true
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        let pending = try XCTUnwrap(session.allTransactions().first { $0.pendingAskToBuyConfirmation })
        try session.declineAskToBuyTransaction(identifier: pending.identifier)
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    // MARK: Renewal, expiry, time travel

    func testARenewalKeepsThePlanAndMovesTheEnd() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        let first = PlanLogic.plan(from: await StoreKitService.entitlements())
        let before = try XCTUnwrap(first.renewsOn)
        let arrived = expectation(description: "the renewal arrives through Transaction.updates")
        arrived.assertForOverFulfill = false
        let listener = StoreKitService.listenForUpdates { arrived.fulfill() }
        defer { listener.cancel() }
        try session.forceRenewalOfSubscription(productIdentifier: SkjaldTier.cloud29.productID)
        await fulfillment(of: [arrived], timeout: 10)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .cloud29)
        XCTAssertTrue(plan.autoRenews)
        XCTAssertNotNil(plan.renewsOn)
        XCTAssertGreaterThanOrEqual(plan.renewsOn ?? "", before, "the new period ends no earlier than the old one")
    }

    func testSwitchingOffAutoRenewalKeepsThePlanButSaysItEnds() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        try session.disableAutoRenewForTransaction(identifier: try XCTUnwrap(session.allTransactions().first).identifier)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .cloud29, "paid until the end of the period")
        XCTAssertFalse(plan.autoRenews)
    }

    /// Time travel: the session's clock runs fast, one month passes in 30 seconds. With auto-renewal off the plan runs out by itself.
    func testWithoutRenewalThePlanExpiresWhenTheTimeComes() async throws {
        session.timeRate = .monthlyRenewalEveryThirtySeconds
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        try session.disableAutoRenewForTransaction(identifier: try XCTUnwrap(session.allTransactions().first).identifier)
        let during = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(during.kind, .cloud29)
        try await Task.sleep(nanoseconds: 40_000_000_000)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    func testAnExpiredPlanCanBeBoughtAgain() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        try session.expireSubscription(productIdentifier: SkjaldTier.cloud29.productID)
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let lapsed = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(lapsed, .free)
        let again = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        XCTAssertEqual(again.state, .success)
        let renewed = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(renewed.kind, .cloud29)
    }

    // MARK: Restore

    func testRestoreWithNothingBoughtFindsNothingToRegister() async throws {
        let restored = try await StoreKitService.restore()
        XCTAssertTrue(restored.isEmpty)
        let plan = PlanLogic.plan(from: restored)
        XCTAssertEqual(plan, .free)
        XCTAssertNil(PlanLogic.entitlement(for: plan, in: restored), "PlanModel.restore then says there is nothing to restore")
    }

    func testRestoreHandsOverTheSignedTransactionOfThePlan() async throws {
        _ = try await StoreKitService.purchase(.cloud59, accountToken: UUID())
        let restored = try await StoreKitService.restore()
        let plan = PlanLogic.plan(from: restored)
        let active = try XCTUnwrap(PlanLogic.entitlement(for: plan, in: restored))
        XCTAssertEqual(active.productId, "3006")
        XCTAssertEqual(active.signedTransaction?.split(separator: ".").count, 3, "what PlanModel.restore gives cloud_register_entitlement")
    }

    func testRestoreAfterARefundFindsNothing() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        let transaction = try XCTUnwrap(session.allTransactions().first)
        try await session.refundTransaction(identifier: UInt(transaction.identifier))
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let restored = try await StoreKitService.restore()
        XCTAssertTrue(restored.isEmpty, "a revoked transaction is not restored as a plan")
    }

    // MARK: What the service is given

    /// The signed transaction is what `cloud_register_entitlement` sends; its payload must carry what the service checks:
    /// the bundle id, the product, the account token and an expiry. (The signature itself is the service's to verify; the
    /// local session signs with Xcode's own certificate, so a service with Apple's roots refuses it: environment "Xcode".)
    func testTheSignedTransactionCarriesWhatTheServiceChecks() async throws {
        let token = UUID()
        let purchase = try await StoreKitService.purchase(.cloud29, accountToken: token)
        let jws = try XCTUnwrap(purchase.signedTransaction)
        let parts = jws.split(separator: ".")
        XCTAssertEqual(parts.count, 3)
        var payload = String(parts[1]).replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while payload.count % 4 != 0 { payload += "=" }
        let object = try JSONSerialization.jsonObject(with: try XCTUnwrap(Data(base64Encoded: payload))) as? [String: Any]
        XCTAssertEqual(object?["productId"] as? String, "3005")
        XCTAssertEqual((object?["appAccountToken"] as? String)?.lowercased(), token.uuidString.lowercased())
        XCTAssertNotNil(object?["expiresDate"])
        XCTAssertNotNil(object?["originalTransactionId"])
        XCTAssertEqual(object?["bundleId"] as? String, Bundle.main.bundleIdentifier ?? "skjald.vaerksted.ai")
        XCTAssertNotEqual(object?["environment"] as? String, "Production")
    }

    // MARK: Moving between tiers (the group order in App Store Connect: Cloud 59 level 1, Cloud 29 level 2)

    func testCloud29ThenCloud59InTheSameGroup() async throws {
        _ = try await StoreKitService.purchase(.cloud29, accountToken: UUID())
        let second = try await StoreKitService.purchase(.cloud59, accountToken: UUID())
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        // Recorded, not asserted either way: whether this is an upgrade or a downgrade that waits for renewal depends on
        // the level order of the group, which is the owner's setting in App Store Connect.
        print("CLOUD29-THEN-CLOUD59 purchase=\(second.state) plan=\(plan.kind) renewsOn=\(plan.renewsOn ?? "-")")
        XCTAssertTrue([.cloud59, .cloud29].contains(plan.kind))
    }
}
