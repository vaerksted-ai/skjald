import AuthenticationServices
import SwiftUI

/// Sign in and plan, in one sheet (design handoff v2 3b, T-14). The only place Skjald Cloud is sold: Settings
/// "See plans", the offer while a meeting is written up and the first Done of someone who chose Cloud only all open
/// it with `router.presentedSheet = .paywall`.
///
/// "Continue with Apple" is one action: Apple's sheet, the service sign-in, then the StoreKit purchase of the card
/// picked (`PlanModel.signInAndSubscribe`). There is no trial and no introductory offer. A cancelled Apple sheet
/// leaves everything as it was; a failed purchase leaves the person signed in with the reason inline and a retry;
/// Restore with nothing to restore says so inline. On iPad the system shows this sheet centred.
///
/// While `PlanConfig.cloudPlansForSale` is off the sheet sells nothing: it says on-device use is free with no limit and
/// Cloud is optional and in early access, and the cards, prices and Subscribe button below are not shown.
///
/// All three plans are sold (DECISIONS.md, settled 11 Oct, and the entry plan). Every plan has a meeting cap (`PlanConfig`);
/// Standard and Business differ in the cap and the hours a month, and Minimum needs no sign-in to buy (`PlanLogic.needsSignIn`). Nothing that is
/// not built is listed on a card, so there is no caveat line. Do not add a feature to Business here until it exists.
/// When the meeting gate sent the person here (`MeetingAllowance.blockedReason`, after its dialog) the sheet opens on the
/// plan that answers it: Minimum after the free meetings, the plan one step up after a paid plan's month.
struct PlanSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @EnvironmentObject private var store: TimelineStore
    @ObservedObject private var plans = PlanModel.shared
    @ObservedObject private var allowance = MeetingAllowance.shared

    @State private var picked: SkjaldTier = .personal
    @State private var signedIn = false
    @State private var failedAfterSignIn = false
    @State private var working = false
    /// The nonce of the Apple sheet that is open: Apple holds its hash, the service gets this.
    @State private var rawNonce = ""
    @State private var note: String?

    private var price: String? { plans.prices[picked] }
    private var canContinue: Bool { price != nil && !working && !plans.busy && !plans.plan.isPaid }

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text("SKJALD CLOUD")
                        .font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                        .accessibilityHidden(true)
                    Text(PlanConfig.cloudPlansForSale ? PlanLogic.sheetTitle : PlanLogic.closedTitle)
                        .font(Theme.body(26, weight: .bold)).tracking(-0.7).lineSpacing(2)
                        .foregroundStyle(Theme.foreground)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 10)
                        .accessibilityAddTraits(.isHeader)
                    points.padding(.top, 18)
                    if PlanConfig.cloudPlansForSale {
                        cards.padding(.top, 18)
                        planLine.padding(.top, 12)
                        disclosure.padding(.top, 18)
                    }
                }
                .padding(.horizontal, 28)
                .padding(.top, 8)
            }
            .scrollBounceBehavior(.basedOnSize)
            if PlanConfig.cloudPlansForSale { footer } else { closedFooter }
        }
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(Theme.Radius.sheet)
        .presentationBackground {
            ZStack {
                if !reduceTransparency { Rectangle().fill(.regularMaterial) }
                reduceTransparency ? Theme.sheetOpaque : Theme.glassSheet
            }
        }
        .task {
            plans.clearNotice()
            // Sent here by the meeting gate: the plan that answers it is picked.
            if let reason = allowance.blockedReason { picked = reason == .freeUsed ? .entry : (allowance.blockedTier?.next ?? .personal) }
            await plans.refresh()
            if let core = try? await store.coreHandle() { signedIn = await core.cloudStatus().signedIn }
        }
        .onChange(of: plans.plan) { plan in if plan.isPaid && plans.notice == nil { dismiss() } }
        .onDisappear { allowance.clearBlockedReason() }
    }

    // MARK: Pieces

    private var points: some View {
        VStack(spacing: 0) {
            ForEach(Array((PlanConfig.cloudPlansForSale ? PlanLogic.sheetPoints : PlanLogic.closedPoints).enumerated()), id: \.offset) { index, text in
                HStack(alignment: .top, spacing: 14) {
                    Text(String(format: "%02d", index + 1))
                        .font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.cyan)
                        .accessibilityHidden(true)
                    Text(text)
                        .font(Theme.body(14.5)).lineSpacing(3).foregroundStyle(Theme.lede)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .padding(.vertical, 12)
                .overlay(alignment: .top) { SettingsRule() }
            }
        }
    }

    private var cards: some View {
        HStack(spacing: 10) {
            ForEach(SkjaldTier.allCases, id: \.self) { tier in card(tier) }
        }
    }

    /// What the picked plan includes, in Product Marketing's card line, with the store's own price ("19,00 kr./month").
    private var planLine: some View {
        Text([plans.prices[picked].map { PlanCopy.cardPrice($0) }, PlanCopy.cardLine(for: picked)].compactMap { $0 }.joined(separator: " \u{B7} "))
            .font(Theme.body(14)).lineSpacing(3).foregroundStyle(Theme.lede)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func card(_ tier: SkjaldTier) -> some View {
        let on = tier == picked
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        return Button { picked = tier; SettingsHaptics.select() } label: {
            VStack(alignment: .leading, spacing: 4) {
                Text(tier.name)
                    .font(Theme.body(15, weight: .bold)).foregroundStyle(Theme.foreground)
                Text(plans.prices[tier] ?? "\u{2014}")
                    .font(Theme.body(22, weight: .bold)).tracking(-0.6).foregroundStyle(Theme.foreground)
                    .lineLimit(1).minimumScaleFactor(0.7)
                Text(PlanLogic.allowanceLabel(tier))
                    .font(Theme.mono(12)).foregroundStyle(Theme.muted)
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(shape.fill(on ? Theme.pinkFill : Color.clear))
            .overlay(shape.strokeBorder(on ? Theme.pink : Theme.border, lineWidth: on ? 1 : 0.5))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(PlanLogic.cardSpoken(tier, price: plans.prices[tier]))
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
    }

    /// The auto-renewal disclosure App Review asks for on a subscription's screen (3.1.2), quiet and below the plans.
    private var disclosure: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(SettingsCopy.subscriptionDisclosure(price: price), id: \.self) { line in
                Text(line).font(Theme.body(12)).lineSpacing(3).foregroundStyle(Theme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var footer: some View {
        VStack(spacing: 0) {
            if let message = note ?? plans.notice {
                Text(message)
                    .font(Theme.body(13.5)).lineSpacing(3).foregroundStyle(Theme.pink)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.bottom, 10)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            continueButton
                .frame(height: 54)
                .clipShape(Capsule())
                .opacity(canContinue ? 1 : 0.5)
                .disabled(!canContinue)
            Text(PlanLogic.continueLine(price: price, signedIn: signedIn, signInFirst: PlanLogic.needsSignIn(picked)))
                .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.muted)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 12)
            HStack(spacing: 18) {
                Button { Task { await restore() } } label: { Text("Restore") }
                    .disabled(working || plans.busy)
                Link("Terms", destination: SettingsCopy.termsURL)
                Link("Privacy", destination: SettingsCopy.privacyURL)
            }
            .font(Theme.body(13)).foregroundStyle(Theme.cyan)
            .frame(minHeight: 44)
        }
        .padding(.horizontal, 28)
        .padding(.top, 12)
        .padding(.bottom, 8)
    }

    /// The footer while no Cloud plan is for sale: nothing to buy, so a Close button and the legal links.
    private var closedFooter: some View {
        VStack(spacing: 0) {
            Button { dismiss() } label: {
                Text("Close")
                    .font(Theme.body(16, weight: .semibold)).foregroundStyle(Color.black)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color.white)
            }
            .frame(height: 54)
            .clipShape(Capsule())
            HStack(spacing: 18) {
                Link("Terms", destination: SettingsCopy.termsURL)
                Link("Privacy", destination: SettingsCopy.privacyURL)
            }
            .font(Theme.body(13)).foregroundStyle(Theme.cyan)
            .frame(minHeight: 44)
            .padding(.top, 12)
        }
        .padding(.horizontal, 28)
        .padding(.top, 12)
        .padding(.bottom, 8)
    }

    /// Apple's own button while signed out (it keeps Apple's mark and label), a plain white one once signed in, and for the
    /// entry plan, which needs no account, always.
    @ViewBuilder private var continueButton: some View {
        if signedIn || failedAfterSignIn || !PlanLogic.needsSignIn(picked) {
            Button { Task { await buy(credential: nil) } } label: {
                Text(PlanLogic.continueTitle(signedIn: true, failed: failedAfterSignIn))
                    .font(Theme.body(16, weight: .semibold)).foregroundStyle(Color.black)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color.white)
            }
            .accessibilityLabel(failedAfterSignIn ? "Try the purchase again" : "Subscribe to \(picked.name)")
        } else {
            SignInWithAppleButton(.continue) { request in
                let raw = AppleSignIn.makeRawNonce()
                rawNonce = raw
                request.requestedScopes = [.email]
                request.nonce = AppleSignIn.sha256Hex(raw)
            } onCompletion: { result in
                Task { await signedWithApple(result) }
            }
            .signInWithAppleButtonStyle(.white)
            .accessibilityLabel("Continue with Apple. Signs you in and subscribes to \(picked.name).")
        }
    }

    // MARK: Actions

    private func signedWithApple(_ result: Result<ASAuthorization, Error>) async {
        let nonce = rawNonce
        rawNonce = ""
        switch AppleSignIn.credential(from: result, rawNonce: nonce) {
        case .failure(.canceled):
            // Stay on the sheet, as it was.
            return
        case .failure(.message(let text)):
            diagNote(category: "cloud", message: "Sign in with Apple failed: \(text)")
            note = text
        case .success(let credential):
            await buy(credential: credential)
        }
    }

    private func buy(credential: AppleCredential?) async {
        guard let core = try? await store.coreHandle() else { return }
        working = true; note = nil
        defer { working = false }
        let done = await plans.signInAndSubscribe(picked, credential: credential, core: core)
        let status = await core.cloudStatus()
        signedIn = status.signedIn
        // Signed in and the purchase did not finish: stay signed in, say why, offer a retry.
        failedAfterSignIn = !done && status.signedIn && !plans.plan.isPaid
        // The watch hears about any paid plan, also one bought with no account (not registered, so not `done`).
        if plans.plan.isPaid { await WatchConnection.shared.pushContext() }
        if done { dismiss() }
    }

    private func restore() async {
        guard let core = try? await store.coreHandle() else { return }
        working = true; note = nil
        defer { working = false }
        await plans.restore(core: core)
        if plans.plan.isPaid { await WatchConnection.shared.pushContext() }
        if plans.plan.isPaid && plans.notice == nil { dismiss() }
    }
}
