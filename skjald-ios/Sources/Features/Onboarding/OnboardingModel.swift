import Foundation
import SwiftUI
import UIKit

/// A message in the glass card the web shows with `toast.error(...)` (sonner, styled in
/// app/layout.tsx).
struct OnboardingToast: Equatable, Identifiable {
    let id = UUID()
    let title: String
    let description: String?
}

/// Which calendar a sign-in button is for.
enum OnboardingCalendarProvider {
    case google, outlook

    var displayName: String { self == .google ? "Google" : "Outlook" }
}

/// Everything the first-run screens do. One instance lives for the app's lifetime (it belongs to
/// `OnboardingGate`) because the downloads it starts must carry on after the person taps
/// "Open Skjald": the language model may still be arriving then, in the background.
///
/// It is the native counterpart of `contexts/OnboardingContext.tsx` plus the two step components'
/// local state.
@MainActor
final class OnboardingModel: ObservableObject {
    enum Step: Equatable { case welcome, install }

    // MARK: Navigation and permissions
    @Published var step: Step = .welcome
    @Published var stage: FirstRun.WelcomeStage = .intro
    @Published private(set) var microphone: FirstRun.MicrophoneStatus = .notDetermined
    @Published private(set) var busy = false
    @Published var toast: OnboardingToast?

    // MARK: Models
    @Published private(set) var speechProvider: FirstRun.TranscriptProvider?
    @Published private(set) var speechModel = ""
    @Published private(set) var outcomeModel = ""
    @Published private(set) var recommendedSpeechProvider: FirstRun.TranscriptProvider?
    @Published private(set) var recommendedSpeechModel = ""
    @Published private(set) var recommendedOutcomeModel = ""
    /// The web has a switch for "Write outcomes on this device" on desktops only; a phone always
    /// takes the recommendation, so this stays false here. Kept because the status file records it.
    @Published private(set) var outcomeSkipped = false

    @Published private(set) var speechDownloaded = false
    @Published private(set) var outcomeDownloaded = false
    @Published private(set) var speechPercent: Double = 0
    @Published private(set) var outcomePercent: Double = 0
    @Published private(set) var speechTotalMb: Double = 0
    @Published private(set) var outcomeTotalMb: Double = 0
    @Published private(set) var speechFailure: String?
    @Published private(set) var outcomeFailure: String?
    @Published private(set) var startedHere = false
    @Published private(set) var isBackgroundDownloading = false
    @Published private(set) var opening = false
    @Published private(set) var loadError: String?

    // MARK: Wiring
    /// Opens (or returns) the core. The shell replaces this with its own handle; the default opens
    /// the same database file the Home list uses.
    var coreProvider: () async throws -> SkjaldCore = { try await OnboardingModel.defaultCore() }

    /// Signs in to Google or Outlook Calendar. The OAuth flow belongs to the settings workstream
    /// (calendar connections); until the shell wires it, the buttons say so.
    var connectCalendar: (OnboardingCalendarProvider) async throws -> Void = { _ in
        throw OnboardingError.message("Calendar sign-in is not available in this build yet.")
    }

    /// Called once onboarding is saved as complete.
    var onFinished: () -> Void = {}

    /// Set by the screen that is showing: closes it (sheet or full-screen cover).
    var onFinishedDismiss: () -> Void = {}

    let device: FirstRun.OnboardingDevice = UIDevice.current.userInterfaceIdiom == .pad ? .ipad : .iphone

    private var core: SkjaldCore?
    private var loaded = false
    private var completing = false
    private var events: Task<Void, Never>?
    private var speechTask: Task<Void, Never>?
    private var outcomeTask: Task<Void, Never>?
    private var asking = false

    enum OnboardingError: Error, CustomStringConvertible {
        case message(String)
        var description: String {
            if case .message(let text) = self { return text }
            return ""
        }
    }

    // MARK: Derived state (the web's InstallStep body)

    var started: Bool { isBackgroundDownloading || startedHere }

    var speechStatus: FirstRun.PartStatus {
        if speechDownloaded { return .ready }
        if speechFailure != nil { return .failed }
        return started ? .downloading : .idle
    }

    var outcomeStatus: FirstRun.PartStatus {
        if outcomeSkipped { return .skipped }
        if outcomeDownloaded { return .ready }
        if outcomeFailure != nil { return .failed }
        return started ? .downloading : .idle
    }

    var speechChoice: FirstRun.EngineOption? {
        guard let provider = speechProvider, !speechModel.isEmpty else { return nil }
        return FirstRun.engineOption(provider: provider, model: speechModel)
    }

    var parts: [FirstRun.InstallPart] {
        let outcome = outcomeModel.isEmpty ? nil : FirstRun.summaryOption(outcomeModel)
        return [
            FirstRun.InstallPart(mb: speechTotalMb > 0 ? speechTotalMb : Double(speechChoice?.sizeMb ?? 0),
                                 percent: speechPercent, status: speechStatus),
            FirstRun.InstallPart(mb: outcomeTotalMb > 0 ? outcomeTotalMb : Double(outcome?.sizeMb ?? 0),
                                 percent: outcomePercent, status: outcomeStatus),
        ]
    }

    var phase: FirstRun.InstallPhase {
        FirstRun.installPhase(started: started, speech: speechStatus, outcome: outcomeStatus)
    }

    var percent: Int { phase == .ready ? 100 : FirstRun.overallPercent(parts) }

    var canStart: Bool {
        speechChoice != nil && (outcomeSkipped || !outcomeModel.isEmpty)
    }

    // MARK: Loading

    private static var sharedCore: Task<SkjaldCore, Error>?

    /// The core on the file the Home list uses (`TimelineStore.databaseURL`).
    static func defaultCore() async throws -> SkjaldCore {
        if let existing = sharedCore { return try await existing.value }
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let path = support.appendingPathComponent("SkjaldNative", isDirectory: true)
            .appendingPathComponent("skjald.sqlite").path
        let task = Task { try await openCore(dbPath: path) }
        sharedCore = task
        return try await task.value
    }

    static var deviceRamMib: UInt64 { ProcessInfo.processInfo.physicalMemory / 1_048_576 }

    /// The language the phone is set to ("da-DK", "en-US"): a Danish phone gets the model that reads Danish well, and
    /// meetings start as Danish.
    static var phoneLanguage: String { Locale.preferredLanguages.first ?? "en" }
    static var phoneIsDanish: Bool { phoneLanguage.lowercased().hasPrefix("da") }

    /// Reads the saved status and the recommendation, and checks what is already on disk. Safe to
    /// call again; it only loads once.
    func load() async {
        guard !loaded else { return }
        do {
            let core = try await coreProvider()
            self.core = core
            core.setEventListener(listener: CoreEvents.shared)
            startListening()

            let recommendation = recommendedModelsForLanguage(ramMib: Self.deviceRamMib, language: Self.phoneLanguage)
            let recommendedProvider = FirstRun.TranscriptProvider(rawValue: recommendation.transcriptProvider) ?? .localWhisper
            recommendedSpeechProvider = recommendedProvider
            recommendedSpeechModel = recommendation.transcriptModel
            recommendedOutcomeModel = recommendation.summaryModel

            // Resume: an earlier run that was not finished carries its step and choices over.
            let saved = core.onboardingStatus()
            if let saved, !saved.completed {
                step = saved.currentStep > 1 ? .install : .welcome
                outcomeSkipped = saved.summary == "skipped"
            }
            if let provider = saved.flatMap({ $0.selectedTranscriptProvider }).flatMap(FirstRun.TranscriptProvider.init(rawValue:)),
               let model = saved?.selectedTranscriptModel, !model.isEmpty, saved?.completed == false {
                speechProvider = provider
                speechModel = model
            } else {
                speechProvider = recommendedProvider
                speechModel = recommendation.transcriptModel
            }
            if outcomeSkipped {
                outcomeModel = ""
            } else if let model = saved?.selectedSummaryModel, !model.isEmpty, saved?.completed == false {
                outcomeModel = model
            } else {
                outcomeModel = recommendation.summaryModel
            }

            await verifyOnDisk(core: core)
            loaded = true
        } catch {
            loadError = Self.describe(error)
        }
    }

    /// The models are checked on disk, not trusted from the saved file; a download that was still
    /// running when the screen was reopened counts as started.
    private func verifyOnDisk(core: SkjaldCore) async {
        if let provider = speechProvider, !speechModel.isEmpty {
            speechDownloaded = core.speechModelReady(provider: provider.rawValue, name: speechModel)
            if let models = try? core.speechModels(provider: provider.rawValue),
               let record = models.first(where: { $0.name == speechModel }) {
                if case .downloading(let p) = record.state {
                    isBackgroundDownloading = true
                    speechPercent = Double(p)
                }
            }
        }
        if !outcomeModel.isEmpty {
            outcomeDownloaded = (try? await core.builtinModelReady(name: outcomeModel, refresh: true)) ?? false
            if let models = try? await core.builtinModels(),
               let record = models.first(where: { $0.name == outcomeModel }) {
                if case .downloading(let p) = record.state {
                    isBackgroundDownloading = true
                    outcomePercent = Double(p)
                }
            }
        }
    }

    // MARK: Events (download progress)

    private struct WhisperProgress: Decodable { let modelName: String; let progress: Double }
    private struct ModelNamed: Decodable { let modelName: String }
    private struct ModelError: Decodable { let modelName: String; let error: String }
    private struct ParakeetProgress: Decodable {
        let modelName: String
        let progress: Double
        let totalMb: Double?
        let status: String?
        enum CodingKeys: String, CodingKey {
            case modelName, progress, status
            case totalMb = "total_mb"
        }
    }
    private struct BuiltinProgress: Decodable {
        let model: String
        let progress: Double
        let totalMb: Double?
        let status: String
        let error: String?
        enum CodingKeys: String, CodingKey {
            case model, progress, status, error
            case totalMb = "total_mb"
        }
    }

    private func startListening() {
        guard events == nil else { return }
        events = Task { [weak self] in
            for await event in CoreEvents.shared.stream() {
                guard let self else { return }
                self.handle(event)
            }
        }
    }

    /// The same handlers the web's context and `useDownloadFailures` register.
    private func handle(_ event: CoreEvent) {
        switch event.name {
        case "model-download-progress":
            guard speechProvider == .localWhisper, let p = event.decode(WhisperProgress.self), p.modelName == speechModel else { return }
            speechFailure = nil
            speechPercent = p.progress
            if p.progress >= 100 { speechDownloaded = true }
        case "model-download-complete":
            guard speechProvider == .localWhisper, let p = event.decode(ModelNamed.self), p.modelName == speechModel else { return }
            speechDownloaded = true
            speechPercent = 100
        case "model-download-error", "parakeet-model-download-error":
            guard let p = event.decode(ModelError.self), p.modelName == speechModel else { return }
            speechFailure = FirstRun.categorizeDownloadError(p.error)
        case "parakeet-model-download-progress":
            guard speechProvider == .parakeet, let p = event.decode(ParakeetProgress.self), p.modelName == speechModel else { return }
            if p.status == "cancelled" {
                isBackgroundDownloading = false
                speechDownloaded = false
                speechPercent = 0
                speechTotalMb = 0
                speechFailure = "Download cancelled"
                return
            }
            speechFailure = nil
            speechPercent = p.progress
            speechTotalMb = p.totalMb ?? 0
            if p.status == "completed" || p.progress >= 100 { speechDownloaded = true }
        case "parakeet-model-download-complete":
            guard speechProvider == .parakeet, let p = event.decode(ModelNamed.self), p.modelName == speechModel else { return }
            speechDownloaded = true
            speechPercent = 100
        case "builtin-ai-download-progress":
            guard let p = event.decode(BuiltinProgress.self), p.model == outcomeModel else { return }
            switch p.status {
            case "error":
                outcomeFailure = FirstRun.categorizeDownloadError(p.error ?? "Download failed")
            case "cancelled":
                outcomeFailure = "Download cancelled"
            default:
                outcomeFailure = nil
                outcomePercent = p.progress
                outcomeTotalMb = p.totalMb ?? 0
                if p.status == "completed" || p.progress >= 100 { outcomeDownloaded = true }
            }
        default:
            break
        }
        if speechDownloaded || outcomeDownloaded { scheduleSave() }
    }

    // MARK: Step 1: what Skjald is, microphone, calendar, reminders

    func goToMicrophone() { stage = .microphone }

    /// "Not now" on the first two screens, or "Continue without recording": straight to the
    /// download, without recording.
    func skipToInstall() {
        goToInstall()
    }

    private func goToInstall() {
        step = .install
        scheduleSave()
    }

    /// "Allow microphone" / "Check again": asks the system. Also what runs when the person comes
    /// back from Settings after a refusal.
    func allowMicrophone() async {
        guard !asking else { return }
        asking = true
        busy = true
        defer { asking = false; busy = false }
        let granted = await OnboardingPermissions.requestMicrophone()
        microphone = FirstRun.microphoneAnswer(granted)
        if microphone == .authorized { stage = .calendar }
    }

    /// Back from System Settings: look again, but only after a real refusal (before Skjald has
    /// asked, a look would raise the system prompt out of nowhere).
    func recheckMicrophoneAfterSettings() async {
        guard microphone == .denied else { return }
        await allowMicrophone()
    }

    func connectAppleCalendar() async {
        busy = true
        defer { busy = false }
        let state = await OnboardingPermissions.requestCalendar()
        if state == .authorized {
            stage = .notifications
        } else {
            showToast("Skjald cannot read your calendars",
                      OnboardingPermissions.calendarProblem(state, device: device) ?? "Access was not given.")
        }
    }

    func connect(_ provider: OnboardingCalendarProvider) async {
        busy = true
        defer { busy = false }
        do {
            try await connectCalendar(provider)
            stage = .notifications
        } catch {
            showToast("Could not connect \(provider.displayName) Calendar", Self.describe(error))
        }
    }

    func skipCalendar() { stage = .notifications }

    /// Explain first, then let the system ask.
    func turnOnReminders() async {
        busy = true
        _ = await OnboardingPermissions.requestNotifications()
        busy = false
        afterReminders()
    }

    func skipReminders() { afterReminders() }

    /// The watch screen while an Apple Watch is paired, else on to the model download.
    private func afterReminders() {
        if let next = FirstRun.stageAfterReminders(watchPaired: WatchState.shared.status.visible) {
            stage = next
        } else {
            goToInstall()
        }
    }

    /// Either button on the watch screen: Skjald is installed on the watch by the Watch app, so both go on.
    func finishWatch() { goToInstall() }

    // MARK: Step 2: models

    /// "Download and continue".
    func start() {
        guard speechChoice != nil else { return }
        startedHere = true
        isBackgroundDownloading = true
        launchSpeechDownload()
        if !outcomeSkipped { launchOutcomeDownload() }
        scheduleSave()
    }

    private func launchSpeechDownload(retry: Bool = false) {
        guard !speechDownloaded, speechTask == nil, let provider = speechProvider, !speechModel.isEmpty, let core else { return }
        let model = speechModel
        speechFailure = nil
        speechTask = Task { [weak self] in
            do {
                if retry {
                    try await core.retrySpeechModelDownload(provider: provider.rawValue, name: model)
                } else {
                    try await core.downloadSpeechModel(provider: provider.rawValue, name: model)
                }
                self?.speechFinished(model: model, error: nil)
            } catch {
                self?.speechFinished(model: model, error: error)
            }
        }
    }

    private func speechFinished(model: String, error: Error?) {
        speechTask = nil
        guard model == speechModel else { return }
        if let error {
            let message = Self.describe(error)
            if message.hasPrefix("CANCELLED") {
                startedHere = false
                isBackgroundDownloading = false
                speechPercent = 0
            } else if message.contains("already in progress") {
                // Another download of this model is running; its events carry on.
            } else {
                speechFailure = FirstRun.categorizeDownloadError(message)
            }
        } else {
            speechDownloaded = true
            speechPercent = 100
            speechFailure = nil
            scheduleSave()
        }
    }

    private func launchOutcomeDownload() {
        guard !outcomeDownloaded, outcomeTask == nil, !outcomeModel.isEmpty, let core else { return }
        let model = outcomeModel
        outcomeFailure = nil
        outcomeTask = Task { [weak self] in
            do {
                try await core.downloadBuiltinModel(name: model)
                self?.outcomeFinished(model: model, error: nil)
            } catch {
                self?.outcomeFinished(model: model, error: error)
            }
        }
    }

    private func outcomeFinished(model: String, error: Error?) {
        outcomeTask = nil
        guard model == outcomeModel else { return }
        if let error {
            let message = Self.describe(error)
            if message.hasPrefix("CANCELLED") || message.contains("already in progress") { return }
            outcomeFailure = FirstRun.categorizeDownloadError(message)
        } else {
            outcomeDownloaded = true
            outcomePercent = 100
            outcomeFailure = nil
            scheduleSave()
        }
    }

    /// "Try again" on a failed speech model.
    func retrySpeech() {
        startedHere = true
        isBackgroundDownloading = true
        launchSpeechDownload(retry: true)
    }

    /// "Try again" on the Writer row.
    func retryOutcome() {
        launchOutcomeDownload()
    }

    /// "Open Skjald": saves the choices and finishes. The downloads carry on in the core.
    func open() async {
        guard let core, !opening else { return }
        opening = true
        completing = true
        saveTask?.cancel()
        do {
            let summary: String? = outcomeSkipped || outcomeModel.isEmpty ? nil : outcomeModel
            // An outcome model that is not in yet is requested now, so it keeps downloading after
            // the screen is gone.
            if summary != nil, !outcomeDownloaded { launchOutcomeDownload() }
            // A Danish phone: meetings start as Danish (Settings > Language can change it).
            if Self.phoneIsDanish, core.spokenLanguage() == "auto" { try? core.setSpokenLanguage(language: "da") }
            try await core.completeOnboarding(
                summaryModel: summary,
                transcriptProvider: speechProvider?.rawValue,
                transcriptModel: speechModel.isEmpty ? nil : speechModel,
                deviceRamMib: Self.deviceRamMib
            )
            // A partner build has Danish speech recognition in the app: a Danish phone uses it from the first recording.
            if Self.phoneIsDanish, BundledHviske.isInBuild {
                BundledHviske.link(core: core)
                let status = core.enginesHviskeStatus()
                // Loading it takes a few seconds: not while the person waits to get into the app.
                if status.installed { Task { try? await core.enginesChoose(provider: "hviske", model: status.model) } }
            }
            onFinished()
            onFinishedDismiss()
        } catch {
            completing = false
            opening = false
            showToast("Could not finish setup", "Please try again.")
        }
    }

    // MARK: Saving progress

    private var saveTask: Task<Void, Never>?

    /// The web saves the step and the choices a second after they change.
    private func scheduleSave() {
        guard !completing else { return }
        saveTask?.cancel()
        saveTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 1_000_000_000)
            guard !Task.isCancelled else { return }
            self?.saveProgress()
        }
    }

    private func saveProgress() {
        guard !completing, let core else { return }
        let status = OnboardingStatus(
            version: "1.0",
            completed: false,
            currentStep: step == .welcome ? 1 : 2,
            parakeet: speechDownloaded ? "downloaded" : "not_downloaded",
            summary: outcomeSkipped ? "skipped" : (outcomeDownloaded ? "downloaded" : "not_downloaded"),
            selectedSummaryModel: outcomeModel.isEmpty ? nil : outcomeModel,
            selectedTranscriptProvider: speechProvider?.rawValue,
            selectedTranscriptModel: speechModel.isEmpty ? nil : speechModel
        )
        try? core.saveOnboardingStatus(status: status)
    }

    // MARK: Toast

    private var toastTask: Task<Void, Never>?

    func showToast(_ title: String, _ description: String?) {
        let message = OnboardingToast(title: title, description: description)
        toast = message
        toastTask?.cancel()
        toastTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            guard !Task.isCancelled else { return }
            if self?.toast?.id == message.id { self?.toast = nil }
        }
    }

    /// The message inside a core error, else the error's own description.
    static func describe(_ error: Error) -> String {
        if let failure = error as? SkjaldError, case .Failed(let message) = failure { return message }
        if let known = error as? OnboardingError { return known.description }
        return error.localizedDescription
    }

    #if DEBUG
    /// Screenshot tooling only (see `debugPreview`).
    func debugApply(_ state: String) {
        outcomeSkipped = false
        switch state {
        case "microphone": step = .welcome; stage = .microphone
        case "calendar": step = .welcome; stage = .calendar
        case "notifications": step = .welcome; stage = .notifications
        case "watch": step = .welcome; stage = .watch
        case "denied": step = .welcome; stage = .microphone; microphone = .denied
        case "install": step = .install
        case "downloading":
            step = .install; startedHere = true
            speechPercent = 42; speechTotalMb = 574; outcomePercent = 8; outcomeTotalMb = 1100
        case "speech-ready":
            step = .install; startedHere = true; speechDownloaded = true
            speechPercent = 100; speechTotalMb = 574; outcomePercent = 35; outcomeTotalMb = 1100
        case "failed":
            step = .install; startedHere = true
            speechPercent = 31; speechTotalMb = 574
            speechFailure = "No connection. Check your network and try again."
        case "ready":
            step = .install; startedHere = true; speechDownloaded = true; outcomeDownloaded = true
            speechPercent = 100; outcomePercent = 100; speechTotalMb = 574; outcomeTotalMb = 1100
        default: step = .welcome; stage = .intro
        }
    }
    #endif
}
