import SwiftUI
import UIKit

/// Push for Skjald Cloud: when a cloud job finishes, the service sends one APNs alert ("Your meeting is
/// ready", no meeting text; `cloud/docs/contract-v3.md`). This gets the device a token, gives it to the
/// core, and keeps the push and the background poll (`CloudBackgroundPoll`) from announcing the same job
/// twice. The poll stays as the fallback for when no push arrives.
///
/// Needs the Push Notifications capability on the App ID, the `aps-environment` entitlement
/// (`project.yml`) and a paid team: a free Personal Team cannot provision it.

/// The token iOS handed out, kept across launches, for the core to give the service after a sign-in.
final class ApnsTokenProvider: CloudPushTokenProvider, @unchecked Sendable {
    static let shared = ApnsTokenProvider()
    private static let key = "skjald.apns.token"

    func currentToken() -> [String] {
        guard let token = UserDefaults.standard.string(forKey: Self.key), !token.isEmpty else { return [] }
        return [token, PushLogic.environment(profile: Self.embeddedProfile())]
    }

    func store(_ token: String) {
        UserDefaults.standard.set(token, forKey: Self.key)
    }

    /// `embedded.mobileprovision` as text, nil for store builds (see `PushLogic.environment`).
    private static func embeddedProfile() -> String? {
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
            let data = try? Data(contentsOf: url)
        else { return nil }
        // The property list sits unencrypted inside the signed blob; Latin-1 reads any byte.
        return String(data: data, encoding: .isoLatin1)
    }
}

enum PushRegistration {
    /// Posted each time iOS hands the app its token, so the core can send it to the service when the
    /// person is already signed in (the core only sends the token it has at the moment of sign-in).
    static let tokenArrived = Notification.Name("skjald.apns.token.arrived")

    /// Once, from `App.init`: the core asks this provider whenever it signs in.
    static func install() {
        cloudSetPushTokenProvider(provider: ApnsTokenProvider.shared)
    }

    /// From the app delegate after launch. iOS answers a moment later with a token or an error; this
    /// needs no notification permission (that only decides whether the alert is shown).
    @MainActor static func registerWithSystem() {
        UIApplication.shared.registerForRemoteNotifications()
    }

    static func didRegister(deviceToken: Data) {
        ApnsTokenProvider.shared.store(PushLogic.hex(deviceToken))
        NotificationCenter.default.post(name: tokenArrived, object: nil)
    }

    static func didFail(_ error: Error) {
        // Normal in the Simulator and on a build without the entitlement; the poll still works.
        NSLog("[skjald-push] could not register for remote notifications: \(error.localizedDescription)")
    }

    /// A push arrived. It already shows its own alert, so the poll must not post a second one.
    static func didReceive(userInfo: [AnyHashable: Any]) {
        if let jobId = PushLogic.jobId(in: userInfo) { CloudBackgroundPoll.markNotified(jobId) }
    }
}

extension View {
    /// Sends the token to the service when iOS gives it to the app after sign-in. Apply once, inside the
    /// environment that carries `TimelineStore`.
    func pushTokenHost() -> some View { modifier(PushTokenHostModifier()) }
}

private struct PushTokenHostModifier: ViewModifier {
    @EnvironmentObject private var store: TimelineStore

    func body(content: Content) -> some View {
        content.onReceive(NotificationCenter.default.publisher(for: PushRegistration.tokenArrived)) { _ in
            Task {
                if let core = try? await store.sharedCore() { await core.cloudRegisterPushToken() }
            }
        }
    }
}
