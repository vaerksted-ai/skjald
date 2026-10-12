import Foundation

/// Google and Outlook calendars (Apple Calendar is `AppleCalendarReader` / `AppleCalendarAccess`).
/// The door onto the core's calendar module for Settings > Meetings and for Home's Today list.
enum CalendarProviderKind: String, CaseIterable, Identifiable {
    case google, microsoft

    var id: String { rawValue }

    /// The row's title in Settings > Meetings.
    var label: String { self == .google ? "Google Calendar" : "Microsoft Outlook Calendar" }
    /// The grey value in the Settings list ("Google, Outlook").
    var shortName: String { self == .google ? "Google" : "Outlook" }
}

/// Where this build's OAuth client ids come from: the Info.plist, into which a build phase writes them
/// from `frontend/src-tauri/ios-secrets.env` (the file the Tauri app's iOS build reads, gitignored,
/// one per deployment). Nothing is in source. A build without them shows the provider as "not available
/// in this version", exactly as the Tauri app does.
enum CalendarClientIdSource {
    static let googleKey = "SkjaldGoogleClientId"
    static let microsoftKey = "SkjaldMicrosoftClientId"

    static func ids(bundle: Bundle = .main) -> CalendarClientIds {
        func value(_ key: String) -> String? {
            let raw = (bundle.object(forInfoDictionaryKey: key) as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
            // An unset build setting reaches the plist as a literal "$(NAME)".
            guard let raw, !raw.isEmpty, !raw.hasPrefix("$(") else { return nil }
            return raw
        }
        // Google's iOS client type is public (PKCE only): no secret.
        return CalendarClientIds(googleClientId: value(googleKey), googleClientSecret: nil, microsoftClientId: value(microsoftKey))
    }
}

@MainActor
final class CalendarAccounts: ObservableObject {
    static let shared = CalendarAccounts()

    /// Integration hook: the app's one `SkjaldCore` (set by `TimelineStore` when it opens it). Without it
    /// the Settings model's own handle on the same database file is used.
    static var coreProvider: (() async throws -> SkjaldCore)?

    /// The connected account per provider; nil when not connected or not read yet.
    @Published private(set) var google: CalendarConnection?
    @Published private(set) var microsoft: CalendarConnection?
    @Published private(set) var loaded = false

    private let webAuth = CalendarWebAuth()
    private var configuredCore: SkjaldCore?

    func connection(_ provider: CalendarProviderKind) -> CalendarConnection? {
        provider == .google ? google : microsoft
    }

    /// The names of the connected providers for the Settings list's grey value, in the web's order.
    var connectedShortNames: [String] {
        CalendarProviderKind.allCases.filter { connection($0) != nil }.map(\.shortName)
    }

    private func core() async throws -> SkjaldCore {
        let core: SkjaldCore
        if let provider = Self.coreProvider { core = try await provider() } else { core = try await SettingsModel.shared.core() }
        if configuredCore !== core {
            core.calendarSetClientIds(ids: CalendarClientIdSource.ids())
            configuredCore = core
        }
        return core
    }

    /// Whether this build can sign in to `provider` at all.
    func isConfigured(_ provider: CalendarProviderKind) async -> Bool {
        guard let core = try? await core() else { return false }
        return core.calendarIsConfigured(providerName: provider.rawValue)
    }

    /// Reads the stored connections. False when they could not be read (the core would not open); the
    /// last known answer stays.
    @discardableResult
    func reload() async -> Bool {
        do {
            let core = try await core()
            google = try await core.calendarConnection(providerName: "google")
            microsoft = try await core.calendarConnection(providerName: "microsoft")
            loaded = true
            return true
        } catch {
            return false
        }
    }

    /// Runs the whole sign-in: the core makes the URL, the browser sheet shows it, the core trades the
    /// code for tokens. Returns the account's email. Throws `CalendarWebAuth.Cancelled` when the person
    /// closes the sheet.
    func connect(_ provider: CalendarProviderKind) async throws -> String {
        let core = try await core()
        let request = try core.calendarBeginSignIn(providerName: provider.rawValue)
        guard let url = URL(string: request.authUrl) else {
            core.calendarCancelSignIn(flowId: request.flowId)
            throw CalendarSignInError.couldNotStart
        }
        let callback: URL
        do {
            callback = try await webAuth.authenticate(url: url, callbackScheme: request.callbackScheme)
        } catch {
            core.calendarCancelSignIn(flowId: request.flowId)
            throw error
        }
        let email = try await core.calendarCompleteSignIn(flowId: request.flowId, callbackUrl: callback.absoluteString)
        await reload()
        return email
    }

    func disconnect(_ provider: CalendarProviderKind) async throws {
        try await core().calendarDisconnect(providerName: provider.rawValue)
        await reload()
    }

    /// Upcoming Google and Outlook events (already merged with each other by the core). Empty when none
    /// is connected; a provider that fails adds nothing.
    func upcoming(limit: Int) async -> [UpcomingEvent] {
        #if DEBUG
        if CalendarDebugSample.requested { return CalendarDebugSample.events() }
        #endif
        guard let core = try? await core() else { return [] }
        return await core.calendarUpcomingEvents(limit: UInt32(max(0, limit))).compactMap(Self.upcomingEvent)
    }

    /// The core's event as Home's row model. `key` is assigned when the lists are combined.
    static func upcomingEvent(_ e: CalendarUpcomingEvent) -> UpcomingEvent? {
        guard let start = Formatting.date(e.start) else { return nil }
        return UpcomingEvent(
            id: e.id, key: e.id, title: e.summary, start: start, source: e.source,
            attendees: e.attendees, meetingLink: e.meetingLink, calendarLink: e.calendarLink,
            location: e.location, end: Formatting.date(e.end), sources: e.sources, alsoIds: e.alsoIds)
    }
}
