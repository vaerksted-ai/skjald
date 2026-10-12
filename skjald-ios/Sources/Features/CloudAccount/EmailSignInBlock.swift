import SwiftUI

/// "Email me a code": the address, "Check your email", the 6-digit code, signed in. No password. Works on any
/// device and on a free Personal Team, where Sign in with Apple is not available (the web app's `CloudSignInRows`).
///
/// Self-contained: it takes the service address the page shows (set first when it is filled in, as the Apple
/// sign-in does) and reports the account status back. Failures are said in words and never clear what was typed.
struct EmailSignInBlock: View {
    @EnvironmentObject private var store: TimelineStore

    /// The service address typed on the page; empty means the app's own.
    let serviceURL: String
    let onSignedIn: (CloudAccountStatus) -> Void

    @State private var step: EmailSignInLogic.Step = .email
    @State private var email = ""
    @State private var code = ""
    @State private var busy = false
    @State private var problem: EmailSignInLogic.Problem?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            label(step == .email ? "Email me a code" : "Check your email")
            switch step {
            case .email: emailStep
            case .code: codeStep
            }
            if let problem {
                Text(problem.copy)
                    .font(Theme.body(14))
                    .foregroundStyle(Theme.pink)
                    .accessibilityAddTraits(.updatesFrequently)
            }
        }
    }

    // MARK: Steps

    private var emailStep: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("you@example.com", text: $email)
                .keyboardType(.emailAddress)
                .textContentType(.emailAddress)
                .submitLabel(.send)
                .onSubmit { Task { await sendCode() } }
                .inputField()
                .accessibilityLabel("Email address")
            Text("No password. We send a 6-digit code to this address.")
                .font(Theme.body(13)).foregroundStyle(Theme.dim)
            primaryButton(busy ? "Sending…" : "Send code", enabled: EmailSignInLogic.canSend(email: email, busy: busy)) {
                Task { await sendCode() }
            }
        }
    }

    private var codeStep: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(EmailSignInLogic.codeSentLine(to: email))
                .font(Theme.body(13)).foregroundStyle(Theme.dim)
            TextField("123456", text: Binding(get: { code }, set: { code = EmailSignInLogic.sanitizeCode($0) }))
                .keyboardType(.numberPad)
                .textContentType(.oneTimeCode)   // iOS offers the code from Mail
                .font(Theme.mono(20))
                .inputField()
                .accessibilityLabel("6-digit code")
            AdaptiveStack(spacing: 12) {
                primaryButton(busy ? "Checking…" : "Sign in", enabled: EmailSignInLogic.canVerify(code: code, busy: busy)) {
                    Task { await verify() }
                }
                Button {
                    step = .email
                    problem = nil
                } label: {
                    Text("Start over")
                        .font(Theme.body(15, weight: .semibold))
                        .foregroundStyle(Theme.foreground)
                        .padding(.horizontal, 18).frame(minHeight: 44)
                        .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                }
                .disabled(busy)
            }
        }
    }

    // MARK: Actions

    private func sendCode() async {
        guard EmailSignInLogic.canSend(email: email, busy: busy) else { return }
        guard EmailSignInLogic.looksLikeEmail(email) else {
            problem = .badEmail
            return
        }
        busy = true; problem = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            // A changed address signs out (a token belongs to the service that issued it), so set it only when filled in.
            let address = serviceURL.trimmingCharacters(in: .whitespaces)
            if !address.isEmpty { _ = try await core.cloudSetServiceUrl(url: address) }
            try await core.cloudEmailStart(email: email.trimmingCharacters(in: .whitespacesAndNewlines))
            code = ""
            step = .code
        } catch {
            problem = EmailSignInLogic.classify(Self.message(error))
        }
    }

    private func verify() async {
        guard EmailSignInLogic.canVerify(code: code, busy: busy) else { return }
        busy = true; problem = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            let status = try await core.cloudEmailVerify(email: email.trimmingCharacters(in: .whitespacesAndNewlines), code: code)
            onSignedIn(status)
        } catch {
            problem = EmailSignInLogic.classify(Self.message(error))
        }
    }

    private static func message(_ error: Error) -> String {
        if case SkjaldError.Failed(let message) = error { return message }
        return String(describing: error)
    }

    // MARK: Pieces

    private func label(_ text: String) -> some View {
        Text(text.uppercased())
            .font(Theme.mono(12)).tracking(1.68)
            .foregroundStyle(Theme.dim)
    }

    private func primaryButton(_ title: String, enabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(15, weight: .semibold))
                .foregroundStyle(Color.white)
                .padding(.horizontal, 22).frame(minHeight: 44)
                .background(Capsule().fill(Theme.sunset))
        }
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.5)
    }
}

private extension View {
    /// The Cloud page's text field look.
    func inputField() -> some View {
        self
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .font(Theme.body(16))
            .foregroundStyle(Theme.foreground)
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
            .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Theme.glass))
            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.border, lineWidth: 0.5))
    }
}
