import Foundation

/// The namespace for the first-run rules and copy (keeps these generic names out of the app module).
enum FirstRun {

    // Everything that decides what the first-run screens say (design handoff, iOS review v2, screens
    // 2a, 2d and 2b). Foundation only, so it can be compiled and tested without UIKit
    // (scripts/test-onboarding-logic.sh).

    /// iPhone or iPad: the two devices this app runs on. (The web also has "mac" and "other"; they
    /// have no native counterpart.)
    enum OnboardingDevice: Equatable {
        case iphone
        case ipad

        /// "iPhone", "iPad".
        var name: String { self == .iphone ? "iPhone" : "iPad" }
        /// The word in running copy: "phone", "iPad".
        var word: String { self == .iphone ? "phone" : "iPad" }
    }

    // MARK: - Screens

    /// The three screens, in order: what Skjald is (2a), where the work happens (2d), the microphone
    /// (2b). The raw value is the step saved in the status file, so a relaunch returns to the screen
    /// the person was on. Nothing else is asked: the calendar, reminders and the watch are offered
    /// from Home, and the model download runs in the background.
    enum Screen: Int, CaseIterable, Equatable {
        case intro = 1, choose = 2, microphone = 3
    }

    /// Where a relaunch lands, from the saved step: an unknown or unsaved step is the start.
    static func screen(savedStep: Int?) -> Screen {
        guard let step = savedStep else { return .intro }
        if step >= Screen.microphone.rawValue { return .microphone }
        return Screen(rawValue: step) ?? .intro
    }

    // MARK: - Welcome (2a) and the microphone (2b)

    struct WelcomePoint: Equatable {
        let n: String
        let text: String
    }

    struct WelcomeCopy: Equatable {
        struct Screen: Equatable {
            let title: String
            let body: String
        }

        let title: String
        let body: String
        let points: [WelcomePoint]
        /// The one button. There is nothing to decline yet, so there is no "Not now".
        let getStarted: String
        /// The mono line under it; drawn uppercase.
        let promise: String
        let microphone: Screen
        /// The microphone screen's one button. App Review 5.1.1(iv): before a system permission prompt the button is a
        /// neutral "Continue" that always leads to the prompt, with no custom "Allow ..." wording and no "Not now" / "Later".
        let continueLabel: String
    }

    /// iPhone and iPad record the room only, so their first point says "the room" and nothing about calls.
    /// `cloudOffered` is `PlanConfig.cloudPlansForSale`: with the "Skjald Cloud only" card on the next screen, "Nothing uploaded"
    /// would not hold for every choice, so the promise says when audio leaves the device. The line says "No account needed",
    /// never "No account": an account is optional, and a person who signs in to Skjald Cloud has one.
    static func welcomeCopy(_ device: OnboardingDevice, cloudOffered: Bool = false) -> WelcomeCopy {
        let word = device.word
        return WelcomeCopy(
            title: "Meetings, remembered. On your \(word) only.",
            body: "Press Record in the room. Skjald listens in any language and writes what was decided, who does what, and what was left open.",
            points: [
                WelcomePoint(n: "01", text: "Record the room"),
                WelcomePoint(n: "02", text: "Read the outcome, ask it anything"),
                WelcomePoint(n: "03", text: "Send it where your work lives"),
            ],
            getStarted: "Get started",
            promise: cloudOffered ? "No account needed \u{00B7} Uploaded only if you choose Cloud" : "No account needed \u{00B7} Nothing uploaded",
            microphone: WelcomeCopy.Screen(
                title: "One permission: the microphone.",
                body: "Only while you record. Audio is transcribed on this \(word) and never leaves it unless you choose Skjald Cloud."
            ),
            continueLabel: "Continue"
        )
    }

    /// The microphone as the first screen sees it.
    enum MicrophoneStatus: Equatable {
        case notDetermined
        case authorized
        case denied
    }

    /// Which microphone screen shows: the ask, or the plain explanation after a refusal.
    enum WelcomeView: Equatable {
        case ask
        case denied
    }

    static func welcomeView(microphone: MicrophoneStatus) -> WelcomeView {
        microphone == .denied ? .denied : .ask
    }

    /// The system answers the microphone request with a boolean; anything else is a refusal.
    static func microphoneAnswer(_ granted: Bool?) -> MicrophoneStatus {
        granted == true ? .authorized : .denied
    }

    /// After the system has answered, both answers go to Home (Home's microphone card asks again
    /// when the person presses Record). Only "Check again" on the denied view, when iOS still says
    /// no, stays where it is: there is nothing new to show.
    static func staysOnDeniedView(before: MicrophoneStatus, after: MicrophoneStatus) -> Bool {
        before == .denied && after == .denied
    }

    struct DeniedCopy: Equatable {
        enum ActionKind: Equatable { case ask, openSettings, recheck }

        let title: String
        let body: String
        let pathLabel: String
        let path: String
        let actionKind: ActionKind
        let actionLabel: String
        let skip: String
    }

    /// After a refusal the iPhone and iPad (like the web's non-Mac) look again once the person is
    /// back: "Check again". Before Skjald has ever asked it asks.
    static func deniedCopy(_ device: OnboardingDevice, asked: Bool) -> DeniedCopy {
        DeniedCopy(
            title: "Skjald cannot hear anything.",
            body: "Microphone access is off, so there is nothing for Skjald to record. Everything else \u{2014} saved sessions, search, export \u{2014} still works.",
            pathLabel: "Where to turn it on",
            path: "Settings \u{2192} Skjald \u{2192} Microphone",
            actionKind: asked ? .recheck : .ask,
            actionLabel: asked ? "Check again" : "Continue",
            skip: "Continue without recording"
        )
    }

    // MARK: - Where the work happens (2d)

    /// The first-run choice, as the core stores it (`OnboardingStatus.firstRunChoice`).
    enum Choice: String, Equatable, CaseIterable {
        /// Models on this device, downloaded in the background. Free.
        case phone
        /// No download; write-ups in Skjald Cloud once there is a plan. Recordings wait on the device until then.
        case cloudOnly = "cloud_only"
    }

    struct ChoiceOption: Equatable {
        let choice: Choice
        let title: String
        /// The cyan mono tag at the right: "FREE", "FROM 49 KR/MO"; nothing while the store has not answered.
        let tag: String?
        let body: String
    }

    struct ChoiceCopy: Equatable {
        let title: String
        let lede: String
        let options: [ChoiceOption]
        /// The dim line under the cards.
        let hint: String
        let continueLabel: String
    }

    /// Why a phone with less memory starts with the small speech model, said plainly at first run. `deviceMib` is the memory
    /// the device reports; nil, or 5 GiB and up (a "6 GB" phone), says nothing. The tiers are the core's
    /// (`recommend_ios_transcript_engine`), the sizes are said as marketed ("4 GB").
    static func memoryNote(_ device: OnboardingDevice, deviceMib: UInt64?) -> String? {
        guard let deviceMib, deviceMib < 5 * 1024 else { return nil }
        let gb = ModelDownloadRules.deviceGb(reportedMib: deviceMib)
        if deviceMib <= 3 * 1024 {
            return "This \(device.word) has \(gb) GB of memory, so it starts with the small speech model. Transcription can be slow, and a long meeting may stop."
        }
        return "This \(device.word) has \(gb) GB of memory, so it starts with the small speech model. The large one is under Settings, Models."
    }

    /// The device class from the core (`device_class_info`, classes A to E by reported memory): D and E are too small to
    /// process meetings on the device well, and say so plainly. They carry on on the phone; Cloud is offered to them
    /// only once plans are for sale.
    enum DeviceClass: String, Equatable {
        case a = "A", b = "B", c = "C", d = "D", e = "E"

        init?(letter: String) { self.init(rawValue: letter.uppercased()) }

        /// Class D or E.
        var isWeak: Bool { self == .d || self == .e }
    }

    /// Whether first run shows the "Skjald Cloud only" card: only when plans are for sale (`PlanConfig.cloudPlansForSale`),
    /// on every device class. A weak device is not steered to a plan sheet with nothing to buy (CTO, 26 Dec 2026).
    static func cloudCardShown(cloudPlansForSale: Bool, deviceClass: DeviceClass?) -> Bool {
        cloudPlansForSale
    }

    /// What a weak device is told on the "On this phone" card instead of the memory note: it still records and imports,
    /// but the live transcript and write-up are not promised. Skjald Cloud is named only when it is offered. nil on any
    /// other class.
    static func weakDeviceNote(_ device: OnboardingDevice, deviceClass: DeviceClass?, deviceMib: UInt64?, cloudOffered: Bool = true) -> String? {
        guard let deviceClass, deviceClass.isWeak else { return nil }
        let size = deviceMib.map { " (\(ModelDownloadRules.deviceGb(reportedMib: $0)) GB)" } ?? ""
        let rest = cloudOffered ? "It can record and import, and Skjald Cloud does the rest." : "It can record and import, but writing up a meeting here may be slow, and a long one may stop."
        return "This \(device.word)'s memory\(size) is too small to write up meetings on itself. \(rest)"
    }

    /// `downloadMb` is the recommended speech model plus the Writer, from the core's model records (0 when
    /// unknown). `cloudPrice` is the store's localized price of Cloud 39, or nil until it has answered.
    /// `cloudOffered` is `PlanConfig.cloudPlansForSale`: off, the "Skjald Cloud only" card is not shown at all, so first
    /// run offers only "On this phone" and says nothing about Cloud or its price (CTO, 10 Dec 2026).
    static func chooseCopy(_ device: OnboardingDevice, downloadMb: Double, cloudPrice: String?, cloudOffered: Bool = true, deviceMib: UInt64? = nil, deviceClass: DeviceClass? = nil) -> ChoiceCopy {
        let word = device.word
        let size = formatMb(downloadMb)
        var download = size.isEmpty ? "Downloads the models in the background." : "Downloads about \(size) of models in the background."
        let isWeak = deviceClass?.isWeak ?? false
        if let note = weakDeviceNote(device, deviceClass: deviceClass, deviceMib: deviceMib, cloudOffered: cloudOffered) ?? memoryNote(device, deviceMib: deviceMib) { download += " " + note }
        let cloudBody = isWeak
            ? "No download. This \(word) is too small to write up meetings itself, so Skjald Cloud does it. Audio is uploaded, written up, then deleted. Needs a Skjald Cloud plan."
            : "No download. Faster write-ups on any phone. Audio is uploaded, written up, then deleted. Needs a Skjald Cloud plan."
        let showCloud = cloudCardShown(cloudPlansForSale: cloudOffered, deviceClass: deviceClass)
        return ChoiceCopy(
            title: "Where should Skjald do the work?",
            lede: "You can change this any time in Settings, or per meeting.",
            options: [
                ChoiceOption(
                    choice: .phone,
                    title: "On this \(word)",
                    tag: "Free",
                    body: "Nothing leaves the \(word). Works offline. \(download)"
                ),
                ChoiceOption(
                    choice: .cloudOnly,
                    title: "Skjald Cloud only",
                    tag: priceTag(cloudPrice),
                    body: cloudBody
                ),
            ].filter { showCloud || $0.choice != .cloudOnly },
            hint: "Nothing is chosen for you. Pick one to continue.",
            continueLabel: "Continue"
        )
    }

    /// "FROM 49,00 KR./MO" from StoreKit's `displayPrice`; nothing while there is no price (drawn uppercase).
    static func priceTag(_ displayPrice: String?) -> String? {
        guard let price = displayPrice?.trimmingCharacters(in: .whitespacesAndNewlines), !price.isEmpty else { return nil }
        return "From \(price)/mo"
    }

    /// Continue stays disabled until a card is picked. Nothing is chosen for the person.
    static func canContinue(_ choice: Choice?) -> Bool { choice != nil }

    /// Only "On this phone" downloads anything; Cloud only downloads nothing (Settings > Models offers it later).
    static func downloadsModels(_ choice: Choice) -> Bool { choice == .phone }

    // MARK: - Models

    enum TranscriptProvider: String, Equatable {
        case parakeet
        case localWhisper
    }

    struct EngineOption: Equatable {
        let provider: TranscriptProvider
        let model: String
        let name: String
        let description: String
        let sizeMb: Int
    }

    static let defaultWhisperModel = "large-v3-turbo"
    static let defaultParakeetModel = "parakeet-tdt-0.6b-v3-int8"

    /// The speech models the core may recommend, with their sizes as a fallback when the core's
    /// records are not at hand.
    static let engineOptions: [EngineOption] = [
        EngineOption(provider: .localWhisper, model: defaultWhisperModel, name: "Whisper large-v3-turbo",
                     description: "The most accurate transcription available, running fully on this device.", sizeMb: 1600),
        EngineOption(provider: .parakeet, model: defaultParakeetModel, name: "Parakeet",
                     description: "Fast, real-time transcription that runs well on any hardware, including CPU-only machines.", sizeMb: 670),
        EngineOption(provider: .localWhisper, model: "large-v3-turbo-q5_0", name: "Whisper large-v3-turbo (compact)",
                     description: "Near the full model's accuracy in a third of the size. Reads Danish and other languages well.", sizeMb: 547),
        EngineOption(provider: .localWhisper, model: "small-q5_1", name: "Whisper small (compact)",
                     description: "The smallest Whisper worth using; for phones with less memory.", sizeMb: 181),
        EngineOption(provider: .localWhisper, model: "large-v3", name: "Whisper large-v3",
                     description: "Full precision, highest possible accuracy. Slower and larger than the default.", sizeMb: 2900),
        EngineOption(provider: .localWhisper, model: "medium-q5_0", name: "Whisper medium",
                     description: "Balanced accuracy and speed, with a smaller download.", sizeMb: 514),
        EngineOption(provider: .localWhisper, model: "small", name: "Whisper small",
                     description: "The fastest local option, with good quality for quick transcription.", sizeMb: 466),
    ]

    struct SummaryOption: Equatable {
        let model: String
        let name: String
        let description: String
        let sizeMb: Int
    }

    private static let summarySizesMb: [String: Int] = [
        "qwen3.5:2b": 1221,
        "qwen3.5:4b": 2614,
        "gemma3:1b": 1019,
        "gemma3:4b": 2374,
    ]

    static func summaryModelSizeMb(_ model: String) -> Int { summarySizesMb[model] ?? 0 }

    /// The language models for outcomes (the Writer).
    static let summaryOptions: [SummaryOption] = [
        ("qwen3.5:4b", "Qwen 3.5 4B", "High quality. The best local option in the current lineup."),
        ("qwen3.5:2b", "Qwen 3.5 2B", "Balanced. Higher quality with modest requirements."),
        ("gemma3:4b", "Gemma 3 4B", "A good quality and speed trade-off. Needs about 3.5 GB of RAM."),
        ("gemma3:1b", "Gemma 3 1B", "The fastest. Runs on any hardware with about 1 GB of RAM."),
    ].map { SummaryOption(model: $0.0, name: $0.1, description: $0.2, sizeMb: summaryModelSizeMb($0.0)) }

    /// The option for what is selected; a model this list does not know still gets a row.
    static func engineOption(provider: TranscriptProvider, model: String) -> EngineOption {
        if let found = engineOptions.first(where: { $0.provider == provider && $0.model == model }) { return found }
        let fallback = engineOptions.first(where: { $0.provider == provider }) ?? engineOptions[0]
        return EngineOption(provider: fallback.provider, model: model, name: model,
                            description: fallback.description, sizeMb: fallback.sizeMb)
    }

    static func summaryOption(_ model: String) -> SummaryOption {
        summaryOptions.first(where: { $0.model == model })
            ?? SummaryOption(model: model, name: model, description: "", sizeMb: summaryModelSizeMb(model))
    }

    /// The speech model's short name on the download card ("WHISPER LARGE · 66 OF 547 MB"): the family
    /// and the size class, never the file name.
    static func speechModelLabel(provider: TranscriptProvider, model: String) -> String {
        if provider == .parakeet { return "Parakeet" }
        let lower = model.lowercased()
        if lower.hasPrefix("large") { return "Whisper large" }
        if lower.hasPrefix("medium") { return "Whisper medium" }
        if lower.hasPrefix("small") { return "Whisper small" }
        if lower.hasPrefix("base") { return "Whisper base" }
        if lower.hasPrefix("tiny") { return "Whisper tiny" }
        return "Whisper"
    }

    /// "670 MB" under a gigabyte, else "2.3 GB". Zero (unknown) is an empty string.
    static func formatMb(_ mb: Double) -> String {
        if mb <= 0 { return "" }
        if mb < 1000 { return "\(Int(mb.rounded())) MB" }
        return String(format: "%.1f GB", mb / 1000)
    }

    // MARK: - The download, in the background

    /// Where one model stands. `skipped` is an outcome model that is not being fetched (Cloud only).
    enum PartStatus: Equatable {
        case idle, downloading, ready, failed, skipped
    }

    struct InstallPart: Equatable {
        var mb: Double
        /// 0 to 100 as the core reports it.
        var percent: Double
        var status: PartStatus
    }

    private static func clampPercent(_ value: Double) -> Double {
        value.isFinite ? max(0, min(100, value)) : 0
    }

    /// Megabytes fetched so far, from each model's share; a ready model counts in full.
    static func downloadedMb(_ parts: [InstallPart]) -> Double {
        parts.reduce(0) { sum, part in
            if part.status == .skipped { return sum }
            return sum + part.mb * (part.status == .ready ? 100 : clampPercent(part.percent)) / 100
        }
    }

    static func totalMb(_ parts: [InstallPart]) -> Double {
        parts.reduce(0) { part, next in next.status == .skipped ? part : part + next.mb }
    }

    /// One percentage for the bar: the models weighted by size.
    static func overallPercent(_ parts: [InstallPart]) -> Int {
        let total = totalMb(parts)
        if total <= 0 { return 0 }
        return Int((downloadedMb(parts) / total * 100).rounded())
    }

    /// The read-only download card (2b on the microphone screen, and Home's card): it informs, and
    /// no button ever waits on it.
    enum DownloadState: Equatable {
        /// Nothing to fetch: Cloud only.
        case notNeeded
        case downloading(percent: Int, doneMb: Double, totalMb: Double)
        /// The download stopped (no connection, a server error). It never blocks: Retry, or the next
        /// time the app is in front on Wi-Fi.
        case paused
        case ready
    }

    static let downloadTitle = "Getting the speech model"
    static let downloadBody = "Downloading in the background. Carry on: you can record before it finishes."
    static let downloadPaused = "Paused \u{00B7} will retry on Wi-Fi"
    static let downloadRetry = "Retry"
    static let downloadNotNeeded = "No download needed \u{00B7} written up in Skjald Cloud"
    /// With Skjald Cloud chosen and no plan yet: nothing downloads and the takes wait on the device.
    static let downloadNotNeededNoPlan = "No download. Recordings wait on this phone until you have a plan."
    /// The card's line for Cloud only, by whether a plan exists.
    static func downloadNotNeeded(hasPlan: Bool) -> String { hasPlan ? downloadNotNeeded : downloadNotNeededNoPlan }
    static let downloadReady = "Speech model ready"

    /// The mono line under the bar: "WHISPER LARGE · 66 OF 547 MB · WI-FI" (drawn uppercase). Without a
    /// known total only the model is named.
    static func downloadMeta(model: String, doneMb: Double, totalMb: Double) -> String {
        guard totalMb > 0 else { return "\(model) \u{00B7} Wi-Fi" }
        let done = Int(max(0, min(doneMb, totalMb)).rounded())
        return "\(model) \u{00B7} \(done) of \(Int(totalMb.rounded())) MB \u{00B7} Wi-Fi"
    }

    /// "3 meetings waiting for the model" on Home; nothing while none waits.
    static func waitingForModel(_ count: Int) -> String? {
        guard count > 0 else { return nil }
        return count == 1 ? "1 meeting waiting for the model" : "\(count) meetings waiting for the model"
    }

    /// Whether the takes that waited for a speech model are finished now. True once some wait, the model is
    /// in place and no run is already going. Checked when the model arrives and again at launch and on
    /// coming to the front, so a model that finished while the app was closed still releases them.
    static func shouldFinishWaitingTakes(waiting: Int, modelReady: Bool, running: Bool) -> Bool {
        waiting > 0 && modelReady && !running
    }

    /// Why a download stopped, in words (frontend/src/components/shared/DownloadProgressToast.tsx).
    static func categorizeDownloadError(_ error: String) -> String {
        let lower = error.lowercased()
        if lower.contains("network") || lower.contains("connection") || lower.contains("timeout")
            || lower.contains("failed to start download") {
            return "Network error. Check your internet connection."
        }
        if lower.contains("status:") || lower.contains("http") {
            return "Server error. The download is temporarily unavailable."
        }
        if lower.contains("disk") || lower.contains("write") || lower.contains("file") {
            return "Storage error. Check the free space on this device."
        }
        if lower.contains("invalid") || lower.contains("validation") {
            return "The file did not verify. Please retry the download."
        }
        return error
    }
}
