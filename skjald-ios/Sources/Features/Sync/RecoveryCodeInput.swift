import CryptoKit
import Foundation

/// What the person sees while typing a recovery code (docs/SYNC_CRYPTO.md section 4), so a typo is named at once.
///
/// This mirrors `RecoveryCode::parse` in skjald-core (alphabet, `O`/`I`/`L` read as `0`/`1`/`1`, 32 characters, 2 zero
/// padding bits, a checksum of 6 characters). The core checks again before any slow work and is the authority: this
/// only gives live feedback. `scripts/test-sync-rules.sh` pins it with the core's known-answer code.
enum RecoveryCodeInput {
    static let alphabet = Array("0123456789ABCDEFGHJKMNPQRSTVWXYZ")
    static let totalCharacters = 32
    static let dataCharacters = 26
    private static let domain = Data("skjald/recovery-check/v1".utf8) + Data([0])

    enum Feedback: Equatable {
        case empty
        /// Still typing: how many of the 32 characters are in.
        case incomplete(have: Int)
        /// A character the code cannot contain (1-based position among the characters typed).
        case badCharacter(position: Int)
        case tooLong
        /// All 32 characters, and they do not check out: a typo somewhere.
        case checksum
        case valid
    }

    /// Upper case, `O`/`I`/`L` read as the digits they stand for, spaces and hyphens dropped.
    static func normalized(_ text: String) -> String {
        var out = ""
        for ch in text where ch != "-" && !ch.isWhitespace {
            let up = ch.uppercased()
            out += up == "O" ? "0" : (up == "I" || up == "L") ? "1" : up
        }
        return out
    }

    /// "ABCD-EFGH-..." for display while typing.
    static func grouped(_ text: String) -> String {
        let chars = Array(normalized(text))
        return stride(from: 0, to: chars.count, by: 4).map { String(chars[$0..<min($0 + 4, chars.count)]) }.joined(separator: "-")
    }

    static func feedback(_ text: String) -> Feedback {
        let chars = Array(normalized(text))
        if chars.isEmpty { return .empty }
        var values: [UInt8] = []
        for (i, c) in chars.enumerated() {
            guard let v = alphabet.firstIndex(of: c) else { return .badCharacter(position: i + 1) }
            values.append(UInt8(v))
        }
        if values.count > totalCharacters { return .tooLong }
        if values.count < totalCharacters { return .incomplete(have: values.count) }
        // 26 characters = 130 bits: 128 of code, 2 padding bits that must be zero.
        var bytes = [UInt8](repeating: 0, count: 16)
        var acc: UInt32 = 0, nbits: UInt32 = 0, idx = 0
        for v in values[..<dataCharacters] {
            acc = (acc << 5) | UInt32(v)
            nbits += 5
            while nbits >= 8 {
                nbits -= 8
                if idx < 16 { bytes[idx] = UInt8(truncatingIfNeeded: acc >> nbits); idx += 1 }
                acc &= (1 << nbits) - 1
            }
        }
        guard acc == 0 else { return .checksum }
        return values[dataCharacters...].elementsEqual(checkValues(bytes)) ? .valid : .checksum
    }

    /// The 6 checksum characters (as alphabet indexes) for 16 code bytes.
    static func checkValues(_ bytes: [UInt8]) -> [UInt8] {
        let digest = Array(SHA256.hash(data: domain + Data(bytes)))
        var out: [UInt8] = []
        var acc: UInt32 = 0, nbits: UInt32 = 0
        var it = digest[0..<4].makeIterator()
        for _ in 0..<6 {
            while nbits < 5 {
                acc = (acc << 8) | UInt32(it.next() ?? 0)
                nbits += 8
            }
            nbits -= 5
            out.append(UInt8((acc >> nbits) & 31))
            acc &= (1 << nbits) - 1
        }
        return out
    }

    // MARK: Words for the feedback

    /// The line under the field. Nothing is said until something is wrong or the code is complete.
    static func message(_ feedback: Feedback) -> (text: String, good: Bool)? {
        switch feedback {
        case .empty: return nil
        case .incomplete(let have): return ("\(have) of 32 characters", false)
        case .badCharacter(let p): return ("Character \(p) cannot be in a recovery code. Codes use digits and letters, but never the letter U.", false)
        case .tooLong: return ("That is more than 32 characters.", false)
        case .checksum: return ("These 32 characters do not add up. Check each one against where you saved the code.", false)
        case .valid: return ("This looks right.", true)
        }
    }

    /// The first group of a code ("208H" of "208H-44RM-..."), what the person types back after saving it.
    static func firstGroup(of code: String) -> String { String(normalized(code).prefix(4)) }

    static func confirmsSaved(typed: String, code: String) -> Bool {
        let t = normalized(typed)
        return t.count == 4 && t == firstGroup(of: code)
    }
}
