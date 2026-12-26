import UIKit
import Foundation

extension TimelineSession: Identifiable {}
extension Moment: Identifiable {
    public var id: String { "\(meetingId)-\(lineId)" }
}

/// Owns the handle on the Rust core and the sessions the Home list shows.
@MainActor
final class TimelineStore: ObservableObject {
    @Published private(set) var sessions: [TimelineSession] = []
    @Published private(set) var loaded = false
    @Published var errorMessage: String?

    /// A separate file from the Tauri app's database: this app is a proof of the shared core,
    /// and must not touch real meetings.
    let databaseURL: URL = {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support.appendingPathComponent("SkjaldNative", isDirectory: true)
            .appendingPathComponent("skjald.sqlite")
    }()

    private var core: SkjaldCore?

    /// The open core, for the feature screens (opens and migrates the database on first use).
    func coreHandle() async throws -> SkjaldCore { try await openCoreIfNeeded() }

    private func openCoreIfNeeded() async throws -> SkjaldCore {
        if let core { return core }
        let opened = try await openCore(dbPath: databaseURL.path)
        // Events from the core (names and payloads as in the Tauri app) fan out through CoreEvents.
        opened.setEventListener(listener: CoreEvents.shared)
        let info = Bundle.main.infoDictionary
        diagNote(category: "app", message: "Skjald \(info?["CFBundleShortVersionString"] as? String ?? "?") (\(info?["CFBundleVersion"] as? String ?? "?")), iOS \(UIDevice.current.systemVersion), \(ProcessMemory.footprintMB() ?? -1) MB in use")
        OutcomeActions.wire(core: opened)
        MemoryWatch.onWarning = { diagNote(category: "memory", message: "memory warning: freed the speech models (\(opened.speechEngineRelease()))") }
        // Ask answers through the same core (and the on-device model `Intelligence.attach` registered).
        AskServices.core.value = Intelligence.attach(to: opened).ask
        // An erasure that blanked outcomes rewrites them (Settings > Privacy > Remove a person).
        SettingsHooks.writeOutcome = { id in try await OutcomeActions.current.writeOutcome(id, nil) }
        // Launch duties: retention, interrupted summaries, pending deliveries, Data Protection, the theme.
        LifecycleDuties.shared.coreOpened(opened, dataRoot: databaseURL.deletingLastPathComponent())
        // Sync (T-28): the key store and the first pass. Does nothing at all while `SettingsFlags.sync` is off.
        SyncModel.shared.coreOpened(opened, dataRoot: databaseURL.deletingLastPathComponent(), provider: { [weak self] in try await self?.coreHandle() ?? opened })
        // On-device speech-to-text for import, "transcribe the rest" and "transcribe again": Whisper first, then
        // Parakeet over it when that is the saved choice (engines-onnx). One task, in this order, so Parakeet is not
        // overwritten by Whisper registering later.
        Task {
            await SpeechEngine.attach(to: opened)
            EnginesBootstrap.apply(core: opened)
        }
        // Google and Outlook calendars (Settings > Meetings, Home's Today list) use the same handle.
        CalendarAccounts.coreProvider = { opened }
        // Import runs on the app's one core (so its events reach CoreEvents once), waits while a take is
        // recording, and reloads Home when it adds a session.
        ImportJobStore.coreProvider = { opened }
        ImportJobStore.shared.recordingInProgress = { RecordingModel.shared.phase != .idle }
        ImportJobStore.shared.onTimelineChanged = { [weak self] in Task { await self?.load() } }
        core = opened
        return opened
    }

    func load() async {
        do {
            sessions = try await openCoreIfNeeded().timeline()
            errorMessage = nil
        } catch {
            errorMessage = String(describing: error)
        }
        loaded = true
    }

    /// The core handle, for the other screens' stores (opened on first use).
    func sharedCore() async throws -> SkjaldCore { try await openCoreIfNeeded() }

    /// Word search over every transcript line (`api_search_moments`), newest session first, narrowed by
    /// the filter chips: the core applies the tag and the start bound.
    func searchMoments(_ query: String, filters: SearchFilters = SearchFilters(), now: Date = Date()) async throws -> [Moment] {
        try await openCoreIfNeeded().searchMoments(
            query: query, tag: filters.tag, from: SearchRules.fromBound(filters, now: now), to: nil)
    }

    func processingInfo(for id: String) async throws -> ProcessingInfo {
        try await openCoreIfNeeded().processingInfo(meetingId: id)
    }

    #if DEBUG
    func loadSampleSessions() async {
        do {
            _ = try await openCoreIfNeeded()  // creates and migrates the database first
            try DemoData.seed(databaseAt: databaseURL)
            try SessionDemoData.seed(databaseAt: databaseURL)
        } catch {
            errorMessage = String(describing: error)
        }
        await load()
    }

    func clearSessions() async {
        do {
            _ = try await openCoreIfNeeded()
            try DemoData.clear(databaseAt: databaseURL)
        } catch {
            errorMessage = String(describing: error)
        }
        await load()
    }
    #endif
}
