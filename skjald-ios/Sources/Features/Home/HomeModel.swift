import AVFoundation
import SwiftUI

/// What the import workstream shows at the top of the Home list while an import runs
/// (`ImportProgressRow`). Home only draws it; the import workstream sets `HomeModel.importJob`.
struct HomeImportJob: Equatable {
    var name: String
    var step: String
    var percent: Int
}

/// The speech-model download progress card (events `parakeet-model-download-*`).
struct HomeModelDownload: Equatable {
    var percent: Int
}

/// A recording in progress, for the dock's timer + pause + stop variant. The recording workstream
/// sets `HomeModel.recording` (nil = idle) and the three closures; Home only draws it.
struct HomeRecordingStatus: Equatable {
    var isPaused: Bool
    var seconds: Int
}

/// One row of search results: a session, with the matching line when a line matched.
struct HomeSearchResult: Identifiable, Equatable {
    var id: String
    var meetingId: String
    var title: String
    var startedAt: Date
    /// The matching transcript line; nil when only the title matched.
    var hit: String?
    var lineId: String?
}

/// Home's state (the web's `IosHomeContext`): the folded groups, the search, today's calendar
/// events, the clock, the model download and the import row.
@MainActor
final class HomeModel: ObservableObject {
    // MARK: Per-device Home UI state that survives relaunch
    private static let uiKey = "skjald.home.ui"
    /// Foldable groups the person has opened: a month's "yyyy-MM", or "earlier". Everything else starts folded.
    @Published private(set) var unfolded: Set<String>

    // MARK: Search
    /// nil while closed, else the field's text (the phone's inline search).
    @Published var search: String? {
        didSet {
            if search == nil { filters = SearchFilters() }
            if search != oldValue { scheduleSearch() }
        }
    }
    /// The chips under the field. Closing the search clears them.
    @Published var filters = SearchFilters() {
        didSet { if filters != oldValue { scheduleSearch() } }
    }
    @Published private(set) var moments: [Moment] = []
    @Published private(set) var searched = false

    // MARK: Calendar, clock, download, import
    @Published private(set) var upcoming: [UpcomingEvent] = []
    @Published private(set) var now = Date()
    /// Keeps the phone awake while a model downloads: a sleeping phone stops the download.
    @Published private(set) var download: HomeModelDownload? { didSet { UIApplication.shared.isIdleTimerDisabled = download != nil } }
    @Published var importJob: HomeImportJob?
    @Published var importDoneLine: String?
    var cancelImport: () -> Void = {}
    /// nil while idle (the Record pill); set while recording (timer, pause, stop).
    @Published var recording: HomeRecordingStatus?
    var onPauseResume: () -> Void = {}
    var onStop: () -> Void = {}
    /// The Apple Calendar state, for the "Your calendar is off." card.
    @Published private(set) var calendarConnected: Bool?
    @Published var calendarOffDismissed: Bool
    @Published private(set) var microphoneDenied = false

    private let calendar = AppleCalendarReader()
    private var searchTask: Task<Void, Never>?
    private var clockTask: Task<Void, Never>?
    private var eventsTask: Task<Void, Never>?
    private var searchHandler: ((String, SearchFilters) async throws -> [Moment])?
    /// The clock ticks at this rate (the now line and the soon-pill).
    private static let clockSeconds: UInt64 = 30

    init() {
        let raw = UserDefaults.standard.data(forKey: Self.uiKey)
        let decoded = raw.flatMap { try? JSONDecoder().decode(UIState.self, from: $0) }
        unfolded = Set(decoded?.unfolded ?? [])
        calendarOffDismissed = UserDefaults.standard.bool(forKey: AppleCalendarPreferences.calendarOffDismissedKey)
    }

    private struct UIState: Codable { var unfolded: [String] }

    func start(searchHandler: @escaping (String, SearchFilters) async throws -> [Moment]) {
        self.searchHandler = searchHandler
        refreshCalendar()
        refreshMicrophone()
        guard clockTask == nil else { return }
        clockTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: Self.clockSeconds * 1_000_000_000)
                self?.now = Date()
            }
        }
        Task { [weak self] in
            for await event in CoreEvents.shared.stream() { self?.handle(event) }
        }
    }

    /// Back in front: tick, and look at the calendar and the microphone again.
    func becameActive() {
        now = Date()
        refreshCalendar()
        refreshMicrophone()
    }

    // MARK: Events from the core

    private struct DownloadPayload: Decodable { var progress: Double?; var status: String? }

    private func handle(_ event: CoreEvent) {
        switch event.name {
        // Whisper (`model-download-*`), Parakeet (`parakeet-model-download-*`) and the on-device outcome model
        // (`builtin-ai-download-progress`) all report a percentage; Whisper's carries no status.
        case "model-download-progress", "parakeet-model-download-progress", "builtin-ai-download-progress":
            guard let p = event.decode(DownloadPayload.self) else { return }
            let progress = p.progress ?? 0
            if p.status == "completed" || p.status == "cancelled" || p.status == "error" || progress >= 100 { download = nil }
            else { download = HomeModelDownload(percent: Int(max(0, min(99, progress.rounded())))) }
        case "model-download-complete", "model-download-error",
             "parakeet-model-download-complete", "parakeet-model-download-error":
            download = nil
        case "calendar-changed":
            // Google or Outlook was connected or disconnected.
            refreshCalendar()
        default:
            break
        }
    }

    // MARK: Timeline

    func items(for sessions: [TimelineSession]) -> [TimelineItem] {
        let entries = sessions.compactMap { s -> TimelineEntry? in
            guard let start = Formatting.date(s.startedAt) else { return nil }
            return TimelineEntry(id: s.id, title: s.title, startedAt: start, status: s.status)
        }
        return TimelineBuilder.build(sessions: entries, upcoming: upcoming, now: now, unfolded: unfolded)
    }

    func toggleGroup(_ key: String) {
        if unfolded.contains(key) { unfolded.remove(key) } else { unfolded.insert(key) }
        if let data = try? JSONEncoder().encode(UIState(unfolded: unfolded.sorted())) {
            UserDefaults.standard.set(data, forKey: Self.uiKey)
        }
    }

    // MARK: Calendar

    func refreshCalendar() {
        eventsTask?.cancel()
        eventsTask = Task { [weak self] in
            guard let self else { return }
            let reader = self.calendar
            let appleOn = reader.connected
            // Apple answers at once; the card never flashes while Google and Outlook are still being read.
            if appleOn { self.calendarConnected = true }
            let start = Date()
            let end = Calendar.current.date(byAdding: .day, value: 2, to: Calendar.current.startOfDay(for: start)) ?? start
            let appleEvents = reader.events(from: start, to: end, limit: 20)
            if !Task.isCancelled { self.upcoming = appleEvents }
            // Google and Outlook, read by the core, joined with Apple by the duplicate rule (Apple wins).
            let accounts = CalendarAccounts.shared
            let read = await accounts.reload()
            let remote = read ? await accounts.upcoming(limit: 20) : []
            if Task.isCancelled { return }
            // A failed read is not "off": only a clean "not connected" from every source shows the card.
            if read { self.calendarConnected = appleOn || accounts.google != nil || accounts.microsoft != nil }
            if !remote.isEmpty { self.upcoming = EventMerger.combine([appleEvents, remote], limit: 20) }
        }
    }

    /// "Turn on Calendar": asks iOS for access; if iOS already said no, opens the app's Settings.
    func turnOnCalendar() {
        Task {
            switch calendar.state {
            case .denied, .restricted, .writeOnly:
                if let url = URL(string: UIApplication.openSettingsURLString) { await UIApplication.shared.open(url) }
            default:
                _ = await calendar.requestAccess()
                refreshCalendar()
            }
        }
    }

    func dismissCalendarCard() {
        calendarOffDismissed = true
        UserDefaults.standard.set(true, forKey: AppleCalendarPreferences.calendarOffDismissedKey)
    }

    func refreshMicrophone() {
        microphoneDenied = AVAudioSession.sharedInstance().recordPermission == .denied
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-skjaldMicOff") { microphoneDenied = true }
        #endif
    }

    #if DEBUG
    /// `-skjaldSearch <text>` opens Home's search field with that text (screenshots).
    func applyDebugLaunchOptions() {
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-skjaldSearch") {
            search = args.indices.contains(i + 1) ? args[i + 1] : ""
        }
    }
    #endif

    func openAppSettings() {
        if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
    }

    // MARK: Search

    private static let debounceNanos: UInt64 = 250_000_000

    private func scheduleSearch() {
        searchTask?.cancel()
        let q = (search ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty, let handler = searchHandler else {
            moments = []
            searched = false
            return
        }
        let filters = filters
        searchTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: Self.debounceNanos)
            if Task.isCancelled { return }
            let found = (try? await handler(q, filters)) ?? []
            // A slower, older query must not overwrite a newer one's results.
            if Task.isCancelled { return }
            self?.moments = found
            self?.searched = true
        }
    }

    /// Whether the filter chips admit this session.
    func admits(_ session: TimelineSession) -> Bool {
        SearchRules.admits(tag: session.tag, start: Formatting.date(session.startedAt), filters: filters, now: Date())
    }

    /// The tag chips: the tags the kept sessions carry.
    func tagChips(for sessions: [TimelineSession]) -> [String] {
        SearchRules.tags(sessions.map(\.tag))
    }

    /// One row per matching line, plus sessions whose title matches although no line does.
    func results(for sessions: [TimelineSession]) -> [HomeSearchResult] {
        let q = (search ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return [] }
        let needle = q.lowercased()
        var found = moments.map { m in
            HomeSearchResult(id: "\(m.meetingId)-\(m.lineId)", meetingId: m.meetingId, title: m.title,
                             startedAt: Formatting.date(m.startedAt) ?? Date(), hit: m.text, lineId: m.lineId)
        }
        let seen = Set(found.map(\.meetingId))
        // Lines come back already narrowed by the core; a title match has to pass the chips here.
        for s in sessions where !seen.contains(s.id) && s.title.lowercased().contains(needle) && admits(s) {
            found.append(HomeSearchResult(id: "title-\(s.id)", meetingId: s.id, title: s.title,
                                          startedAt: Formatting.date(s.startedAt) ?? Date(), hit: nil, lineId: nil))
        }
        return found
    }
}
