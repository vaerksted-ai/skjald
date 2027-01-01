import AVFoundation
import Combine
import SwiftUI

/// What the import workstream shows at the top of the Home list while an import runs
/// (`ImportProgressRow`). Home only draws it; the import workstream sets `HomeModel.importJob`.
struct HomeImportJob: Equatable {
    var name: String
    var step: String
    var percent: Int
}

/// The model download as Home's card shows it (events `model-download-*`, `parakeet-model-download-*`,
/// `builtin-ai-download-progress`). Read-only; a stopped download is `paused` and never blocks anything.
struct HomeModelDownload: Equatable {
    var percent: Int
    /// "Getting the speech model" or "Getting the writing model".
    var title: String = FirstRun.downloadTitle
    /// "WHISPER LARGE · 66 OF 547 MB · WI-FI"; empty when nothing is known.
    var meta: String = ""
    /// Stopped (no connection, a server error): "Paused · will retry on Wi-Fi" and Retry.
    var paused = false
}

/// A recording in progress, for the dock's timer + pause + stop variant. `HomeModel.followRecording`
/// sets `HomeModel.recording` (nil = idle) from `RecordingModel`; `seconds` is the value when the
/// state last changed, and the dock reads the live clock itself.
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
    /// The model download. The phone may lock meanwhile: the download is the system's background transfer.
    @Published private(set) var download: HomeModelDownload?
    /// Takes recorded before the speech model was in place, still waiting for it ("3 meetings waiting for the model").
    @Published private(set) var waitingForModel = 0
    /// Takes that wait for Skjald Cloud (offline, no plan, hours used, trouble), by meeting id; the rows say why.
    @Published private(set) var cloudWaiting: [String: CloudWaitReason] = [:]
    private var cloudWaitingObserver: NSObjectProtocol?
    /// Opens the core; set by Home. Used to find and finish the waiting takes.
    var coreProvider: (() async throws -> SkjaldCore)?
    private var rerunning = false
    @Published var importJob: HomeImportJob?
    @Published var importDoneLine: String?
    var cancelImport: () -> Void = {}
    /// nil while idle (the Record pill); set while a take is live (timer, pause, stop), also while Home
    /// is in front of the recording screen after a swipe back.
    @Published private(set) var recording: HomeRecordingStatus?
    /// Pause or resume the take in progress.
    var onPauseResume: () -> Void = { Task { await RecordingModel.shared.togglePause() } }
    /// Stop the take in progress and go to Processing; set by Home, which owns the router.
    var onStop: () -> Void = {}
    private var recordingObserver: AnyCancellable?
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
        refreshWaiting()
        startCloudWaiting(.launch)
        followRecording()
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

    /// Mirrors the take in progress into `recording`: set while it is live, cleared when it is saved,
    /// discarded or never started.
    func followRecording(_ source: RecordingModel = .shared) {
        recordingObserver = source.$phase.combineLatest(source.$state)
            .map { phase, state -> HomeRecordingStatus? in
                phase == .live ? HomeRecordingStatus(isPaused: state?.isPaused ?? false, seconds: 0) : nil
            }
            .removeDuplicates()
            .receive(on: RunLoop.main)
            .sink { [weak self] in self?.recording = $0 }
    }

    /// Back in front: tick, and look at the calendar and the microphone again.
    func becameActive() {
        now = Date()
        refreshCalendar()
        refreshMicrophone()
        refreshWaiting()
        startCloudWaiting(.foreground)
    }

    // MARK: Takes waiting for Skjald Cloud

    /// Starts the network and account watch (once), tries the waiting takes for `trigger` and keeps `cloudWaiting`
    /// in step with the core. The decisions are the core's (`cloud/waiting.rs`).
    private func startCloudWaiting(_ trigger: CloudWaitCopy.Trigger) {
        let controller = CloudWaitingController.shared
        controller.start()
        if cloudWaitingObserver == nil {
            cloudWaitingObserver = NotificationCenter.default.addObserver(forName: .skjaldCloudWaitingChanged, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in
                    self?.cloudWaiting = CloudWaitingController.shared.reasons
                    self?.refreshWaiting()
                }
            }
        }
        Task { [weak self] in
            await controller.retry(trigger)
            self?.cloudWaiting = controller.reasons
        }
    }

    // MARK: Events from the core

    private struct DownloadPayload: Decodable {
        var progress: Double?
        var status: String?
        var modelName: String?
        var model: String?
        var totalMb: Double?
        enum CodingKeys: String, CodingKey {
            case progress, status, modelName, model
            case totalMb = "total_mb"
        }
    }

    private func handle(_ event: CoreEvent) {
        switch event.name {
        // Whisper (`model-download-*`), Parakeet (`parakeet-model-download-*`) and the on-device outcome model
        // (`builtin-ai-download-progress`) all report a percentage; Whisper's carries no status.
        case "model-download-progress", "parakeet-model-download-progress", "builtin-ai-download-progress":
            guard let p = event.decode(DownloadPayload.self) else { return }
            let progress = p.progress ?? 0
            if p.status == "error" || p.status == "cancelled" {
                download?.paused = true
            } else if p.status == "completed" || progress >= 100 {
                download = nil
            } else {
                download = Self.card(event: event.name, payload: p, percent: Int(max(0, min(99, progress.rounded()))))
            }
        case "model-download-error", "parakeet-model-download-error":
            // Stopped, not gone: the card stays with Retry.
            download?.paused = true
        case "model-download-complete", "parakeet-model-download-complete":
            download = nil
            modelArrived()
        case "calendar-changed":
            // Google or Outlook was connected or disconnected.
            refreshCalendar()
        default:
            break
        }
    }

    private static func card(event: String, payload p: DownloadPayload, percent: Int) -> HomeModelDownload {
        if event == "builtin-ai-download-progress" {
            let option = FirstRun.summaryOption(p.model ?? "")
            let total = p.totalMb ?? Double(option.sizeMb)
            return HomeModelDownload(
                percent: percent, title: "Getting the writing model",
                meta: FirstRun.downloadMeta(model: option.name, doneMb: total * Double(percent) / 100, totalMb: total))
        }
        let name = p.modelName ?? ""
        let provider: FirstRun.TranscriptProvider = event.hasPrefix("parakeet") ? .parakeet : .localWhisper
        let option = FirstRun.engineOption(provider: provider, model: name)
        let total = p.totalMb ?? Double(option.sizeMb)
        return HomeModelDownload(
            percent: percent,
            meta: FirstRun.downloadMeta(model: FirstRun.speechModelLabel(provider: provider, model: name),
                                        doneMb: total * Double(percent) / 100, totalMb: total))
    }

    /// "Retry" on a paused download.
    func retryDownload() {
        download?.paused = false
        Task { await OnboardingGate.shared.model.retryDownload() }
    }

    // MARK: Takes waiting for the model

    /// Counts the takes that were recorded before a speech model was on the device and, when the model is
    /// already here (it finished while the app was closed), finishes them. Runs at launch and on coming to the front.
    func refreshWaiting() {
        guard let coreProvider else { return }
        Task { [weak self] in
            guard let core = try? await coreProvider() else { return }
            let ids = (try? await core.onboardingSessionsWaitingForModel()) ?? []
            self?.waitingForModel = ids.count
            guard let self, !ids.isEmpty else { return }
            let ready = await SpeechEngine.attach(to: core)?.modelPresent == true
            if FirstRun.shouldFinishWaitingTakes(waiting: ids.count, modelReady: ready, running: self.rerunning) {
                self.finishWaitingTakes()
            }
        }
    }

    /// The speech model is in place: tells a person who left the app that Skjald is ready, and finishes the waiting takes.
    private func modelArrived() {
        Task { await ModelReadyNotice.postIfInBackground() }
        finishWaitingTakes()
    }

    /// The waiting takes are transcribed from their first second and their outcome written, one after the other. A
    /// failure leaves that take as it was (Processing offers "Try again"); nothing is deleted.
    private func finishWaitingTakes() {
        guard let coreProvider, !rerunning else { return }
        rerunning = true
        Task { [weak self] in
            defer { self?.rerunning = false }
            guard let core = try? await coreProvider() else { return }
            // The engine was registered before the file existed; register it again so it sees the model.
            await SpeechEngine.attach(to: core)
            let ids = (try? await core.onboardingSessionsWaitingForModel()) ?? []
            for id in ids {
                do {
                    try await OutcomeActions.current.transcribeRest(id)
                    try await OutcomeActions.current.writeOutcome(id, nil)
                } catch {
                    diagNote(category: "models", message: "could not finish \(id) after the model arrived: \(error.technicalText)")
                }
                self?.waitingForModel = max(0, (self?.waitingForModel ?? 1) - 1)
                NotificationCenter.default.post(name: .skjaldLifecycleChangedData, object: nil)
            }
        }
    }

    // MARK: Timeline

    func items(for sessions: [TimelineSession]) -> [TimelineItem] {
        let entries = sessions.compactMap { s -> TimelineEntry? in
            guard let start = Formatting.date(s.startedAt) else { return nil }
            return TimelineEntry(id: s.id, title: SensitiveMeeting.listTitle(s.title, sensitive: s.sensitive), startedAt: start, status: s.status, duration: s.duration,
                                 source: s.source, state: s.state, processedOn: s.processedOn, lastSentTo: s.lastSentTo,
                                 fromDevice: SyncModel.shared.fromDevice(for: s.id),
                                 waitingReason: cloudWaiting[s.id]?.rawValue,
                                 subject: SensitiveMeeting.listSubject(s.subject, sensitive: s.sensitive))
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
            if let core = try? await self.coreProvider?() { AppleCalendarPreferences.mirror(from: core) }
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

    /// "Apple Calendar" in the Connect calendar sheet: asks iOS for access; if iOS already said no, opens the
    /// app's Settings. Returns whether Skjald can now read the calendars.
    func turnOnAppleCalendar() async -> Bool {
        switch calendar.state {
        case .denied, .restricted, .writeOnly:
            if let url = URL(string: UIApplication.openSettingsURLString) { await UIApplication.shared.open(url) }
            return false
        default:
            let granted = await calendar.requestAccess()
            refreshCalendar()
            return granted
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
