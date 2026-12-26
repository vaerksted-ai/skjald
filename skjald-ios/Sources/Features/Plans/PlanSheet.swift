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
/// The sheet is something a person opens (Settings, the Cloud page, the Send settings), not a wall in front of a take. It says what Cloud does
/// (processing, webhooks and integrations), then one row per plan, full width so it reads at the smallest phone and the largest
/// text size: the name, the hours of Cloud a month, and the store's own price with VAT said. Below the rows is one line on how to
/// cancel, with a link to the App Store's subscription settings, and the auto-renewal disclosure App Review asks for. Its words are
/// `PlanCopy`'s, in English, Danish and Swedish. It never says free, trial or how many meetings are left.
///
/// While `PlanConfig.sheetSellsPlans` is off the sheet sells nothing: it says on-device use is free with no limit and Cloud is
/// optional and in early access, and the rows, prices and Subscribe button below are not shown.
///
/// Cloud 29 is picked when the sheet opens. Both plans need an account, so signed out the button is Apple's "Continue with Apple".
struct PlanSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @EnvironmentObject private var store: TimelineStore
    @ObservedObject private var plans = PlanModel.shared
    @ObservedObject private var allowance = MeetingAllowance.shared

    @State private var picked: SkjaldTier = .cloud29
    @State private var signedIn = false
    /// What the service granted for free, once signed in (`PlanLogic.freeAllowanceLine`); nil says nothing.
    @State private var freeLine: String?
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
                    Text(PlanConfig.sheetSellsPlans ? PlanCopy.sheetTitle() : PlanLogic.closedTitle)
                        .font(Theme.body(26, weight: .bold)).tracking(-0.7).lineSpacing(2)
                        .foregroundStyle(Theme.foreground)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 10)
                        .accessibilityAddTraits(.isHeader)
                    points.padding(.top, 18)
                    if PlanConfig.sheetSellsPlans {
                        rows.padding(.top, 18)
                        if plans.plan.isPaid, let topupPrice = plans.topupPrice { topup(price: topupPrice).padding(.top, 18) }
                        cancelLine.padding(.top, 14)
                        disclosure.padding(.top, 12)
                    }
                }
                .padding(.horizontal, 28)
                .padding(.top, 8)
            }
            .scrollBounceBehavior(.basedOnSize)
            if PlanConfig.sheetSellsPlans { footer } else { closedFooter }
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
            await plans.refresh()
            if let core = try? await store.coreHandle() {
                let status = await core.cloudStatus()
                signedIn = status.signedIn
                freeLine = PlanLogic.freeAllowanceLine(trialWordsLeft: status.signedIn ? status.trialWordsLeft : nil)
            }
        }
        .onChange(of: plans.plan) { plan in if plan.isPaid && plans.notice == nil { dismiss() } }
        .onDisappear { allowance.clearBlockedReason() }
    }

    // MARK: Pieces

    private var points: some View {
        VStack(spacing: 0) {
            ForEach(Array((PlanConfig.sheetSellsPlans ? PlanCopy.sheetPoints() : PlanLogic.closedPoints).enumerated()), id: \.offset) { index, text in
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

    private var rows: some View {
        VStack(spacing: 10) {
            ForEach(SkjaldTier.allCases, id: \.self) { tier in row(tier) }
        }
    }

    /// One plan, full width: name, hours a month, the store's price with VAT said. Stacked, never side by side.
    private func row(_ tier: SkjaldTier) -> some View {
        let on = tier == picked
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        return Button { picked = tier; SettingsHaptics.select() } label: {
            VStack(alignment: .leading, spacing: 4) {
                Text(tier.name)
                    .font(Theme.body(17, weight: .bold)).foregroundStyle(Theme.foreground)
                Text(PlanCopy.hoursLine(tier))
                    .font(Theme.body(15)).foregroundStyle(Theme.lede)
                Text(plans.prices[tier].map { PlanCopy.priceLine($0) } ?? PlanCopy.notForSale())
                    .font(Theme.body(15)).foregroundStyle(Theme.muted)
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(shape.fill(on ? Theme.pinkFill : Color.clear))
            .overlay(shape.strokeBorder(on ? Theme.pink : Theme.border, lineWidth: on ? 1 : 0.5))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(PlanCopy.rowSpoken(tier, price: plans.prices[tier]))
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
    }

    /// One pack of extra Cloud hours, for someone who has a plan (a consumable In-App Purchase, the store's own price).
    private func topup(price: String) -> some View {
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        return VStack(alignment: .leading, spacing: 10) {
            Text(PlanCopy.topupTitle())
                .font(Theme.body(17, weight: .bold)).foregroundStyle(Theme.foreground)
            Text(PlanCopy.topupLine(price: price))
                .font(Theme.body(15)).foregroundStyle(Theme.lede)
                .fixedSize(horizontal: false, vertical: true)
            Button { Task { await buyTopup() } } label: {
                Text(PlanCopy.topupBuy())
                    .font(Theme.body(16, weight: .semibold)).foregroundStyle(Color.black)
                    .frame(maxWidth: .infinity, minHeight: 48)
                    .background(Color.white)
                    .clipShape(Capsule())
            }
            .disabled(working || plans.busy)
            .opacity(working || plans.busy ? 0.5 : 1)
            .accessibilityLabel(PlanCopy.topupBuy() + ", " + price)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(shape.strokeBorder(Theme.border, lineWidth: 0.5))
    }

    /// The one line on how to cancel; its link opens the App Store's subscription settings.
    private var cancelLine: some View {
        Text((try? AttributedString(markdown: PlanCopy.cancelLine())) ?? AttributedString(PlanCopy.cancelLine()))
            .font(Theme.body(14)).lineSpacing(3).foregroundStyle(Theme.lede).tint(Theme.cyan)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// The auto-renewal disclosure App Review asks for on a subscription's screen (3.1.2), quiet and below the plans.
    private var disclosure: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(PlanCopy.disclosure(), id: \.self) { line in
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
            if let freeLine {
                Text(freeLine)
                    .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.muted)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 12)
            }
            Text(PlanCopy.continueLine(picked, price: price, signedIn: signedIn))
                .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.muted)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 12)
            HStack(spacing: 18) {
                Button { Task { await restore() } } label: { Text(PlanCopy.restore()) }
                    .disabled(working || plans.busy)
                Link(PlanCopy.terms(), destination: SettingsCopy.termsURL)
                Link(PlanCopy.privacy(), destination: SettingsCopy.privacyURL)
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
                Text(PlanCopy.close())
                    .font(Theme.body(16, weight: .semibold)).foregroundStyle(Color.black)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color.white)
            }
            .frame(height: 54)
            .clipShape(Capsule())
            HStack(spacing: 18) {
                Link(PlanCopy.terms(), destination: SettingsCopy.termsURL)
                Link(PlanCopy.privacy(), destination: SettingsCopy.privacyURL)
            }
            .font(Theme.body(13)).foregroundStyle(Theme.cyan)
            .frame(minHeight: 44)
            .padding(.top, 12)
        }
        .padding(.horizontal, 28)
        .padding(.top, 12)
        .padding(.bottom, 8)
    }

    /// Apple's own button while signed out (it keeps Apple's mark and label), a plain white one once signed in.
    @ViewBuilder private var continueButton: some View {
        if signedIn || failedAfterSignIn {
            Button { Task { await buy(credential: nil) } } label: {
                Text(PlanCopy.subscribeTitle(failed: failedAfterSignIn))
                    .font(Theme.body(16, weight: .semibold)).foregroundStyle(Color.black)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color.white)
            }
            .accessibilityLabel(PlanCopy.continueLine(picked, price: price, signedIn: true))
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
            .accessibilityLabel(PlanCopy.continueLine(picked, price: price, signedIn: false))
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

    private func buyTopup() async {
        guard let core = try? await store.coreHandle() else { return }
        working = true; note = nil
        defer { working = false }
        await plans.buyTopup(core: core)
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
