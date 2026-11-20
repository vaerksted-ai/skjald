import AuthenticationServices
import SwiftUI

/// The first thing in Settings on the phone: who this phone is signed in as, or how to sign in.
///
/// Skjald works without an account: recording, transcribing and writing up all run on the phone. An account is only
/// for Skjald Cloud, and the card says so in one sentence. Signed out it offers the two ways in, Apple and an emailed
/// code (a new address creates the account, there is no separate "create account" step). Signed in it is one row
/// with the address and the plan, which opens the Account page.
struct AccountCard: View {
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var model = SettingsModel.shared
    @ObservedObject private var plans = PlanModel.shared

    var body: some View {
        if SettingsFlags.skjaldCloud {
            VStack(alignment: .leading, spacing: 0) {
                SettingsEyebrow(text: SettingsCopy.sectionAccount, color: Theme.dim)
                if let account = model.account, account.signedIn {
                    SettingsCard {
                        ValueRow(title: account.title, value: account.planName(storeKitPlan: plans.plan.name)) {
                            router.push(.settingsPage(SettingsPageKey.cloud.rawValue))
                        }
                    }
                } else if model.account != nil {
                    signedOut
                } else {
                    // Not read yet: keep the space, say nothing wrong.
                    Color.clear.frame(height: 1)
                }
            }
            .padding(.bottom, 4)
            .task { await model.loadSummary() }
            .onReceive(NotificationCenter.default.publisher(for: .skjaldCloudAccountChanged)) { _ in
                Task { await model.loadSummary() }
            }
        }
    }

    private var signedOut: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("You don\u{2019}t need an account to use Skjald. Recording and write-ups work on this \(SettingsCopy.deviceWord). Sign in or create an account only to use Skjald Cloud.")
                .font(Theme.body(14)).lineSpacing(3).foregroundStyle(Theme.muted)
                .fixedSize(horizontal: false, vertical: true)
            Button { router.push(.settingsPage(SettingsPageKey.signIn.rawValue)) } label: {
                Text("Sign in or create account")
                    .font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.onSunset)
                    .frame(maxWidth: .infinity).frame(minHeight: 48)
                    .background(Capsule().fill(Theme.sunset))
            }
            .settingsPress()
        }
        .padding(.top, 10)
        .padding(.bottom, 6)
    }
}

/// Sign in or create an account: Continue with Apple, or an emailed 6-digit code. Both create the account the first
/// time. Nothing here sells a plan: that is the plan sheet, reached from the Account page once signed in.
struct AccountSignInPage: View {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @Environment(\.dismiss) private var dismiss

    @State private var rawNonce = ""
    @State private var note: String?
    @State private var working = false

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("Sign in or create an account to use Skjald Cloud. New here? The first time you sign in creates your account. There is no password.")
                .font(Theme.body(14.5)).lineSpacing(3).foregroundStyle(Theme.lede)
                .fixedSize(horizontal: false, vertical: true)

            SignInWithAppleButton(.continue) { request in
                let raw = AppleSignIn.makeRawNonce()
                rawNonce = raw
                request.requestedScopes = [.email]
                request.nonce = AppleSignIn.sha256Hex(raw)
            } onCompletion: { result in
                Task { await signedWithApple(result) }
            }
            .signInWithAppleButtonStyle(.white)
            .frame(height: 50)
            .clipShape(Capsule())
            .disabled(working)
            .accessibilityLabel("Continue with Apple")

            HStack(spacing: 12) {
                SettingsRule()
                Text("OR").font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                SettingsRule()
            }

            EmailSignInBlock(serviceURL: "") { status in
                finish(signedIn: status.signedIn)
            }

            if let note {
                Text(note)
                    .font(Theme.body(14)).foregroundStyle(Theme.pink)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.updatesFrequently)
            }

            Text("Your meetings stay on this \(SettingsCopy.deviceWord) unless you choose Skjald Cloud for them.")
                .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.dim)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 18) {
                Link("Terms", destination: SettingsCopy.termsURL)
                Link("Privacy", destination: SettingsCopy.privacyURL)
            }
            .font(Theme.body(13)).foregroundStyle(Theme.cyan)
        }
        .padding(.bottom, 40)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func signedWithApple(_ result: Result<ASAuthorization, Error>) async {
        let nonce = rawNonce
        rawNonce = ""
        switch AppleSignIn.credential(from: result, rawNonce: nonce) {
        case .failure(.canceled):
            return
        case .failure(.message(let text)):
            diagNote(category: "cloud", message: "Sign in with Apple failed: \(text)")
            note = text
        case .success(let credential):
            working = true; note = nil
            defer { working = false }
            do {
                let core = try await store.coreHandle()
                let status = try await core.cloudSignInApple(
                    identityToken: credential.identityToken,
                    rawNonce: credential.rawNonce,
                    authorizationCode: credential.authorizationCode)
                if status.signedIn { await PlanModel.shared.registerHeldPlan(core: core) }
                finish(signedIn: status.signedIn)
            } catch {
                diagNote(category: "cloud", message: "Sign in with Apple was refused by the service: \(error)")
                note = Self.plain(error)
            }
        }
    }

    /// Signed in: tell the app (takes waiting for Cloud are tried again, the list reloads) and go back.
    private func finish(signedIn: Bool) {
        NotificationCenter.default.post(name: .skjaldCloudAccountChanged, object: nil)
        Task { await WatchConnection.shared.pushContext() }
        if signedIn { dismiss() }
    }

    private static func plain(_ error: Error) -> String {
        if case SkjaldError.Failed(let message) = error { return message }
        return String(describing: error)
    }
}
