import StoreKit
import StoreKitTest
import XCTest
@testable import Skjald_Native

/// The Skjald Cloud plans against StoreKit's local test session and `Skjald.storekit` (the same products as App Store
/// Connect: Minimum 3004, Personal Cloud 3002 and Business 3003). These run the real `StoreKitService` and `PlanLogic`; what is not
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
        XCTAssertEqual(Set(offers.keys), [.entry, .personal, .business])
        XCTAssertTrue(offers[.entry]?.displayPrice.contains("19") == true, "Minimum: \(String(describing: offers[.entry]))")
        XCTAssertTrue(offers[.personal]?.displayPrice.contains("49") == true, "Personal: \(String(describing: offers[.personal]))")
        XCTAssertTrue(offers[.business]?.displayPrice.contains("119") == true, "Business: \(String(describing: offers[.business]))")
    }

    func testNothingBoughtIsFree() async {
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan, .free)
    }

    // MARK: Purchase

    func testBuyingPersonalGivesThePersonalPlanAndASignedTransaction() async throws {
        let token = UUID()
        let purchase = try await StoreKitService.purchase(.personal, accountToken: token)
        XCTAssertEqual(purchase.state, .success)
        let jws = try XCTUnwrap(purchase.signedTransaction)
        XCTAssertEqual(jws.split(separator: ".").count, 3, "a JWS has three parts")

        let entitlements = await StoreKitService.entitlements()
        let plan = PlanLogic.plan(from: entitlements)
        XCTAssertEqual(plan.kind, .personal)
        XCTAssertTrue(plan.autoRenews)
        XCTAssertNotNil(plan.renewsOn, "the paid period has an end")
        let held = try XCTUnwrap(PlanLogic.entitlement(for: plan, in: entitlements), "the entitlement behind the plan")
        XCTAssertEqual(held.signedTransaction?.split(separator: ".").count, 3, "and it carries a signed transaction to register")
    }

    func testThePurchaseIsTiedToTheAccount() async throws {
        let token = UUID()
        _ = try await StoreKitService.purchase(.personal, accountToken: token)
        var seen = false
        for await result in Transaction.currentEntitlements {
            guard case .verified(let transaction) = result, transaction.productID == SkjaldTier.personal.productID else { continue }
            XCTAssertEqual(transaction.appAccountToken, token, "appAccountToken is what binds the purchase to the Skjald account")
            seen = true
        }
        XCTAssertTrue(seen, "the transaction is among the entitlements")
    }

    func testBuyingBusinessGivesTheBusinessPlan() async throws {
        let purchase = try await StoreKitService.purchase(.business, accountToken: UUID())
        XCTAssertEqual(purchase.state, .success)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .business)
        XCTAssertEqual(plan.name, "Business")
    }

    /// The sheet offers Business to someone on Personal and nothing to someone on Business (`PlanSheet` compares ranks).
    func testTheSheetOffersOnlyWhatIsAboveThePlanBought() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.tier, .personal)
        XCTAssertGreaterThan(SkjaldTier.business.rank, try XCTUnwrap(plan.tier).rank)
    }

    // MARK: Restore, expiry, refund

    func testRestoreFindsAnEarlierPurchase() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        let restored = try await StoreKitService.restore()
        XCTAssertEqual(PlanLogic.plan(from: restored).kind, .personal)
    }

    func testAnExpiredSubscriptionIsFreeAgain() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        try session.expireSubscription(productIdentifier: SkjaldTier.personal.productID)
        // StoreKit delivers the change through Transaction.updates; give it a moment.
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    func testARefundEndsThePlan() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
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
        let purchase = try await StoreKitService.purchase(.personal, accountToken: UUID())
        XCTAssertEqual(purchase.state, .cancelled)
        XCTAssertNil(purchase.signedTransaction)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    func testAskToBuyIsPendingNotBought() async throws {
        session.askToBuyEnabled = true
        let purchase = try await StoreKitService.purchase(.personal, accountToken: UUID())
        XCTAssertEqual(purchase.state, .pending)
        XCTAssertNil(purchase.signedTransaction)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free, "nothing is entitled until it is approved")
    }

    /// The entry plan needs no Skjald account: with no `appAccountToken` it still buys, gives the Minimum plan, and carries
    /// the purchase date its monthly meetings are counted from.
    func testBuyingEntryWithNoAccountGivesTheEntryPlan() async throws {
        let purchase = try await StoreKitService.purchase(.entry, accountToken: nil)
        XCTAssertEqual(purchase.state, .success)
        let entitlements = await StoreKitService.entitlements()
        let plan = PlanLogic.plan(from: entitlements)
        XCTAssertEqual(plan.kind, .entry)
        XCTAssertTrue(plan.isPaid)
        XCTAssertNotNil(plan.renewsOn, "the paid period has an end")
        XCTAssertNotNil(PlanLogic.instant(plan.purchasedAt), "and a purchase date to count the month from")
        XCTAssertEqual(MeetingRules.gate(plan: plan, ledger: MeetingLedger(freeUsed: 3), now: Date()), .open(left: PlanConfig.entryMeetingsPerMonth, resets: MeetingRules.period(of: plan, now: Date()).end))
    }

    /// Minimum sits below Personal in the one subscription group: buying Personal replaces it.
    func testPersonalOutranksEntryWhenBothAreHeld() async throws {
        _ = try await StoreKitService.purchase(.entry, accountToken: nil)
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.tier, .personal)
        XCTAssertGreaterThan(SkjaldTier.personal.rank, SkjaldTier.entry.rank)
    }

    // MARK: The store's catalogue: ids, groups, no trial

    /// The ids that App Store Connect, `Skjald.storekit`, `SkjaldTier` and the service's `APPLE_PRODUCT_TIERS` share.
    func testTheProductIdsAreThoseOfAppStoreConnect() async throws {
        XCTAssertEqual(SkjaldTier.personal.productID, "3002")
        XCTAssertEqual(SkjaldTier.business.productID, "3003")
        XCTAssertEqual(SkjaldTier.entry.productID, "3004")
        let products = try await Product.products(for: ["3002", "3003", "3004"])
        XCTAssertEqual(Set(products.map(\.id)), ["3002", "3003", "3004"])
        XCTAssertEqual(Set(products.compactMap { $0.subscription?.subscriptionGroupID }).count, 1, "all tiers are in one group, so one can replace the other")
        for product in products {
            XCTAssertEqual(product.type, .autoRenewable)
            XCTAssertEqual(product.subscription?.subscriptionPeriod.unit, .month)
            XCTAssertEqual(product.subscription?.subscriptionPeriod.value, 1)
        }
    }

    /// The owner's rule: no trial and no introductory offer, in the store or the app.
    func testThereIsNoTrialAndNoIntroductoryOffer() async throws {
        for product in try await Product.products(for: ["3002", "3003", "3004"]) {
            XCTAssertNil(product.subscription?.introductoryOffer, "\(product.id) has an introductory offer")
            XCTAssertTrue(product.subscription?.promotionalOffers.isEmpty ?? true, "\(product.id) has a promotional offer")
        }
    }

    func testFamilySharingIsOff() async throws {
        for product in try await Product.products(for: ["3002", "3003", "3004"]) {
            XCTAssertFalse(product.isFamilyShareable, "\(product.id): a subscription is for one person, and one Skjald account")
        }
    }

    // MARK: More ways a purchase ends

    func testAPurchaseThatFailsInTheStoreThrowsAndBuysNothing() async throws {
        session.failTransactionsEnabled = true
        session.failureError = .unknown
        do {
            let purchase = try await StoreKitService.purchase(.personal, accountToken: UUID())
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
        let purchase = try await StoreKitService.purchase(.personal, accountToken: UUID())
        XCTAssertEqual(purchase.state, .pending)
        let pending = try XCTUnwrap(session.allTransactions().first { $0.pendingAskToBuyConfirmation }, "the session holds the pending purchase")
        let arrived = expectation(description: "the approval arrives through Transaction.updates")
        let listener = StoreKitService.listenForUpdates { arrived.fulfill() }
        defer { listener.cancel() }
        try session.approveAskToBuyTransaction(identifier: pending.identifier)
        await fulfillment(of: [arrived], timeout: 10)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .personal, "the approval gives the plan, with no tap in the app")
    }

    func testADeclinedAskToBuyBuysNothing() async throws {
        session.askToBuyEnabled = true
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        let pending = try XCTUnwrap(session.allTransactions().first { $0.pendingAskToBuyConfirmation })
        try session.declineAskToBuyTransaction(identifier: pending.identifier)
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    // MARK: Renewal, expiry, time travel

    func testARenewalKeepsThePlanAndMovesTheEnd() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        let first = PlanLogic.plan(from: await StoreKitService.entitlements())
        let before = try XCTUnwrap(first.renewsOn)
        let arrived = expectation(description: "the renewal arrives through Transaction.updates")
        arrived.assertForOverFulfill = false
        let listener = StoreKitService.listenForUpdates { arrived.fulfill() }
        defer { listener.cancel() }
        try session.forceRenewalOfSubscription(productIdentifier: SkjaldTier.personal.productID)
        await fulfillment(of: [arrived], timeout: 10)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .personal)
        XCTAssertTrue(plan.autoRenews)
        XCTAssertNotNil(plan.renewsOn)
        XCTAssertGreaterThanOrEqual(plan.renewsOn ?? "", before, "the new period ends no earlier than the old one")
    }

    func testSwitchingOffAutoRenewalKeepsThePlanButSaysItEnds() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        try session.disableAutoRenewForTransaction(identifier: try XCTUnwrap(session.allTransactions().first).identifier)
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(plan.kind, .personal, "paid until the end of the period")
        XCTAssertFalse(plan.autoRenews)
    }

    /// Time travel: the session's clock runs fast, one month passes in 30 seconds. With auto-renewal off the plan runs out by itself.
    func testWithoutRenewalThePlanExpiresWhenTheTimeComes() async throws {
        session.timeRate = .monthlyRenewalEveryThirtySeconds
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        try session.disableAutoRenewForTransaction(identifier: try XCTUnwrap(session.allTransactions().first).identifier)
        let during = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(during.kind, .personal)
        try await Task.sleep(nanoseconds: 40_000_000_000)
        let after = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(after, .free)
    }

    func testAnExpiredPlanCanBeBoughtAgain() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        try session.expireSubscription(productIdentifier: SkjaldTier.personal.productID)
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let lapsed = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(lapsed, .free)
        let again = try await StoreKitService.purchase(.personal, accountToken: UUID())
        XCTAssertEqual(again.state, .success)
        let renewed = PlanLogic.plan(from: await StoreKitService.entitlements())
        XCTAssertEqual(renewed.kind, .personal)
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
        _ = try await StoreKitService.purchase(.business, accountToken: UUID())
        let restored = try await StoreKitService.restore()
        let plan = PlanLogic.plan(from: restored)
        let active = try XCTUnwrap(PlanLogic.entitlement(for: plan, in: restored))
        XCTAssertEqual(active.productId, "3003")
        XCTAssertEqual(active.signedTransaction?.split(separator: ".").count, 3, "what PlanModel.restore gives cloud_register_entitlement")
    }

    func testRestoreAfterARefundFindsNothing() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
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
        let purchase = try await StoreKitService.purchase(.personal, accountToken: token)
        let jws = try XCTUnwrap(purchase.signedTransaction)
        let parts = jws.split(separator: ".")
        XCTAssertEqual(parts.count, 3)
        var payload = String(parts[1]).replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while payload.count % 4 != 0 { payload += "=" }
        let object = try JSONSerialization.jsonObject(with: try XCTUnwrap(Data(base64Encoded: payload))) as? [String: Any]
        XCTAssertEqual(object?["productId"] as? String, "3002")
        XCTAssertEqual((object?["appAccountToken"] as? String)?.lowercased(), token.uuidString.lowercased())
        XCTAssertNotNil(object?["expiresDate"])
        XCTAssertNotNil(object?["originalTransactionId"])
        XCTAssertEqual(object?["bundleId"] as? String, Bundle.main.bundleIdentifier ?? "skjald.vaerksted.ai")
        XCTAssertNotEqual(object?["environment"] as? String, "Production")
    }

    // MARK: Moving between tiers (the group order in App Store Connect: Personal level 1, Business level 2)

    func testPersonalThenBusinessInTheSameGroup() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        let second = try await StoreKitService.purchase(.business, accountToken: UUID())
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        // Recorded, not asserted either way: whether this is an upgrade or a downgrade that waits for renewal depends on
        // the level order of the group, which is the owner's setting in App Store Connect.
        print("PERSONAL-THEN-BUSINESS purchase=\(second.state) plan=\(plan.kind) renewsOn=\(plan.renewsOn ?? "-")")
        XCTAssertTrue([.business, .personal].contains(plan.kind))
    }
}
