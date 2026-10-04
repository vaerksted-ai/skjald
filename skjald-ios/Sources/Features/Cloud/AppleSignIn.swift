import AuthenticationServices
import CryptoKit
import Foundation
import Security

/// What the native Sign in with Apple sheet gave us, ready for `cloudSignInApple`.
struct AppleCredential {
    let identityToken: String
    let rawNonce: String
    /// Apple's single-use code. The service swaps it for a refresh token so deleting the account can revoke the grant.
    let authorizationCode: String?
}

/// Sign in with Apple needs a nonce: Apple's token carries its SHA-256, the service checks it against the raw
/// value we send, so a token cannot be replayed from another session.
enum AppleSignIn {
    static func makeRawNonce() -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        let status = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        // Never fall back to something guessable: a failure here is a sign-in that cannot start.
        precondition(status == errSecSuccess, "no secure random bytes")
        return bytes.map { String(format: "%02x", $0) }.joined()
    }

    static func sha256Hex(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// Turns the sheet's result into a credential, or the sentence to show.
    static func credential(from result: Result<ASAuthorization, Error>, rawNonce: String) -> Result<AppleCredential, AppleSignInFailure> {
        switch result {
        case .failure(let error):
            if let auth = error as? ASAuthorizationError, auth.code == .canceled { return .failure(.canceled) }
            return .failure(.message(Self.words(for: error)))
        case .success(let authorization):
            guard let apple = authorization.credential as? ASAuthorizationAppleIDCredential,
                  let tokenData = apple.identityToken,
                  let token = String(data: tokenData, encoding: .utf8) else {
                return .failure(.message("Apple did not return a sign-in token. Try again."))
            }
            let code = apple.authorizationCode.flatMap { String(data: $0, encoding: .utf8) }
            return .success(AppleCredential(identityToken: token, rawNonce: rawNonce, authorizationCode: code))
        }
    }

    private static func words(for error: Error) -> String {
        if let auth = error as? ASAuthorizationError {
            switch auth.code {
            case .notHandled, .failed, .invalidResponse:
                return "Apple could not sign you in. Check that you are signed in to iCloud on this device and try again."
            case .notInteractive:
                return "Apple could not show the sign-in sheet right now."
            default: break
            }
        }
        // Error 1000 is what a build without the capability gets from the sheet.
        if (error as NSError).code == 1000 {
            return "Sign in with Apple is not available in this build."
        }
        return "Sign in with Apple failed. Try again."
    }
}

enum AppleSignInFailure: Error {
    case canceled
    case message(String)
}
