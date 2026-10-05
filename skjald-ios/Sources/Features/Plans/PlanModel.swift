import Foundation
import SwiftUI

/// The plan (Free, Personal Cloud or Business) and the paywall's actions (the Tauri app's `storeKitPlanService`). One for the app, so a
/// purchase that finishes outside it is seen wherever the plan is shown.
///
/// This is purchase plumbing: the service decides what Cloud includes. A purchase needs a signed-in
/// account (`appAccountToken`); the signed transaction is then registered with the account through
/// the core (`cloudRegisterEntitlement`).
@MainActor
final class PlanModel: ObservableObject {
    static let shared = PlanModel()

    @Published private(set) var plan: PlanState = .free
    /// The store's localized price per tier ("39,00 kr."), once it is known. A tier missing here is not for sale.
    @Published private(set) var prices: [SkjaldTier: String] = [:]
    @Published private(set) var busy = false
    @Published private(set) var notice: String?

    private var updates: Task<Void, Never>?

    private init() {}

    /// Starts listening for purchases made outside the app, from launch. Idempotent.
    func start() {
        guard updates == nil else { return }
        updates = StoreKitService.listenForUpdates { [weak self] in
            Task { @MainActor in await self?.refresh() }
        }
        Task { await refresh() }
    }

    /// Reads the price and the entitlements.
    func refresh() async {
        prices = await StoreKitService.offers().mapValues(\.displayPrice)
        plan = PlanLogic.plan(from: await StoreKitService.entitlements())
    }

    func clearNotice() { notice = nil }

    // MARK: Subscribe

    func subscribe(_ tier: SkjaldTier, core: SkjaldCore) async {
        guard !busy else { return }
        busy = true
        notice = nil
        defer { busy = false }

        let status = await core.cloudStatus()
        guard let token = PlanLogic.purchaseToken(signedIn: status.signedIn, appAccountToken: status.appAccountToken),
              let accountToken = UUID(uuidString: token)
        else {
            notice = PlanLogic.notice(for: .signInRequired)
            return
        }
        do {
            let purchase = try await StoreKitService.purchase(tier, accountToken: accountToken)
            var outcome = PlanLogic.outcome(for: purchase.state)
            var registered = true
            if purchase.state == .success {
                switch await register(purchase.signedTransaction, core: core) {
                case .ok: break
                case .conflict: outcome = .accountConflict
                case .failed: registered = false
                }
                _ = await core.cloudStatus()   // the service's view of the plan, now that it knows
            }
            notice = PlanLogic.notice(for: outcome, registered: registered)
        } catch {
            notice = error.localizedDescription
        }
        plan = PlanLogic.plan(from: await StoreKitService.entitlements())
    }

    // MARK: Restore

    func restore(core: SkjaldCore) async {
        guard !busy else { return }
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let entitlements = try await StoreKitService.restore()
            plan = PlanLogic.plan(from: entitlements)
            guard let active = PlanLogic.entitlement(for: plan, in: entitlements) else {
                notice = PlanLogic.nothingToRestoreNotice
                return
            }
            switch await register(active.signedTransaction, core: core) {
            case .ok: break
            case .conflict: notice = PlanLogic.conflictNotice
            case .failed: notice = PlanLogic.registerFailedNotice
            }
        } catch {
            notice = error.localizedDescription
        }
    }

    // MARK: Cancel

    /// In-App Purchase cannot be cancelled from inside the app: the system's subscription sheet does it,
    /// and the plan is read again once it closes.
    func manage() async {
        await StoreKitService.manageSubscriptions()
        await refresh()
    }

    // MARK: Register

    private enum Registration { case ok, conflict, failed }

    /// Gives the signed transaction to the core, which binds it to the signed-in account. Best effort: a
    /// failure never breaks the purchase, the account simply shows no plan until it works (Restore retries).
    private func register(_ signedTransaction: String?, core: SkjaldCore) async -> Registration {
        guard let signedTransaction, !signedTransaction.isEmpty else { return .failed }
        do {
            _ = try await core.cloudRegisterEntitlement(signedTransaction: signedTransaction)
            return .ok
        } catch {
            return PlanLogic.isEntitlementConflict(String(describing: error)) ? .conflict : .failed
        }
    }
}
