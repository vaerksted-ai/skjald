import AuthenticationServices
import UIKit

/// The browser sheet for Google and Outlook sign-in. A port of the Tauri app's web-auth plugin
/// (`plugins/tauri-plugin-web-auth`, `WebAuthPlugin.authenticate`): an `ASWebAuthenticationSession`,
/// which keeps the sign-in in a modal sheet inside the app's own process (a loopback listener would
/// not survive the app being backgrounded) and hands back the redirect URL.
@MainActor
final class CalendarWebAuth: NSObject, ASWebAuthenticationPresentationContextProviding {
    /// The person closed the sheet. Not an error worth a message.
    struct Cancelled: Error {}

    /// Held while the sheet is up: an `ASWebAuthenticationSession` that is deallocated mid-flow is
    /// silently cancelled and never calls its completion handler.
    private var session: ASWebAuthenticationSession?

    /// Shows `url`; returns the redirect URL (on `callbackScheme`) the provider sends the browser to.
    func authenticate(url: URL, callbackScheme: String) async throws -> URL {
        try await withCheckedThrowingContinuation { continuation in
            let session = ASWebAuthenticationSession(url: url, callbackURLScheme: callbackScheme) { [weak self] callbackURL, error in
                Task { @MainActor in self?.session = nil }
                if let error {
                    if (error as? ASWebAuthenticationSessionError)?.code == .canceledLogin {
                        continuation.resume(throwing: Cancelled())
                    } else {
                        continuation.resume(throwing: error)
                    }
                    return
                }
                guard let callbackURL else {
                    continuation.resume(throwing: CalendarSignInError.noCallback)
                    return
                }
                continuation.resume(returning: callbackURL)
            }
            session.presentationContextProvider = self
            // Reuse a signed-in Safari session when there is one, rather than asking for a login each time.
            session.prefersEphemeralWebBrowserSession = false
            self.session = session
            if !session.start() {
                self.session = nil
                continuation.resume(throwing: CalendarSignInError.couldNotStart)
            }
        }
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let window = scenes.flatMap(\.windows).first(where: \.isKeyWindow) ?? scenes.flatMap(\.windows).first
        return window ?? ASPresentationAnchor()
    }
}

enum CalendarSignInError: LocalizedError {
    case noCallback
    case couldNotStart

    var errorDescription: String? {
        switch self {
        case .noCallback: return "Sign-in finished without a callback URL"
        case .couldNotStart: return "Could not open the sign-in page"
        }
    }
}
