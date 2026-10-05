import Foundation

/// The namespace for the first-run rules and copy (keeps these generic names out of the app module).
enum FirstRun {

    // Everything that decides what the first-run screens say. A literal port of
    // frontend/src/lib/firstRun.ts (copy and rules), so the native screens read the same as the web
    // ones. Foundation only, so it can be compiled and tested without UIKit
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

    // MARK: - Welcome (step 1)

    /// The screens of the first step: what Skjald is, the microphone, the calendar, the reminders, and, only while
    /// an Apple Watch is paired, the watch (firstRun.ts `WelcomeStage`).
    enum WelcomeStage: Int, CaseIterable {
        case intro, microphone, calendar, notifications, watch
    }

    /// The screens in order. The watch screen is there only while a watch is paired ("the watch step is skipped if
    /// no watch is paired"), so there are five with a watch and four without.
    static func welcomeStages(watchPaired: Bool) -> [WelcomeStage] {
        let base: [WelcomeStage] = [.intro, .microphone, .calendar, .notifications]
        return watchPaired ? base + [.watch] : base
    }

    /// What follows the reminders: the watch screen while a watch is paired, else nothing (on to the model download).
    static func stageAfterReminders(watchPaired: Bool) -> WelcomeStage? {
        watchPaired ? .watch : nil
    }

    struct OnboardingProgressLabel: Equatable {
        let step: Int
        let of: Int
        let label: String
    }

    /// The progress bar on top: Intro, Microphone, Calendar, Notifications, and Apple Watch while one is paired.
    static func welcomeProgress(_ stage: WelcomeStage, watchPaired: Bool = false) -> OnboardingProgressLabel {
        let stages = welcomeStages(watchPaired: watchPaired)
        let of = stages.count
        // A watch screen still showing after the watch went away counts as the last step.
        let step = min((stages.firstIndex(of: stage) ?? of - 1) + 1, of)
        return OnboardingProgressLabel(step: step, of: of, label: "Step \(step) of \(of)")
    }

    struct WelcomePoint: Equatable {
        let n: String
        let text: String
    }

    struct WelcomeCopy {
        struct Screen {
            let title: String
            let body: String
            let points: [WelcomePoint]
        }

        let title: String
        let body: String
        let points: [WelcomePoint]
        let next: String
        let microphone: Screen
        let allowMicrophone: String
        let calendar: Screen
        let google: String
        let outlook: String
        let apple: String
        let notificationsTitle: String
        let notificationsBody: String
        let turnOnReminders: String
        /// Only while a watch is paired; Skjald is installed on it by the Watch app, so there is nothing to allow.
        let watch: Screen
        let installOnWatch: String
        let noWatch: String
        let notNow: String
    }

    /// iPhone and iPad record the room only, so their first point says "the room" and nothing about calls.
    static func welcomeCopy(_ device: OnboardingDevice) -> WelcomeCopy {
        let word = device.word
        return WelcomeCopy(
            title: "Meetings, remembered. On your \(word) only.",
            body: "Press Record in the room. Skjald listens in any language and writes what was decided, who does what, and what was left open. Nothing is uploaded unless you turn on Skjald Cloud.",
            points: [
                WelcomePoint(n: "01", text: "Record the room"),
                WelcomePoint(n: "02", text: "Read the outcome, ask it anything"),
                WelcomePoint(n: "03", text: "Send it where your work lives"),
            ],
            next: "Continue",
            microphone: WelcomeCopy.Screen(
                title: "Skjald needs the microphone.",
                body: "That is the one permission Skjald needs to record. Audio is transcribed on this \(word) and never leaves it unless you turn on Skjald Cloud.",
                points: [
                    WelcomePoint(n: "01", text: "Microphone, only while recording"),
                    WelcomePoint(n: "02", text: "No account, no upload"),
                    WelcomePoint(n: "03", text: "You can revoke it in Settings"),
                ]
            ),
            allowMicrophone: "Allow microphone",
            calendar: WelcomeCopy.Screen(
                title: "See today\u{2019}s meetings.",
                body: "Skjald reads your calendar to show what is next. The events stay on this \(word).",
                points: [
                    WelcomePoint(n: "01", text: "Works with Apple Calendar, Google and Outlook"),
                    WelcomePoint(n: "02", text: "Uses title, time, place and attendees"),
                    WelcomePoint(n: "03", text: "Disconnect any time in Settings"),
                ]
            ),
            google: "Connect Google Calendar",
            outlook: "Connect Outlook Calendar",
            apple: "Use the calendars on this " + word,
            notificationsTitle: "A reminder before each meeting",
            notificationsBody: "Skjald tells you 5 minutes ahead, so you remember to record. It also tells you when a write-up is ready. Nothing is sent anywhere.",
            turnOnReminders: "Turn on reminders",
            watch: WelcomeCopy.Screen(
                title: "Record from your wrist.",
                body: "If you wear an Apple Watch, Skjald installs on it. Recordings are saved on the watch and sent to the phone.",
                points: [
                    WelcomePoint(n: "01", text: "Start from the meeting reminder"),
                    WelcomePoint(n: "02", text: "Sent when the phone is near"),
                    WelcomePoint(n: "03", text: "Skip this if you have no watch"),
                ]
            ),
            installOnWatch: "Install on Apple Watch",
            noWatch: "No watch",
            notNow: "Not now"
        )
    }

    /// The microphone as the first screen sees it.
    enum MicrophoneStatus: Equatable {
        case notDetermined
        case authorized
        case denied
    }

    /// Which first screen shows: the ask, or the plain explanation after a refusal.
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
            actionLabel: asked ? "Check again" : "Allow microphone",
            skip: "Continue without recording"
        )
    }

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

    /// The speech models onboarding offers; the system's recommendation is one of them.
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

    /// The language models onboarding offers for outcomes.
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

    /// "670 MB" under a gigabyte, else "2.3 GB". Zero (unknown) is an empty string.
    static func formatMb(_ mb: Double) -> String {
        if mb <= 0 { return "" }
        if mb < 1000 { return "\(Int(mb.rounded())) MB" }
        return String(format: "%.1f GB", mb / 1000)
    }

    // MARK: - Install

    /// Where one model stands. `skipped` is an outcome model the person chose to set up later.
    enum PartStatus: Equatable {
        case idle, downloading, ready, failed, skipped
    }

    enum InstallPhase: Equatable {
        case idle, downloading, speechReady, ready, failed
    }

    /// The screen's phase. Skjald opens once the speech model is in; the language model may still be
    /// arriving then (`speechReady`). A failed outcome model never blocks: it is retried from its own
    /// row or set up later in Settings.
    static func installPhase(started: Bool, speech: PartStatus, outcome: PartStatus) -> InstallPhase {
        if speech == .failed { return .failed }
        if speech == .ready { return outcome == .ready || outcome == .skipped ? .ready : .speechReady }
        return started ? .downloading : .idle
    }

    static func installTitle(_ phase: InstallPhase, _ device: OnboardingDevice) -> String {
        switch phase {
        case .idle, .downloading, .speechReady: return "Getting the model onto your \(device.word)."
        case .failed: return "The download stopped."
        case .ready: return "Ready. Everything runs here."
        }
    }

    static func installBody(_ phase: InstallPhase, _ device: OnboardingDevice, outcome: PartStatus) -> String {
        let name = device.name
        let withOutcome = outcome != .skipped
        switch phase {
        case .idle:
            return "One download. After this, every meeting is transcribed on this \(device.word), offline, for free."
        case .downloading:
            return withOutcome
                ? "You can open Skjald now and look around. The models keep downloading, with their progress on the home screen, even if you lock the phone or leave the app."
                : "You can open Skjald now and look around. The speech model keeps downloading, with its progress on the home screen, even if you lock the phone or leave the app."
        case .speechReady:
            return outcome == .failed
                ? "The speech model is in place, so you can open Skjald now. The language model did not finish; try it again below or set it up later in Settings."
                : "The speech model is in place, so you can open Skjald now. The language model keeps downloading in the background."
        case .failed:
            return "The speech model did not finish downloading. Check the connection and try again."
        case .ready:
            return withOutcome
                ? "Both models live on this \(name) now. Turn the network off for good if you like; transcription and outcomes do not need it."
                : "The speech model lives on this \(name) now. Turn the network off for good if you like; transcription does not need it."
        }
    }

    static func installStage(_ phase: InstallPhase) -> String {
        switch phase {
        case .idle: return "Not started"
        case .downloading: return "Downloading"
        case .speechReady: return "Speech model ready"
        case .failed: return "Stopped"
        case .ready: return "On this device"
        }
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

    static func installSize(_ phase: InstallPhase, _ parts: [InstallPart]) -> String {
        let total = formatMb(totalMb(parts))
        switch phase {
        case .idle: return total
        case .ready: return total.isEmpty ? "" : "\(total) on disk"
        default:
            if total.isEmpty { return "" }
            let done = formatMb(downloadedMb(parts))
            return "\(done.isEmpty ? "0 MB" : done) of \(total)"
        }
    }

    struct InstallButton: Equatable {
        enum Action: Equatable { case start, wait, open, retry }
        let label: String
        let action: Action
    }

    static func installButton(_ phase: InstallPhase, percent: Int) -> InstallButton {
        switch phase {
        case .idle: return InstallButton(label: "Download and continue", action: .start)
        case .downloading:
            return InstallButton(label: "Continue \u{00B7} downloading \(Int(clampPercent(Double(percent))))%", action: .open)
        case .failed: return InstallButton(label: "Try again", action: .retry)
        case .speechReady, .ready: return InstallButton(label: "Open Skjald", action: .open)
        }
    }

    /// The two rows' names on the download screen (prototype: Transcriber, Writer).
    enum PartKind {
        case speech, outcome
        var name: String { self == .speech ? "Transcriber" : "Writer" }
    }

    /// The right-hand label of a model's row: "Installed", "62%", "Waiting".
    static func partLabel(_ part: InstallPart) -> String {
        switch part.status {
        case .ready: return "Installed"
        case .failed: return "Failed"
        case .skipped: return "Set up later"
        case .downloading: return "\(Int(clampPercent(part.percent).rounded()))%"
        case .idle: return "Waiting"
        }
    }

    /// The line under the rows.
    static let recordMeanwhile = "You can record meanwhile. They queue and get written up when the model lands."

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
