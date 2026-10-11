import AuthenticationServices
import SwiftUI

/// Skjald Cloud, for internal testing: where the service is, whether this phone is connected to it, and whether
/// recordings are processed on the Device or in the Cloud. The service address and the beta key are typed here
/// (never stored in the code); sign-in with Apple, plans and purchases are a later step.
///
/// Nothing leaves the phone unless "Process on" is Cloud *and* the phone is connected: the core resolves a
/// stored Cloud back to Device while there is no connection, and this page says so.
struct CloudPage: View {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var plans = PlanModel.shared

    @State private var status: CloudAccountStatus?
    @State private var processOn: CloudProcessOn?
    @State private var serviceURL = ""
    @State private var key = ""
    @State private var busy = false
    @State private var message: String?
    /// The nonce of the sign-in sheet that is open: Apple holds its hash, the service gets this.
    @State private var rawNonce = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            statusBlock
            if status?.signedIn != true { appleBlock }
            if status?.signedIn != true { EmailSignInBlock(serviceURL: serviceURL) { signedIn in status = signedIn; Task { await load() } } }
            #if DEBUG
            serviceBlock
            #endif
            processOnBlock
            Text("With Cloud, the audio is uploaded to the Skjald Cloud service, transcribed and written up there, and deleted when transcription ends. Results expire after 24 hours. With Device, nothing leaves the phone.")
                .font(Theme.body(13))
                .foregroundStyle(Theme.dim)
            if let message {
                Text(message)
                    .font(Theme.body(14))
                    .foregroundStyle(Theme.pink)
                    .accessibilityAddTraits(.updatesFrequently)
            }
        }
        .padding(.horizontal, 28)
        .padding(.bottom, 40)
        .frame(maxWidth: .infinity, alignment: .leading)
        .task { await load() }
    }

    // MARK: Blocks

    private var statusBlock: some View {
        VStack(alignment: .leading, spacing: 6) {
            label("Status")
            Text(statusLine)
                .font(Theme.body(17, weight: .semibold))
                .foregroundStyle(Theme.foreground)
            if let detail = statusDetail {
                Text(detail).font(Theme.mono(12)).foregroundStyle(Theme.dim)
            }
        }
    }

    /// Sign in with Apple: the person's account, with a plan and limits. The beta key below stays for internal testing.
    private var appleBlock: some View {
        VStack(alignment: .leading, spacing: 10) {
            label("Account")
            SignInWithAppleButton(.signIn) { request in
                let raw = AppleSignIn.makeRawNonce()
                rawNonce = raw
                request.requestedScopes = [.email]
                request.nonce = AppleSignIn.sha256Hex(raw)
            } onCompletion: { result in
                Task { await signInWithApple(result) }
            }
            .signInWithAppleButtonStyle(.white)
            .frame(height: 50)
            .clipShape(Capsule())
            .disabled(busy)
            .opacity(busy ? 0.5 : 1)
        }
    }

    private var serviceBlock: some View {
        VStack(alignment: .leading, spacing: 10) {
            label("Service")
            field("https://… address of the service", text: $serviceURL, secure: false)
            field("Beta key", text: $key, secure: true)
            HStack(spacing: 12) {
                Button { Task { await connect() } } label: {
                    Text("Connect")
                        .font(Theme.body(15, weight: .semibold))
                        .foregroundStyle(Color.white)
                        .padding(.horizontal, 22).frame(height: 44)
                        .background(Capsule().fill(Theme.sunset))
                }
                .disabled(busy || serviceURL.trimmingCharacters(in: .whitespaces).isEmpty || key.isEmpty)
                .opacity(busy || key.isEmpty ? 0.5 : 1)
                if status?.signedIn == true {
                    Button { Task { await disconnect() } } label: {
                        Text("Disconnect")
                            .font(Theme.body(15, weight: .semibold))
                            .foregroundStyle(Theme.foreground)
                            .padding(.horizontal, 18).frame(height: 44)
                            .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                    }
                    .disabled(busy)
                }
            }
        }
    }

    private var processOnBlock: some View {
        VStack(alignment: .leading, spacing: 8) {
            label("Process on")
            Picker("Process on", selection: Binding(
                get: { processOn?.chosen == "cloud" ? "cloud" : "device" },
                set: { mode in Task { await setProcessOn(mode) } }
            )) {
                Text("Device").tag("device")
                Text("Cloud").tag("cloud")
            }
            .pickerStyle(.segmented)
            .disabled(busy)
            if let processOn, processOn.chosen == "cloud", processOn.effective != "cloud" {
                Text("Cloud is chosen, but this phone is not connected, so recordings are still processed on the device.")
                    .font(Theme.body(13)).foregroundStyle(Theme.pink)
            }
        }
    }

    // MARK: Pieces

    private func label(_ text: String) -> some View {
        Text(text.uppercased())
            .font(Theme.mono(12)).tracking(1.68)
            .foregroundStyle(Theme.dim)
    }

    @ViewBuilder
    private func field(_ placeholder: String, text: Binding<String>, secure: Bool) -> some View {
        Group {
            if secure {
                SecureField(placeholder, text: text)
            } else {
                TextField(placeholder, text: text)
                    .keyboardType(.URL)
            }
        }
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        .font(Theme.body(16))
        .foregroundStyle(Theme.foreground)
        .padding(.horizontal, 16)
        .frame(height: 50)
        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Theme.glass))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.border, lineWidth: 0.5))
    }

    private var statusLine: String {
        guard let status else { return "Checking…" }
        if status.signedIn { return "Connected" + (status.tierName.map { " · \($0)" } ?? "") }
        return "Not connected"
    }

    private var statusDetail: String? {
        guard let status else { return nil }
        if status.signedIn {
            var parts: [String] = []
            if status.usageLimitWords > 0 {
                parts.append("\(Int(status.usageWords)) of \(Int(status.usageLimitWords)) words used")
            } else if let left = status.trialWordsLeft, left > 0 {
                parts.append("\(Int(left)) free words left")
            }
            if status.stale { parts.append("status may be out of date") }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        }
        return status.error
    }

    // MARK: Actions

    private func load() async {
        do {
            let core = try await store.coreHandle()
            status = await core.cloudStatus()
            processOn = await core.cloudProcessOn()
        } catch {
            message = String(describing: error)
        }
    }

    private func connect() async {
        busy = true; message = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            status = try await core.cloudConnect(url: serviceURL.trimmingCharacters(in: .whitespaces), token: key)
            key = ""
            processOn = await core.cloudProcessOn()
        } catch {
            message = Self.plain(error)
        }
    }

    private func signInWithApple(_ result: Result<ASAuthorization, Error>) async {
        let nonce = rawNonce
        rawNonce = ""
        switch AppleSignIn.credential(from: result, rawNonce: nonce) {
        case .failure(.canceled):
            return
        case .failure(.message(let text)):
            diagNote(category: "cloud", message: "Sign in with Apple failed: \(text)")
            message = text
        case .success(let credential):
            busy = true; message = nil
            defer { busy = false }
            do {
                let core = try await store.coreHandle()
                // A changed address signs out (a token belongs to the service that issued it), so only set it when it differs.
                let address = serviceURL.trimmingCharacters(in: .whitespaces)
                if !address.isEmpty { _ = try await core.cloudSetServiceUrl(url: address) }
                status = try await core.cloudSignInApple(
                    identityToken: credential.identityToken,
                    rawNonce: credential.rawNonce,
                    authorizationCode: credential.authorizationCode
                )
                processOn = await core.cloudProcessOn()
            } catch {
                diagNote(category: "cloud", message: "Sign in with Apple was refused by the service: \(Self.plain(error))")
                message = Self.plain(error)
            }
        }
    }

    private func disconnect() async {
        busy = true; message = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            try await core.cloudDisconnect()
            status = await core.cloudStatus()
            processOn = await core.cloudProcessOn()
        } catch {
            message = Self.plain(error)
        }
    }

    /// Cloud is for paid plans. A person signed in with an account (an email) and no plan, neither on the
    /// service nor in StoreKit, gets the paywall instead of Cloud. A beta-key connection has no account and is
    /// left alone: the service decides for it.
    private var needsPlan: Bool {
        guard let status, status.signedIn, status.email != nil else { return false }
        return status.tierName == nil && !plans.plan.isPaid
    }

    private func setProcessOn(_ mode: String) async {
        if mode == "cloud", needsPlan {
            router.presentedSheet = .paywall
            return
        }
        busy = true; message = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            processOn = try await core.cloudSetProcessOn(mode: mode)
            // The watch words and routes its recordings by it.
            await WatchConnection.shared.pushContext()
        } catch {
            message = Self.plain(error)
            if let core = try? await store.coreHandle() { processOn = await core.cloudProcessOn() }
        }
    }

    private static func plain(_ error: Error) -> String {
        if case SkjaldError.Failed(let message) = error { return message }
        return String(describing: error)
    }
}
