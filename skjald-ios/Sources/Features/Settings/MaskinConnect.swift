import Foundation

/// "Connect with Maskin": one button. Maskin's sign-in opens in a web sheet (the one Google and Outlook use),
/// the person picks a workspace, Maskin creates the webhook and its signing secret there and sends the app back
/// with a one-time code, and the app trades the code for the URL and secret and saves the destination.
/// Nobody types or sees a URL or a secret. The steps and the server side are in docs/MASKIN_ONE_CLICK_CONNECT.md;
/// the checks that need no network are in `MaskinConnectRules`.
@MainActor
enum MaskinConnect {
    struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    /// Whether the button runs this flow. Off until Maskin has deployed the two endpoints it needs
    /// (docs/MASKIN_ONE_CLICK_CONNECT.md): until then the button keeps opening the manual webhook form, because the
    /// sign-in page would not exist. Turn it on by changing this to `true`; a debug build can try it early with the
    /// `maskin.oneClick` user default.
    static var isEnabled: Bool {
        #if DEBUG
        if UserDefaults.standard.bool(forKey: "maskin.oneClick") { return true }
        #endif
        return false
    }

    /// Maskin's address. A different one (staging, a local server) can be set in the debug settings with the
    /// `maskin.baseURL` default.
    static var base: URL {
        UserDefaults.standard.string(forKey: "maskin.baseURL").flatMap(URL.init(string:)) ?? MaskinConnectRules.defaultBase
    }

    /// Runs the whole flow and returns the saved destination, or nil when the person closed the sheet or said no.
    static func connect(core: SkjaldCore) async throws -> SettingsDestination? {
        let state = MaskinConnectRules.randomToken()
        let verifier = MaskinConnectRules.randomToken()
        guard let url = MaskinConnectRules.authorizeURL(
            base: base, state: state, challenge: MaskinConnectRules.challenge(forVerifier: verifier))
        else { throw Failure(message: "Could not open Maskin.") }

        let callback: URL
        do {
            callback = try await CalendarWebAuth().authenticate(url: url, callbackScheme: MaskinConnectRules.callbackScheme)
        } catch is CalendarWebAuth.Cancelled {
            return nil
        }

        let code: String
        do {
            code = try MaskinConnectRules.code(fromCallback: callback, expectedState: state)
        } catch let error as MaskinConnectRules.CallbackError {
            guard let message = MaskinConnectRules.message(for: error) else { return nil }
            throw Failure(message: message)
        }

        let exchanged = try await exchange(code: code, verifier: verifier)
        guard MaskinConnectRules.isAcceptableWebhook(exchanged.webhookUrl, base: base) else {
            throw Failure(message: "Maskin sent an address Skjald will not send to.")
        }
        // Text only: the outcome, never the audio and not the transcript (Settings > Send to can change it).
        let saved = try await core.createDestination(
            name: "Maskin", url: exchanged.webhookUrl, secret: exchanged.secret, sendTranscript: false, sendConsent: true)
        await replaceSuperseded(by: saved, core: core)
        return saved
    }

    /// Removes the destinations a freshly saved one replaces (same address, older secret), so connecting again
    /// leaves one destination, not a working one and a dead one. Done after the new one is saved, so a failure
    /// here leaves a duplicate rather than nothing.
    static func replaceSuperseded(by saved: SettingsDestination, core: SkjaldCore) async {
        guard let all = try? await core.sendToDestinations() else { return }
        let stale = MaskinConnectRules.supersededIds(
            existing: all.map { (id: $0.id, url: $0.url) }, newId: saved.id, newURL: saved.url)
        for id in stale { _ = try? await core.deleteDestination(id: id) }
    }

    private static func exchange(code: String, verifier: String) async throws -> MaskinConnectRules.Exchanged {
        guard let url = MaskinConnectRules.exchangeURL(base: base) else { throw Failure(message: "Could not reach Maskin.") }
        var request = URLRequest(url: url, timeoutInterval: 20)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = MaskinConnectRules.exchangeBody(code: code, verifier: verifier)
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await URLSession(configuration: .ephemeral).data(for: request)
        } catch {
            throw Failure(message: "Could not reach Maskin. Check the connection and try again.")
        }
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard (200..<300).contains(status) else {
            // Maskin's error envelope: {"error": {"message": "..."}}.
            let message = (try? JSONSerialization.jsonObject(with: data) as? [String: Any])
                .flatMap { ($0["error"] as? [String: Any])?["message"] as? String }
            throw Failure(message: MaskinConnectRules.exchangeFailure(status: status, message: message))
        }
        guard let exchanged = try? JSONDecoder().decode(MaskinConnectRules.Exchanged.self, from: data) else {
            throw Failure(message: "Maskin sent something Skjald could not read.")
        }
        return exchanged
    }
}
