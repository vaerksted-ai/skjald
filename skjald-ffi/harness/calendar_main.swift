import Foundation

// Exercises the calendar surface of the Rust core (Google and Outlook sign-in, connection, upcoming events) from
// Swift against a real temporary database. Driven by scripts/test-swift-ffi-calendar.sh; not part of any app. The
// real providers are not reachable from here (and no account is used): this proves the binding, the sign-in URLs,
// the CSRF check and the not-connected paths. The token exchange and event mapping are tested in Rust against a
// local mock server (skjald-core/src/calendar/tests.rs).
let path = CommandLine.arguments[1]

func check(_ name: String, _ condition: Bool) {
    if condition { print("ok \(name)") } else { print("FAIL \(name)"); exit(1) }
}

final class Recorder: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var names: [String] = []
    func onEvent(name: String, payloadJson: String) { lock.lock(); names.append(name); lock.unlock() }
    var seen: [String] { lock.lock(); defer { lock.unlock() }; return names }
}

func query(_ url: String) -> [String: String] {
    let items = URLComponents(string: url)?.queryItems ?? []
    return Dictionary(items.compactMap { item in item.value.map { (item.name, $0) } }, uniquingKeysWith: { a, _ in a })
}

do {
    let core = try await openCore(dbPath: path)
    let recorder = Recorder()
    core.setEventListener(listener: recorder)

    // No client ids in this build: both providers are unavailable, and say so plainly.
    check("google is not configured without an id", !core.calendarIsConfigured(providerName: "google"))
    do {
        _ = try core.calendarBeginSignIn(providerName: "google")
        check("sign-in without an id is refused", false)
    } catch let SkjaldError.Failed(message) {
        check("sign-in without an id is refused plainly", message == "Google Calendar isn't available in this version of Skjald.")
    }
    do {
        _ = try core.calendarBeginSignIn(providerName: "yahoo")
        check("an unknown provider is refused", false)
    } catch { check("an unknown provider is refused", true) }

    core.calendarSetClientIds(ids: CalendarClientIds(googleClientId: "abc123.apps.googleusercontent.com", googleClientSecret: nil, microsoftClientId: "ms-app-id"))
    check("google is configured with an id", core.calendarIsConfigured(providerName: "google"))
    check("outlook is configured with an id", core.calendarIsConfigured(providerName: "microsoft"))

    // Google's iOS client: reversed-id scheme, PKCE, offline access, read-only scope.
    let google = try core.calendarBeginSignIn(providerName: "google")
    let g = query(google.authUrl)
    check("google callback scheme is the reversed client id", google.callbackScheme == "com.googleusercontent.apps.abc123")
    check("google url is on accounts.google.com", URL(string: google.authUrl)?.host == "accounts.google.com")
    check("google redirect uses that scheme", g["redirect_uri"] == "com.googleusercontent.apps.abc123:/oauth2redirect")
    check("google uses PKCE S256 and offline access", g["code_challenge_method"] == "S256" && (g["code_challenge"]?.count ?? 0) >= 43 && g["access_type"] == "offline")
    check("google asks for the read-only calendar scope", g["scope"]?.contains("calendar.events.readonly") == true)
    check("google sends no client secret", g["client_secret"] == nil)

    // Outlook: the skjald scheme, public client.
    let microsoft = try core.calendarBeginSignIn(providerName: "microsoft")
    let m = query(microsoft.authUrl)
    check("outlook callback scheme is skjald", microsoft.callbackScheme == "skjald")
    check("outlook redirect is skjald://oauth/microsoft", m["redirect_uri"] == "skjald://oauth/microsoft")
    check("outlook asks for offline_access and Calendars.Read", m["scope"]?.contains("offline_access") == true && m["scope"]?.contains("Calendars.Read") == true)
    check("each sign-in has its own flow and state", google.flowId != microsoft.flowId && g["state"] != m["state"])

    // The CSRF check: a redirect with another state is refused, and nothing is stored.
    do {
        _ = try await core.calendarCompleteSignIn(flowId: microsoft.flowId, callbackUrl: "skjald://oauth/microsoft?code=x&state=forged")
        check("a forged state is refused", false)
    } catch let SkjaldError.Failed(message) {
        check("a forged state is refused", message.contains("state mismatch"))
    }
    check("nothing is stored after a refused sign-in", try await core.calendarConnection(providerName: "microsoft") == nil)

    // A closed sheet leaves nothing behind; completing it later says the sign-in expired.
    core.calendarCancelSignIn(flowId: google.flowId)
    do {
        _ = try await core.calendarCompleteSignIn(flowId: google.flowId, callbackUrl: "x:/cb?code=c&state=s")
        check("a cancelled sign-in cannot be completed", false)
    } catch let SkjaldError.Failed(message) {
        check("a cancelled sign-in cannot be completed", message.contains("expired"))
    }

    // Not connected: no account, no events, disconnect is harmless.
    check("google has no connection", try await core.calendarConnection(providerName: "google") == nil)
    check("no upcoming events when nothing is connected", await core.calendarUpcomingEvents(limit: 5).isEmpty)
    try await core.calendarDisconnect(providerName: "google")
    check("disconnect tells the app to reload", recorder.seen.contains("calendar-changed"))

    print("DONE")
} catch {
    print("FAIL \(error)")
    exit(1)
}
