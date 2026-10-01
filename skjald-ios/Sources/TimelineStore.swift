import Foundation

extension TimelineSession: Identifiable {}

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
