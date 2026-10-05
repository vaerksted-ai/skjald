import Foundation

/// The pure rules of the email sign-in (frontend/src/lib/cloudState.ts: `classifyAuthError`, `AUTH_ERROR_COPY`,
/// `looksLikeEmail`, `sanitizeCode`): no UI and no core, so `scripts/test-email-sign-in.sh` runs them on the Mac.
///
/// No password: the service sends a 6-digit code to the address and the person types it back. Errors are
/// said in words and never clear what was typed.
enum EmailSignInLogic {
    enum Step: Equatable { case email, code }

    enum Problem: Equatable {
        case wrongCode, tooManyAttempts, rateLimited, offline, badEmail, other

        var copy: String {
            switch self {
            case .wrongCode: return "That code is not right, or it has expired. Check it, or ask for a new one."
            case .tooManyAttempts: return "Too many wrong codes. Ask for a new code."
            case .rateLimited: return "Too many tries. Wait a minute, then try again."
            case .offline: return "No connection to Skjald Cloud. Try again when you are online."
            case .badEmail: return "That does not look like an email address."
            case .other: return "Could not sign in. Try again."
            }
        }
    }

    static let codeLength = 6

    /// A plain check before a code is sent: one "@", something either side, a dot in the domain.
    static func looksLikeEmail(_ value: String) -> Bool {
        value.trimmingCharacters(in: .whitespacesAndNewlines).range(of: #"^[^\s@]+@[^\s@]+\.[^\s@]+$"#, options: .regularExpression) != nil
    }

    /// Only digits, at most six: what the code field keeps while typing or pasting.
    static func sanitizeCode(_ value: String) -> String {
        String(value.filter { $0.isASCII && $0.isNumber }.prefix(codeLength))
    }

    /// Which sign-in failure a message from the core is. The core's wording is not pinned, so it matches phrases,
    /// in this order: the first that fits wins.
    static func classify(_ message: String?) -> Problem {
        let text = (message ?? "").lowercased()
        if text.isEmpty { return .other }
        func matches(_ pattern: String) -> Bool { text.range(of: pattern, options: .regularExpression) != nil }
        if matches(#"too many (wrong )?(attempts|tries)|no attempts left|locked"#) { return .tooManyAttempts }
        if matches(#"rate.?limit|too many (requests|codes|emails)|429|wait a (minute|moment)|asked us to wait"#) { return .rateLimited }
        if matches(#"invalid email|not a valid email|valid email address|email.*(invalid|malformed)"#) { return .badEmail }
        if matches(#"wrong|incorrect|invalid|expired|not right|401"#) { return .wrongCode }
        if matches(#"offline|no internet|network|connection|could not reach|unreachable|timed? ?out|dns|failed to connect"#) { return .offline }
        return .other
    }

    /// Whether "Send code" may be pressed.
    static func canSend(email: String, busy: Bool) -> Bool {
        !busy && !email.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Whether "Sign in" may be pressed.
    static func canVerify(code: String, busy: Bool) -> Bool {
        !busy && code.count == codeLength
    }

    static func codeSentLine(to email: String) -> String {
        "We sent a 6-digit code to \(email.trimmingCharacters(in: .whitespacesAndNewlines)). It works for 10 minutes."
    }
}
