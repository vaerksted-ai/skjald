import Foundation
import SwiftUI

/// The plan (Free, Cloud 29 or Cloud 59) and the paywall's actions (the Tauri app's `storeKitPlanService`). One for the app, so a
/// purchase that finishes outside it is seen wherever the plan is shown.
///
/// This is purchase plumbing: the service decides what Cloud includes. A purchase of either plan needs
/// a signed-in account (`appAccountToken`); the signed transaction is then registered with the account through the core
/// (`cloudRegisterEntitlement`).
@MainActor
final class PlanModel: ObservableObject {
    static let shared = PlanModel()

    @Published private(set) var plan: PlanState = .free
    /// StoreKit has been asked for the entitlements at least once, so `plan` is the person's plan and not the
    /// default Free it starts as.
    private(set) var planKnown = false
    /// The store's localized price per tier ("29,00 kr."), once it is known. A tier missing here is not for sale.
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
        planKnown = true
    }

    /// The plan for the meeting gate: the one already read, or, at a cold start before `refresh` has finished, a read
    /// of the entitlements alone (the device's own copy; it needs no network and not the prices), so someone who
    /// pays is never taken for Free just because the app was quick.
    func currentPlan() async -> PlanState {
        if !planKnown {
            plan = PlanLogic.plan(from: await StoreKitService.entitlements())
            planKnown = true
        }
        return plan
    }

    func clearNotice() { notice = nil }

    // MARK: Sign in and subscribe

    /// "Continue with Apple" on the plan sheet: signs in with the credential Apple's sheet gave (when there is one;
    /// someone already signed in only subscribes), then buys `tier`. A failed sign-in stops here with its sentence.
    /// A failed purchase leaves the person signed in: the notice says what happened and the sheet offers a retry.
    /// Returns whether the person now has the plan registered with their account.
    @discardableResult
    func signInAndSubscribe(_ tier: SkjaldTier, credential: AppleCredential?, core: SkjaldCore) async -> Bool {
        guard !busy else { return false }
        // Signed in or subscribed (or neither): takes waiting for Skjald Cloud are tried again either way.
        defer { NotificationCenter.default.post(name: .skjaldCloudAccountChanged, object: nil) }
        if let credential {
            busy = true
            notice = nil
            do {
                _ = try await core.cloudSignInApple(
                    identityToken: credential.identityToken,
                    rawNonce: credential.rawNonce,
                    authorizationCode: credential.authorizationCode
                )
            } catch {
                diagNote(category: "cloud", message: "Sign in with Apple was refused by the service: \(Self.plain(error))")
                notice = Self.plain(error)
                busy = false
                return false
            }
            busy = false
        }
        await subscribe(tier, core: core)
        return plan.isPaid && notice == nil
    }

    private static func plain(_ error: Error) -> String {
        if case SkjaldError.Failed(let message) = error { return message }
        return String(describing: error)
    }

    // MARK: Subscribe

    func subscribe(_ tier: SkjaldTier, core: SkjaldCore) async {
        guard !busy else { return }
        busy = true
        notice = nil
        defer { busy = false }

        let status = await core.cloudStatus()
        let accountToken: UUID
        switch PlanLogic.purchaseRoute(signedIn: status.signedIn, appAccountToken: status.appAccountToken) {
        case .withAccount(let token):
            // A token that is not a UUID is no token: the purchase needs an account.
            guard let uuid = UUID(uuidString: token) else {
                notice = PlanLogic.notice(for: .signInRequired)
                return
            }
            accountToken = uuid
        case .signInRequired:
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
        planKnown = true
    }

    // MARK: Restore

    func restore(core: SkjaldCore) async {
        guard !busy else { return }
        busy = true
        notice = nil
        defer {
            busy = false
            NotificationCenter.default.post(name: .skjaldCloudAccountChanged, object: nil)
        }
        do {
            let entitlements = try await StoreKitService.restore()
            plan = PlanLogic.plan(from: entitlements)
            planKnown = true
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
