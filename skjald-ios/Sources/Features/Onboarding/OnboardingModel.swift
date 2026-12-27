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

/// Everything the first-run screens do. One instance lives for the app's lifetime (it belongs to
/// `OnboardingGate`) because the downloads it starts must carry on after the person has reached Home.
///
/// Three screens: what Skjald is, where the work happens, the microphone. The choice starts the
/// download in the background (the system's, see `BackgroundModelDownloader`); no screen or button waits
/// for it. The calendar, reminders and the watch are asked from Home.
@MainActor
final class OnboardingModel: ObservableObject {
    // MARK: Navigation and permissions
    @Published var screen: FirstRun.Screen = .intro
    /// The card the person has tapped on the choose screen; only Continue makes it the `choice`.
    @Published var selection: FirstRun.Choice?
    /// The saved first-run choice (nil until Continue). Cloud only downloads nothing.
    @Published private(set) var choice: FirstRun.Choice?
    @Published private(set) var microphone: FirstRun.MicrophoneStatus = .notDetermined
    @Published private(set) var busy = false
    /// True while Continue on the choose screen is saving the choice; the button is disabled so a second tap cannot run it twice.
    @Published private(set) var choosing = false
    @Published var toast: OnboardingToast?
    /// The speech model plus the Writer, in MB, for "Downloads about {size}" (0 until the core answered).
    @Published private(set) var downloadMb: Double = 0

    // MARK: Models
    @Published private(set) var speechProvider: FirstRun.TranscriptProvider?
    @Published private(set) var speechModel = ""
    @Published private(set) var outcomeModel = ""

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

    // MARK: Derived state

    var started: Bool { isBackgroundDownloading || startedHere }

    var speechStatus: FirstRun.PartStatus {
        if speechDownloaded { return .ready }
        if speechFailure != nil { return .failed }
        return started ? .downloading : .idle
    }

    var outcomeStatus: FirstRun.PartStatus {
        if choice == .cloudOnly { return .skipped }
        if outcomeDownloaded { return .ready }
        if outcomeFailure != nil { return .failed }
        return started ? .downloading : .idle
    }

    var speechChoice: FirstRun.EngineOption? {
        guard let provider = speechProvider, !speechModel.isEmpty else { return nil }
        return FirstRun.engineOption(provider: provider, model: speechModel)
    }

    /// The speech model's part of the download: its size, from the core's record once it is known.
    var speechPart: FirstRun.InstallPart {
        FirstRun.InstallPart(mb: speechTotalMb > 0 ? speechTotalMb : Double(speechChoice?.sizeMb ?? 0),
                             percent: speechPercent, status: speechStatus)
    }

    /// What the read-only card on the microphone screen shows. Nothing waits for it.
    var downloadState: FirstRun.DownloadState {
        if choice == .cloudOnly { return .notNeeded }
        if speechDownloaded { return .ready }
        if speechFailure != nil { return .paused }
        let part = speechPart
        return .downloading(percent: FirstRun.overallPercent([part]), doneMb: FirstRun.downloadedMb([part]), totalMb: part.mb)
    }

    /// "WHISPER LARGE · 66 OF 547 MB · WI-FI".
    var downloadMeta: String {
        let part = speechPart
        let name = speechProvider.map { FirstRun.speechModelLabel(provider: $0, model: speechModel) } ?? "Speech model"
        return FirstRun.downloadMeta(model: name, doneMb: FirstRun.downloadedMb([part]), totalMb: part.mb)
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

    /// This device's class A to E from its reported memory (the core's `device_class_info`).
    static var deviceClass: FirstRun.DeviceClass? { FirstRun.DeviceClass(letter: deviceClassInfo(ramMib: deviceRamMib).classLetter) }

    /// The language the phone is set to ("da-DK", "en-US"): the phone's language only decides that meetings start as Danish (the
    /// speech model follows the phone's memory, not its language).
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

            // Resume: an earlier run that was not finished returns to the screen it was on. The choice is
            // there only if Continue was pressed, so a relaunch on the choose screen shows nothing selected.
            let saved = core.onboardingStatus()
            let resuming = saved.map { !$0.completed } ?? false
            if let saved, resuming {
                screen = FirstRun.screen(savedStep: Int(saved.currentStep))
                choice = saved.firstRunChoice.flatMap(FirstRun.Choice.init(rawValue:))
            }
            microphone = OnboardingPermissions.microphoneStatus()

            if resuming,
               let provider = saved?.selectedTranscriptProvider.flatMap(FirstRun.TranscriptProvider.init(rawValue:)),
               let model = saved?.selectedTranscriptModel, !model.isEmpty {
                speechProvider = provider
                speechModel = model
            } else {
                speechProvider = recommendedProvider
                speechModel = recommendation.transcriptModel
            }
            if resuming, let model = saved?.selectedSummaryModel, !model.isEmpty {
                outcomeModel = model
            } else {
                outcomeModel = recommendation.summaryModel
            }

            await verifyOnDisk(core: core)
            await measureDownload(core: core)
            loaded = true
            // A download that was running when the app was left carries on in the system's session.
            if choice == .phone, resuming { startDownloads() }
        } catch {
            loadError = Self.describe(error)
        }
    }

    /// "Downloads about {size}": the recommended speech model plus the Writer, from the core's records.
    private func measureDownload(core: SkjaldCore) async {
        var total = 0.0
        if let provider = speechProvider,
           let record = (try? core.speechModels(provider: provider.rawValue))?.first(where: { $0.name == speechModel }) {
            speechTotalMb = max(speechTotalMb, Double(record.sizeMb))
            total += Double(record.sizeMb)
        } else {
            total += Double(speechChoice?.sizeMb ?? 0)
        }
        if let record = (try? await core.builtinModels())?.first(where: { $0.name == outcomeModel }) {
            outcomeTotalMb = max(outcomeTotalMb, Double(record.sizeMb))
            total += Double(record.sizeMb)
        } else {
            total += Double(FirstRun.summaryOption(outcomeModel).sizeMb)
        }
        downloadMb = total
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

    // MARK: Screens

    /// "Get started".
    func getStarted() {
        screen = .choose
        saveProgressNow()
    }

    /// Continue on the choose screen. Only now is the choice written (a relaunch before this shows the
    /// screen again with nothing selected). On this phone starts the background download; Cloud only
    /// downloads nothing and the plan sheet opens later, at the first Done.
    func confirmChoice() {
        guard !choosing, let picked = selection, FirstRun.canContinue(picked), let core else { return }
        choosing = true
        Task {
            await self.applyChoice(picked, core: core)
            self.choosing = false
        }
    }

    /// Saves the choice; "Cloud only" also stores the write-ups mode "cloud_only" in the core, so the first Done opens the
    /// plan sheet and a take waits on the device until there is a plan (nothing is downloaded, nothing is lost).
    private func applyChoice(_ picked: FirstRun.Choice, core: SkjaldCore) async {
        do {
            try await core.onboardingSetFirstRunChoice(choice: picked.rawValue)
        } catch {
            showToast("Could not save your choice", "Please try again.")
            return
        }
        choice = picked
        screen = .microphone
        saveProgressNow()
        if FirstRun.downloadsModels(picked) { startDownloads() }
    }

    /// The microphone screen's Continue / "Check again": asks the system. Both answers go on to Home (its microphone
    /// card asks again on Record); only "Check again" on the denied view, with iOS still saying no, stays.
    func allowMicrophone() async {
        guard !asking else { return }
        asking = true
        busy = true
        defer { asking = false; busy = false }
        let before = microphone
        let granted = await OnboardingPermissions.requestMicrophone()
        microphone = FirstRun.microphoneAnswer(granted)
        if !FirstRun.staysOnDeniedView(before: before, after: microphone) { await finish() }
    }

    /// Back from System Settings: look again, but only after a real refusal (before Skjald has
    /// asked, a look would raise the system prompt out of nowhere).
    func recheckMicrophoneAfterSettings() async {
        guard microphone == .denied, screen == .microphone else { return }
        await allowMicrophone()
    }

    /// "Continue without recording" (after a refusal).
    func later() { Task { await finish() } }

    // MARK: Models

    /// Starts the speech model; the Writer follows once it is in place. Both are the system's background
    /// transfers, so they go on with the phone locked and after Home is reached.
    func startDownloads() {
        guard speechChoice != nil else { return }
        startedHere = true
        isBackgroundDownloading = true
        if speechDownloaded { launchOutcomeDownload() } else { launchSpeechDownload() }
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
            if choice != .cloudOnly { launchOutcomeDownload() }
        }
    }

    private func launchOutcomeDownload() {
        guard !outcomeDownloaded, outcomeTask == nil, !outcomeModel.isEmpty, choice != .cloudOnly, let core else { return }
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

    /// Home's "Retry" on a paused download: loads the model if only Home is up, then tries the stopped part again.
    func retryDownload() async {
        await load()
        startedHere = true
        isBackgroundDownloading = true
        if speechDownloaded {
            launchOutcomeDownload()
        } else {
            launchSpeechDownload(retry: speechFailure != nil)
        }
    }

    /// Reaches Home: saves the choices and finishes. The downloads carry on in the system's session.
    func finish() async {
        guard let core, !opening else { return }
        opening = true
        completing = true
        saveTask?.cancel()
        do {
            let summary: String? = choice == .cloudOnly || outcomeModel.isEmpty ? nil : outcomeModel
            if summary != nil, !outcomeDownloaded, speechDownloaded { launchOutcomeDownload() }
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

    /// The model files change often while downloading; a second's delay is enough.
    private func scheduleSave() {
        guard !completing else { return }
        saveTask?.cancel()
        saveTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 1_000_000_000)
            guard !Task.isCancelled else { return }
            self?.saveProgress()
        }
    }

    /// A screen change is saved at once, so killing the app straight after lands on the same screen.
    private func saveProgressNow() {
        saveTask?.cancel()
        saveProgress()
    }

    private func saveProgress() {
        guard !completing, let core else { return }
        let status = OnboardingStatus(
            version: "1.0",
            completed: false,
            currentStep: UInt8(screen.rawValue),
            parakeet: speechDownloaded ? "downloaded" : "not_downloaded",
            summary: choice == .cloudOnly ? "skipped" : (outcomeDownloaded ? "downloaded" : "not_downloaded"),
            selectedSummaryModel: outcomeModel.isEmpty ? nil : outcomeModel,
            selectedTranscriptProvider: speechProvider?.rawValue,
            selectedTranscriptModel: speechModel.isEmpty ? nil : speechModel,
            firstRunChoice: choice?.rawValue ?? core.onboardingStatus()?.firstRunChoice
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
        speechDownloaded = false
        speechFailure = nil
        switch state {
        case "choose": screen = .choose; selection = nil
        case "choose-phone": screen = .choose; selection = .phone
        case "microphone", "downloading":
            screen = .microphone; choice = .phone; startedHere = true
            speechPercent = 12; speechTotalMb = 547
        case "paused":
            screen = .microphone; choice = .phone; startedHere = true
            speechPercent = 31; speechTotalMb = 547
            speechFailure = "No connection. Check your network and try again."
        case "cloud": screen = .microphone; choice = .cloudOnly
        case "denied": screen = .microphone; choice = .phone; microphone = .denied
        default: screen = .intro
        }
    }
    #endif
}
