import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}
typealias L = EmailSignInLogic

// Addresses
check(L.looksLikeEmail("you@example.com"), "plain address")
check(L.looksLikeEmail("  you@example.com \n"), "surrounding space is trimmed")
check(L.looksLikeEmail("a.b+c@sub.example.dk"), "plus and subdomain")
check(!L.looksLikeEmail("you@example"), "no dot in the domain")
check(!L.looksLikeEmail("you example.com"), "no @")
check(!L.looksLikeEmail("@example.com"), "nothing before @")
check(!L.looksLikeEmail("you@@example.com"), "two @")
check(!L.looksLikeEmail("you @example.com"), "space inside")
check(!L.looksLikeEmail(""), "empty")

// The code field keeps digits, at most six
check(L.sanitizeCode("123456") == "123456", "six digits")
check(L.sanitizeCode("12 34-56") == "123456", "pasted with spaces and a dash")
check(L.sanitizeCode("1234567890") == "123456", "cut at six")
check(L.sanitizeCode("abc") == "", "letters dropped")
check(L.sanitizeCode("١٢٣٤٥٦") == "", "non-ASCII digits are not accepted")

// Errors, in the order the web classifies them
check(L.classify("Too many wrong attempts") == .tooManyAttempts, "too many attempts")
check(L.classify("no attempts left for this code") == .tooManyAttempts, "no attempts left")
check(L.classify("HTTP 429") == .rateLimited, "429")
check(L.classify("The service asked us to wait a minute") == .rateLimited, "asked to wait")
check(L.classify("Too many codes requested") == .rateLimited, "too many codes")
check(L.classify("not a valid email address") == .badEmail, "bad email")
check(L.classify("That code is wrong") == .wrongCode, "wrong code")
check(L.classify("code expired") == .wrongCode, "expired")
check(L.classify("401 unauthorized") == .wrongCode, "401")
check(L.classify("Could not reach the service") == .offline, "offline")
check(L.classify("The request timed out") == .offline, "timeout")
check(L.classify("something unexpected") == .other, "other")
check(L.classify("") == .other && L.classify(nil) == .other, "empty and nil")
// "invalid email" must be a bad address, not a wrong code, though both contain "invalid"
check(L.classify("invalid email") == .badEmail, "invalid email beats invalid")
// a locked code mentions "wrong" too: attempts win
check(L.classify("wrong code, locked") == .tooManyAttempts, "locked wins over wrong")

// Wording
check(L.Problem.wrongCode.copy.hasPrefix("That code is not right"), "wrong code copy")
check(L.Problem.badEmail.copy == "That does not look like an email address.", "bad email copy")
check(L.codeSentLine(to: " you@example.com ") == "We sent a 6-digit code to you@example.com. It works for 10 minutes.", "sent line")

// Buttons
check(L.canSend(email: "a@b.c", busy: false), "can send")
check(!L.canSend(email: "  ", busy: false), "no address")
check(!L.canSend(email: "a@b.c", busy: true), "busy")
check(L.canVerify(code: "123456", busy: false), "can verify")
check(!L.canVerify(code: "12345", busy: false), "five digits")
check(!L.canVerify(code: "123456", busy: true), "busy while verifying")

if failures == 0 { print("email sign-in: all passed") }
exit(failures == 0 ? 0 : 1)
