import CryptoKit
import Foundation

// The pure parts of "Connect with Maskin" (no UIKit, no Rust, no network), so they run on the Mac:
// skjald-ios/scripts/test-maskin-connect.sh. The flow they serve is in docs/MASKIN_ONE_CLICK_CONNECT.md:
// the app opens Maskin's sign-in in a web sheet, Maskin creates the webhook and its signing secret in the
// workspace the person picks and sends the app back with a one-time code, and the app trades that code
// for the URL and secret. Nobody types or sees either.
enum MaskinConnectRules {
    static let callbackScheme = "skjald"
    /// Where Maskin sends the person back to. Has to match what Maskin allows.
    static let redirectURI = "skjald://connect/maskin"
    static let defaultBase = URL(string: "https://maskin.io")!

    /// URL-safe base64 without padding (RFC 4648 section 5), as PKCE wants.
    static func base64URL(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    /// A random token for `state` and the PKCE verifier. 32 bytes is 43 characters, inside RFC 7636's 43 to 128.
    static func randomToken(bytes: Int = 32) -> String {
        var generator = SystemRandomNumberGenerator()
        let data = Data((0..<bytes).map { _ in UInt8.random(in: .min ... .max, using: &generator) })
        return base64URL(data)
    }

    /// PKCE S256: base64url(SHA-256(verifier)).
    static func challenge(forVerifier verifier: String) -> String {
        base64URL(Data(SHA256.hash(data: Data(verifier.utf8))))
    }

    /// The sign-in page the web sheet opens.
    static func authorizeURL(base: URL, state: String, challenge: String) -> URL? {
        guard var parts = URLComponents(url: base, resolvingAgainstBaseURL: false) else { return nil }
        parts.path = "/connect/skjald"
        parts.queryItems = [
            URLQueryItem(name: "state", value: state),
            URLQueryItem(name: "code_challenge", value: challenge),
            URLQueryItem(name: "code_challenge_method", value: "S256"),
            URLQueryItem(name: "redirect_uri", value: redirectURI),
        ]
        return parts.url
    }

    /// Where the code is traded for the URL and secret.
    static func exchangeURL(base: URL) -> URL? {
        URL(string: "/api/integrations/skjald/exchange", relativeTo: base)?.absoluteURL
    }

    enum CallbackError: Error, Equatable {
        /// The person said no on Maskin's page, or closed it there.
        case declined
        case notOurRedirect
        case stateMismatch
        case missingCode
    }

    /// The one-time code in `skjald://connect/maskin?code=...&state=...`, after checking that this is our
    /// redirect and that `state` is the one this attempt started with (a stray or forged callback is not accepted).
    static func code(fromCallback url: URL, expectedState: String) throws -> String {
        guard url.scheme == callbackScheme, url.host == "connect", url.path == "/maskin" else { throw CallbackError.notOurRedirect }
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        func value(_ name: String) -> String? { items.first { $0.name == name }?.value }
        guard value("state") == expectedState else { throw CallbackError.stateMismatch }
        if value("error") != nil { throw CallbackError.declined }
        guard let code = value("code"), !code.isEmpty else { throw CallbackError.missingCode }
        return code
    }

    static func exchangeBody(code: String, verifier: String) -> Data {
        (try? JSONSerialization.data(withJSONObject: ["code": code, "code_verifier": verifier])) ?? Data()
    }

    /// What Maskin hands back for the code.
    struct Exchanged: Decodable, Equatable {
        let webhookUrl: String
        let secret: String
        let workspaceName: String?

        enum CodingKeys: String, CodingKey {
            case webhookUrl = "webhook_url"
            case secret
            case workspaceName = "workspace_name"
        }
    }

    /// The URL Maskin sent is one the app will deliver to: https, on Maskin's own host (or a subdomain of it).
    static func isAcceptableWebhook(_ urlString: String, base: URL) -> Bool {
        guard let url = URL(string: urlString), url.scheme == "https", let host = url.host?.lowercased(),
              let baseHost = base.host?.lowercased()
        else { return false }
        return host == baseHost || host.hasSuffix("." + baseHost)
    }

    /// Which saved destinations a newly saved one replaces: the ones that send to the same address. Maskin keeps one
    /// integration per workspace and gives it a new signing secret every time the person connects again, so the
    /// older destination for that address would only ever answer 401. Compared as saved (surrounding spaces and a
    /// trailing slash ignored), never the one just saved.
    static func supersededIds(existing: [(id: String, url: String)], newId: String, newURL: String) -> [String] {
        func key(_ s: String) -> String {
            var t = s.trimmingCharacters(in: .whitespacesAndNewlines)
            while t.hasSuffix("/") { t.removeLast() }
            return t
        }
        let target = key(newURL)
        return existing.filter { $0.id != newId && key($0.url) == target }.map { $0.id }
    }

    /// A sentence for what went wrong, from the HTTP status (and Maskin's own message when it sent one).
    static func exchangeFailure(status: Int, message: String?) -> String {
        switch status {
        case 400, 404, 410: return "The connection link expired. Try again."
        case 429: return "Too many tries. Wait a minute and try again."
        default:
            if let message, !message.isEmpty { return "Maskin said: \(message)" }
            return "Maskin could not finish connecting (\(status)). Try again."
        }
    }

    static func message(for error: CallbackError) -> String? {
        switch error {
        case .declined: return nil  // the person chose not to; nothing to say
        case .notOurRedirect, .stateMismatch: return "The sign-in did not come back the way it should. Try again."
        case .missingCode: return "Maskin did not send a connection code. Try again."
        }
    }
}
