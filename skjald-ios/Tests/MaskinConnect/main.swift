import Foundation

var failures = 0
func check(_ ok: Bool, _ name: String) {
    if ok { print("ok   \(name)") } else { print("FAIL \(name)"); failures += 1 }
}

// RFC 7636 appendix B.
check(MaskinConnectRules.challenge(forVerifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk") == "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", "PKCE S256 matches the RFC example")
let t1 = MaskinConnectRules.randomToken(), t2 = MaskinConnectRules.randomToken()
check(t1.count == 43 && t1 != t2, "tokens are 43 characters and differ")
check(!t1.contains("+") && !t1.contains("/") && !t1.contains("="), "tokens are URL-safe")

let base = URL(string: "https://maskin.io")!
let auth = MaskinConnectRules.authorizeURL(base: base, state: "S", challenge: "C")!
check(auth.absoluteString.hasPrefix("https://maskin.io/connect/skjald?"), "sign-in page")
let q = URLComponents(url: auth, resolvingAgainstBaseURL: false)!.queryItems!
func qv(_ n: String) -> String? { q.first { $0.name == n }?.value }
check(qv("state") == "S" && qv("code_challenge") == "C" && qv("code_challenge_method") == "S256", "state and challenge travel")
check(qv("redirect_uri") == "skjald://connect/maskin", "redirect uri")
check(MaskinConnectRules.exchangeURL(base: base)?.absoluteString == "https://maskin.io/api/integrations/skjald/exchange", "exchange url")

func cb(_ s: String) -> URL { URL(string: s)! }
check((try? MaskinConnectRules.code(fromCallback: cb("skjald://connect/maskin?code=abc&state=S"), expectedState: "S")) == "abc", "code accepted")
func fails(_ s: String, _ e: MaskinConnectRules.CallbackError, _ name: String) {
    do { _ = try MaskinConnectRules.code(fromCallback: cb(s), expectedState: "S"); check(false, name) }
    catch { check((error as? MaskinConnectRules.CallbackError) == e, name) }
}
fails("skjald://connect/maskin?code=abc&state=OTHER", .stateMismatch, "a different state is refused")
fails("skjald://connect/maskin?code=abc", .stateMismatch, "no state is refused")
fails("skjald://connect/maskin?error=access_denied&state=S", .declined, "declined")
fails("skjald://connect/maskin?state=S", .missingCode, "no code")
fails("skjald://connect/other?code=abc&state=S", .notOurRedirect, "another path is not ours")
fails("other://connect/maskin?code=abc&state=S", .notOurRedirect, "another scheme is not ours")

let json = #"{"webhook_url":"https://maskin.io/api/webhooks/skjald/tok","secret":"s3","workspace_name":"Vaerksted"}"#
let ex = try! JSONDecoder().decode(MaskinConnectRules.Exchanged.self, from: Data(json.utf8))
check(ex.webhookUrl.hasSuffix("/tok") && ex.secret == "s3" && ex.workspaceName == "Vaerksted", "exchange response decodes")
check(MaskinConnectRules.isAcceptableWebhook("https://maskin.io/api/webhooks/skjald/x", base: base), "same host ok")
check(MaskinConnectRules.isAcceptableWebhook("https://hooks.maskin.io/x", base: base), "subdomain ok")
check(!MaskinConnectRules.isAcceptableWebhook("http://maskin.io/x", base: base), "http refused")
check(!MaskinConnectRules.isAcceptableWebhook("https://evilmaskin.io/x", base: base), "lookalike host refused")
check(!MaskinConnectRules.isAcceptableWebhook("https://example.com/x", base: base), "other host refused")
let saved = [(id: "a", url: "https://maskin.io/api/webhooks/skjald/tok"), (id: "b", url: " https://maskin.io/api/webhooks/skjald/tok/ "),
             (id: "c", url: "https://maskin.io/api/webhooks/skjald/other"), (id: "new", url: "https://maskin.io/api/webhooks/skjald/tok")]
check(MaskinConnectRules.supersededIds(existing: saved, newId: "new", newURL: "https://maskin.io/api/webhooks/skjald/tok") == ["a", "b"],
      "connecting again replaces the destinations with the same address, not the new one or others")
check(MaskinConnectRules.supersededIds(existing: saved, newId: "new", newURL: "https://example.com/x").isEmpty, "a new address replaces nothing")
check(MaskinConnectRules.exchangeFailure(status: 410, message: nil).contains("expired"), "expired code sentence")
check(MaskinConnectRules.message(for: .declined) == nil, "declining is silent")

if failures > 0 { print("\(failures) failed"); exit(1) }
print("all passed")
