import StoreKit
import StoreKitTest
import XCTest
@testable import Skjald_Native

/// The Skjald Cloud plans against StoreKit's local test session and `Skjald.storekit` (the same products as App Store
/// Connect: Personal Cloud 3002 and Business 3003). These run the real `StoreKitService` and `PlanLogic`; what is not
/// covered is the part that needs the network: registering the signed transaction with the Skjald Cloud account.
///
/// **Status: compiles; not seen to pass.** Run from the command line on a headless Simulator, StoreKit's test session cannot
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

    func testBothTiersAreOnSaleWithAPrice() async {
        let offers = await StoreKitService.offers()
        XCTAssertEqual(Set(offers.keys), [.personal, .business])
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

    func testTheButtonsFollowThePlanAfterAPurchase() async throws {
        _ = try await StoreKitService.purchase(.personal, accountToken: UUID())
        let plan = PlanLogic.plan(from: await StoreKitService.entitlements())
        let offers = await StoreKitService.offers().mapValues(\.displayPrice)
        XCTAssertEqual(PlanLogic.button(for: .personal, plan: plan, price: offers[.personal], busy: false).title, "Your plan")
        XCTAssertTrue(PlanLogic.button(for: .business, plan: plan, price: offers[.business], busy: false).enabled)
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
