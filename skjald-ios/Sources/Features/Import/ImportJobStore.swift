import Foundation

/// Copy and helpers for the non-blocking import (frontend/src/lib/importJob.ts).
enum ImportCopy {
    static func stageLabel(_ stage: String?) -> String {
        guard let stage, !stage.isEmpty else { return "Reading the file where it sits." }
        switch stage {
        case "copying": return "Copying the file"
        case "decoding", "resampling": return "Decoding audio"
        case "vad", "transcribing": return "Transcribing on device"
        case "saving": return "Saving the session"
        default: return stage
        }
    }

    static func percent(_ value: Double?) -> Int {
        guard let value, value.isFinite else { return 0 }
        return max(0, min(100, Int(value.rounded())))
    }

    static func doneLine(name: String, wrote: Bool) -> String {
        wrote ? "\(name) is written up." : "\(name) is imported."
    }

    static func stripExtension(_ filename: String) -> String {
        guard let dot = filename.lastIndex(of: "."), dot != filename.startIndex else { return filename }
        return String(filename[..<dot])
    }

    /// "12 min · 4 MB", or "Transcript · 4 MB" (ImportAudioDialog.formatMeta).
    static func meta(seconds: Double, bytes: UInt64, isTranscript: Bool) -> String {
        let mb = max(1, Int((Double(bytes) / (1024 * 1024)).rounded()))
        let time = isTranscript ? "Transcript" : "\(max(1, Int((seconds / 60).rounded()))) min"
        return "\(time) · \(mb) MB"
    }

    /// Today as `YYYY-MM-DD` in the local time zone (lib/importDate.ts).
    static func localISO(_ date: Date) -> String {
        let c = Calendar.current.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", c.year ?? 0, c.month ?? 0, c.day ?? 0)
    }

    /// The date to send: nil (now, with the real time) when the field shows today, else the day.
    static func dateForCore(_ chosen: Date, today: Date = Date()) -> String? {
        let day = localISO(chosen)
        return day == localISO(today) ? nil : day
    }
}

/// A short failure line shown in the progress row's place (the web app uses a toast).
struct ImportNotice: Equatable {
    let title: String
    let detail: String?
}

/// The import that is running, for the progress row at the top of Home (ImportJobContext.tsx).
/// Survives the sheet that started it. One at a time.
@MainActor
final class ImportJobStore: ObservableObject {
    static let shared = ImportJobStore()

    struct Job: Equatable {
        var name: String
        var step: String
        var percent: Int
    }

    @Published private(set) var job: Job?
    /// "{name} is written up." after the last import finished; cleared after 20 seconds.
    @Published private(set) var doneLine: String?
    @Published private(set) var notice: ImportNotice?
    /// A file another app sent (Open in / Share), waiting to open the sheet.
    @Published var queuedFile: String?
    /// The file the sheet should show on open (taken once by `ImportScreen`).
    @Published private(set) var fileForSheet: String?

    var isRunning: Bool { job != nil }

    // MARK: Wiring (integration sets these)

    /// The core to import with. Integration sets it to the app's one `SkjaldCore` so events reach
    /// `CoreEvents` once. Left nil, the store opens its own handle on the same database file.
    static var coreProvider: (@Sendable () async throws -> SkjaldCore)?
    /// iPhone always writes the outcome; iPad and Mac follow Settings > auto-summary.
    var shouldWriteOutcome: () -> Bool = { true }
    /// A recording is running, starting or stopping: an opened file waits.
    var recordingInProgress: () -> Bool = { false }
    /// Called after the Home timeline should reload.
    var onTimelineChanged: () -> Void = {}

    // MARK: Core

    private var core: SkjaldCore?
    private var eventsTask: Task<Void, Never>?
    private var doneTask: Task<Void, Never>?
    private var noticeTask: Task<Void, Never>?
    private var runTask: Task<Void, Never>?

    private func coreHandle() async throws -> SkjaldCore {
        if let core { return core }
        let opened: SkjaldCore
        if let provider = Self.coreProvider {
            opened = try await provider()
        } else {
            let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            let url = support.appendingPathComponent("SkjaldNative", isDirectory: true)
                .appendingPathComponent("skjald.sqlite")
            opened = try await openCore(dbPath: url.path)
            opened.setEventListener(listener: CoreEvents.shared)
        }
        // Launch sweep: nothing is importing yet, so every leftover inbox copy is stale. Runs
        // before the first file can be accepted, because every accept goes through here.
        opened.importSweepInbox()
        core = opened
        startListening()
        return opened
    }

    private func startListening() {
        guard eventsTask == nil else { return }
        let stream = CoreEvents.shared.stream()
        eventsTask = Task { [weak self] in
            for await event in stream {
                guard event.name == "import-progress" else { continue }
                struct Progress: Decodable { let stage: String?; let progress_percentage: Double? }
                guard let p = event.decode(Progress.self) else { continue }
                await self?.applyProgress(stage: p.stage, percent: p.progress_percentage)
            }
        }
    }

    private func applyProgress(stage: String?, percent: Double?) {
        guard var current = job else { return }
        current.step = ImportCopy.stageLabel(stage)
        current.percent = ImportCopy.percent(percent)
        job = current
    }

    // MARK: Sheet operations

    func validate(path: String) async throws -> ImportFileInfo {
        try await coreHandle().importValidate(path: path)
    }

    /// A file the picker returned (security-scoped): copies it into the import inbox and returns the copy.
    func bringIn(url: URL) async throws -> String {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        return try await coreHandle().importBringIn(path: url.path)
    }

    func tagNames() async -> [String] {
        (try? await coreHandle().importTagNames()) ?? []
    }

    /// The Whisper models on the device, and whether Parakeet is the registered engine (which takes
    /// no model: see `ImportModelChoice`). Empty and false when the core cannot say.
    func speechChoices() async -> (parakeet: Bool, options: [ImportModelOption]) {
        guard let core = try? await coreHandle() else { return (false, []) }
        let parakeet = core.enginesStatus().parakeetLoaded != nil
        let models = (try? core.speechModels(provider: ImportModelChoice.whisperProvider)) ?? []
        let options = models.compactMap { record -> ImportModelOption? in
            guard case .available = record.state else { return nil }
            return ImportModelOption(name: record.name, sizeMB: Int(record.sizeMb))
        }
        return (parakeet, options)
    }

    /// Whether an import started now is sent to Skjald Cloud: Cloud is chosen and connected (the core's effective mode).
    func sendsToCloud() async -> Bool {
        guard let core = try? await coreHandle() else { return false }
        return await core.cloudProcessOn().effective == "cloud"
    }

    func discardInboxFile(_ path: String) {
        Task { if let core = try? await coreHandle() { core.importDiscardInboxFile(path: path) } }
    }

    /// Starts the import under `name` and returns at once; the progress row carries on.
    func begin(_ request: ImportStart, name: String) {
        guard job == nil else { return }
        doneTask?.cancel(); doneLine = nil
        noticeTask?.cancel(); notice = nil
        job = Job(name: name, step: ImportCopy.stageLabel(nil), percent: 0)
        let language = request.language
        runTask = Task { [weak self] in
            guard let self else { return }
            do {
                let core = try await self.coreHandle()
                let result = try await core.importStart(request: request)
                await self.finish(result: result, label: name.isEmpty ? result.title : name, language: language)
            } catch {
                self.fail(error)
            }
        }
    }

    func cancel() {
        guard job != nil else { return }
        Task {
            if let core = try? await coreHandle() { try? core.importCancel() }
        }
        showNotice(ImportNotice(title: "Import cancelled", detail: nil))
    }

    func clearDone() { doneLine = nil }

    // MARK: Completion

    private func finish(result: ImportDone, label: String, language: String?) async {
        onTimelineChanged()
        var wrote = false
        if shouldWriteOutcome() {
            do {
                try await OutcomeActions.current.writeOutcome(result.meetingId, nil)
                wrote = true
            } catch {
                showNotice(ImportNotice(title: "The outcome could not be written", detail: Self.message(error)))
            }
        }
        job = nil
        showDone(ImportCopy.doneLine(name: label, wrote: wrote))
        onTimelineChanged()
    }

    private func fail(_ error: Error) {
        let wasCancelled = notice?.title == "Import cancelled"
        job = nil
        if !wasCancelled {
            showNotice(ImportNotice(title: "Import failed", detail: Self.message(error)))
        }
    }

    private static func message(_ error: Error) -> String {
        if case SkjaldError.Failed(let message) = error { return message }
        return error.localizedDescription
    }

    private func showDone(_ line: String) {
        doneLine = line
        doneTask?.cancel()
        doneTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 20_000_000_000)
            if !Task.isCancelled { self?.doneLine = nil }
        }
    }

    private func showNotice(_ value: ImportNotice) {
        notice = value
        noticeTask?.cancel()
        noticeTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 6_000_000_000)
            if !Task.isCancelled { self?.notice = nil }
        }
    }

    // MARK: Files sent to Skjald (Open in / Share)

    /// Brings a URL another app handed over into the inbox and queues it. Returns a message on failure.
    func accept(url: URL) async {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let path = try await coreHandle().importAcceptOpenedFile(path: url.path)
            if let previous = queuedFile, previous != path { discardInboxFile(previous) }
            queuedFile = path
            evaluateQueue()
        } catch {
            showNotice(ImportNotice(
                title: "Skjald could not take that file",
                detail: "Send an audio or video recording, or a text transcript."
            ))
        }
    }

    /// Opens the sheet when nothing is running, otherwise says it waits (lib/openedFile.ts).
    /// Returns true when the caller should present the import sheet.
    @discardableResult
    func evaluateQueue() -> Bool {
        guard let path = queuedFile else { return false }
        let recording = recordingInProgress()
        let importing = isRunning
        if recording || importing {
            let line = recording
                ? "Your file is ready. It opens when this recording is done."
                : "Your file is ready. It opens when the current import is done."
            if notice?.title != line { showNotice(ImportNotice(title: line, detail: nil)) }
            return false
        }
        fileForSheet = path
        queuedFile = nil
        presentRequested = true
        return true
    }

    /// Set when a queued file is ready and the sheet should open; the modifier presents it.
    @Published var presentRequested = false

    func takeFileForSheet() -> String? {
        defer { fileForSheet = nil }
        return fileForSheet
    }
}
