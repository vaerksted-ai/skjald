import AVFoundation
import SwiftUI
import UIKit

// MARK: - Where the core comes from

/// The recording screens need the Rust core. The app has one shared handle (the home workstream's
/// `TimelineStore` owns it today); until integration injects it here, a handle on the same
/// database file is opened on first use and given the shared event stream.
@MainActor
final class RecordingCore {
    static let shared = RecordingCore()

    /// Integration sets this to the app's shared handle (and has already registered
    /// `CoreEvents.shared` on it). Leave nil to let the recording flow open its own.
    var provider: (() async throws -> SkjaldCore)?

    private var opened: SkjaldCore?

    private static var databaseURL: URL {
        // The same file `TimelineStore` opens.
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support.appendingPathComponent("SkjaldNative", isDirectory: true).appendingPathComponent("skjald.sqlite")
    }

    func core() async throws -> SkjaldCore {
        if let provider { return try await provider() }
        if let opened { return opened }
        let url = Self.databaseURL
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        let core = try await openCore(dbPath: url.path)
        core.setEventListener(listener: CoreEvents.shared)
        opened = core
        return core
    }
}

// MARK: - What a Record was tapped for

/// `RecordingTarget` (the calendar event a Record tap is for) is defined with Home's hand-offs
/// (Features/Home/HomeHandoffs.swift); `NextRecordingTarget.set` forwards into this holder. A target
/// older than two minutes is dropped: a Record that never started must not title a later take. While the
/// room check is armed the target is held instead (the check can run for minutes before Start), and the
/// two minutes begin again when the check ends without a take.
enum RecordingStartTarget {
    static let ttl: TimeInterval = StartTargetLifetime.ttl
    private static var pending: (target: RecordingTarget, at: Date)?

    static func set(_ target: RecordingTarget?, now: Date = Date()) {
        pending = target.map { ($0, now) }
    }

    /// `armed`: the take starts from the room check, so the target does not expire on the way.
    static func take(now: Date = Date(), armed: Bool = false) -> RecordingTarget? {
        defer { pending = nil }
        guard let held = pending, StartTargetLifetime.isFresh(age: now.timeIntervalSince(held.at), armed: armed) else { return nil }
        return held.target
    }

    /// The room check ended without a take: the target keeps its two minutes from now.
    static func restartLifetime(now: Date = Date()) {
        guard let held = pending else { return }
        pending = (held.target, now)
    }
}

// MARK: - Device word

enum RecordingDevice {
    /// "phone" / "iPad": the device's name in the copy ("The recording stays on this phone").
    static var now: String { UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "phone" }
    /// "iPhone" / "iPad": named by the battery warning.
    static var name: String { UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone" }
}

// MARK: - The model

struct RecordingNote: Equatable, Identifiable {
    let id = UUID()
    let t: Double
    let text: String
}

/// One take on screen: starts it, owns the microphone, and mirrors what the core reports.
/// The core decides what is kept (consent hold, file, transcript); this only drives it and shows it.
@MainActor
final class RecordingModel: ObservableObject {
    static let shared = RecordingModel()

    enum Phase: Equatable {
        case idle
        /// The room check: the microphone is armed and its level runs, and no take exists yet.
        case checking
        /// Permission, hold armed, core and microphone starting.
        case starting
        case live
        /// Done pressed: the transcriber drains and the take is saved.
        case saving
    }

    @Published private(set) var phase: Phase = .idle {
        didSet { if phase != oldValue { applyScreenAwake() } }
    }
    /// The speech runs on this phone (not a record-only Cloud take). True until the take says otherwise.
    private var recordsOnDevice = true
    @Published private(set) var state: RecordingStateRecord?
    /// What the screen says went wrong at the start (shown once, then the screen leaves).
    @Published var errorMessage: String?
    /// Set when Done finished: a saved session (go to Processing) or a discarded take (go Home).
    @Published private(set) var finished: StopResult?
    /// The meeting gate refused the take: the screen says so, in a dialog. Never set now: on-device use has no meeting limit.
    @Published private(set) var blockedGate: MeetingGate?
    /// "meetings left" line; nil when there is no meeting limit, which is always now.
    @Published private(set) var meetingsLeftLine: String?
    /// Settings > Professional use. On, the recording screen offers a "Person or case" field.
    @Published private(set) var professionalUse = false
    /// What the person typed in that field. Filed with the meeting once it is saved (the meeting has no row before then).
    @Published var pendingSubject = ""

    // What the screen collects beside the audio.
    @Published private(set) var markers: [Double] = []
    /// The live line before the one on show (shown smaller and dimmer).
    @Published private(set) var previousLine = ""
    private var shownLine = ""
    /// This is the first recording ever: show the "Tap the wave" coach mark (the core remembers).
    @Published private(set) var showMarkHint = false
    /// This is the first take of the day: play the CRT power-on.
    @Published private(set) var playPowerOn = true
    @Published private(set) var notes: [RecordingNote] = []
    @Published private(set) var interruptedAt: Double?
    @Published private(set) var lowBattery: Double?
    @Published private(set) var meetingLanguage: MeetingLanguage = .auto
    /// Where this take's write-up will be made, read from the core when the take starts.
    @Published private(set) var writePlace: WritePlace = .device
    /// What leaves the phone when this take goes to Skjald Cloud, which the announcement says; nil when nothing does.
    @Published private(set) var cloudSend: CloudSend?
    /// Who reads this meeting now: the core's route for the meeting language ("localWhisper", "hviske", "parakeet"), its
    /// small label ("DA · hviske") and, when the preferred engine is not available, why. Follows the language menu and, in
    /// auto-detect, what Whisper has heard.
    @Published private(set) var readerEngine = "localWhisper"
    @Published private(set) var readerLabel = ""
    @Published private(set) var readerNote: String?
    /// The speech engine being loaded before the take can start ("hviske", "parakeet"), shown on the "Getting ready" screen.
    @Published private(set) var startingEngine: String?
    @Published private(set) var playbackNotice: String?
    /// The microphones the session offers now (built in, USB, Bluetooth), and the one it is reading.
    @Published private(set) var inputOptions: [MicrophoneCapture.Input] = []
    @Published private(set) var currentInput: MicrophoneCapture.Input?
    /// The microphone the person chose, by port uid; nil is the system's route.
    @Published private(set) var preferredInputUID: String?
    /// The last buffer's peak, 0 to 1, for the level meter.
    @Published private(set) var micPeak: Float = 0
    @Published private(set) var freeBytes: UInt64?
    @Published private(set) var dismissedNotices: Set<RecordingNoticeKind> = []
    /// Transcription errors since the last line was read; the core's `transcription-error` events.
    @Published private(set) var transcriptionFailures = 0
    /// The core said live text is running behind (`transcription-falling-behind`, once per take).
    @Published private(set) var transcriptionFallingBehind = false
    /// 0 while the transcriber drains, 1 once the take is being saved ("Listening back…", "Writing it up…").
    @Published private(set) var stopLine = 0
    /// The audio is no longer being kept (the storage is full, the file could not be written) or no longer arriving
    /// (the microphone went silent). The screen says so; what was kept is saved when the take is stopped.
    @Published private(set) var audioProblem: AudioProblem?

    // Consent.
    @Published private(set) var consentPending = false
    @Published private(set) var consentSettings: ConsentSettings?
    @Published private(set) var announce: Bool?
    @Published private(set) var participants: [ConsentParticipantState] = []
    /// The backend really keeps this take in memory until Record; unknown until the recording is live.
    @Published private(set) var held: Bool?
    /// The core's hold overflowed: the take was dropped.
    @Published private(set) var holdOverflowed = false

    // The smooth clock: the core's `activeDuration`, ticking between polls and standing still while paused.
    private var clockBase = 0.0
    private var clockAt = Date()

    private let capture = MicrophoneCapture()
    private var core: SkjaldCore?
    private var pollTask: Task<Void, Never>?
    private var eventsTask: Task<Void, Never>?
    private var healthTask: Task<Void, Never>?
    private var interruptionWallStart: Date?
    private var recentConfidences: [Float?] = []
    private(set) var attendees: [String] = []
    /// The linked calendar event's title (consent line "With …, from …"); nil when none.
    @Published private(set) var eventTitle: String?
    private var batteryObserver: NSObjectProtocol?

    #if DEBUG
    /// Fake values for screenshots in the Simulator (no microphone there); set by `debugPresent`.
    private var debugPaused = false
    private var debugLine = ""
    private var debugHeard: [String] = []
    #endif

    var isLive: Bool { phase == .live }
    var isPaused: Bool {
        #if DEBUG
        if debugPaused { return true }
        #endif
        return state?.isPaused ?? false
    }
    var language: MeetingLanguage { meetingLanguage }

    /// Seconds recorded as the counter shows them at `date`.
    func seconds(at date: Date) -> Double {
        guard phase == .live || phase == .saving else { return 0 }
        if isPaused || phase == .saving || audioProblem?.endsTheTake == true { return clockBase }
        return clockBase + max(0, date.timeIntervalSince(clockAt))
    }

    var heardLanguages: [String] {
        #if DEBUG
        if !debugHeard.isEmpty { return debugHeard }
        #endif
        return state?.heardLanguages ?? []
    }
    var latestLine: String {
        #if DEBUG
        if !debugLine.isEmpty { return debugLine }
        #endif
        return state?.latestLine ?? ""
    }

    var consentWording: RecordingConsentWording? { consentSettings.map { RecordingConsentWording.for(region: $0.region, cloud: cloudSend) } }
    var strict: Bool { consentSettings?.strict ?? false }
    /// The recording is live and the hold is known: Not now and Record can act.
    var consentReady: Bool { phase == .live && held != nil }

    func notice(at seconds: Double) -> RecordingNotice? {
        RecordingNotices.current(
            recording: phase == .live,
            seconds: seconds,
            freeBytes: freeBytes,
            confidences: recentConfidences,
            device: RecordingDevice.now,
            batteryLevel: lowBattery,
            dismissed: dismissedNotices,
            transcriptionFailures: transcriptionFailures,
            fallingBehind: transcriptionFallingBehind,
            audioProblem: audioProblem,
            deviceLoad: DeviceLoadReader.current
        )
    }

    // MARK: The room check

    /// Before a take: arm the microphone and run its level, so a quiet or clipped room is visible
    /// before anything is recorded. Nothing is kept. The Record pill pushes `Route.recording` and
    /// this runs when that screen appears.
    func checkRoomIfNeeded() async {
        guard phase == .idle else { return }
        phase = .checking
        micPeak = 0
        do {
            guard await MicrophoneCapture.requestPermission() else { throw MicrophoneCapture.CaptureError.permissionDenied }
            // The screen can go away while the permission prompt or the session is showing, and the
            // check is then over: the microphone must not stay armed behind nothing.
            guard phase == .checking else { return }
            capture.onPeak = { [weak self] peak in Task { @MainActor in self?.micPeak = peak } }
            capture.onRouteChange = { [weak self] in Task { @MainActor in self?.refreshInputs() } }
            capture.onInterruption = { [weak self] event in Task { @MainActor in self?.handleCheckInterruption(event) } }
            try await capture.start()
            guard phase == .checking else { stopChecking(); return }
            refreshInputs()
        } catch {
            diagNote(category: "recording", message: "could not check the room: \(error)")
            guard phase == .checking else { return }
            errorMessage = error.skjaldText
            stopChecking()
        }
    }

    /// The check screen went away without a take: release the microphone.
    func cancelCheck() {
        guard phase == .checking else { return }
        stopChecking()
    }

    /// Keeps the screen from auto-locking while a take is going on the device (see `ScreenAwake`). Cleared when the
    /// phase returns to idle or the take is record-only.
    private func applyScreenAwake() {
        let takeInProgress = phase == .starting || phase == .live || phase == .saving
        UIApplication.shared.isIdleTimerDisabled = ScreenAwake.holds(takeInProgress: takeInProgress, recordsOnDevice: recordsOnDevice)
    }

    private func stopChecking() {
        capture.stop()
        capture.onPeak = nil
        capture.onRouteChange = nil
        capture.onInterruption = nil
        micPeak = 0
        phase = .idle
        RecordingStartTarget.restartLifetime()
    }

    /// A call during the check: the meter goes still with the microphone and comes back afterwards.
    private func handleCheckInterruption(_ event: MicrophoneCapture.Interruption) {
        guard phase == .checking else { return }
        switch event {
        case .began:
            micPeak = 0
        case .ended(let shouldResume):
            if shouldResume { Task { try? await capture.resume() } }
        }
    }

    // MARK: Start

    /// Starts the take from the room check (or leaves the one in progress alone).
    func beginIfNeeded() async {
        guard phase == .checking else { return }
        phase = .starting
        reset()
        // The meeting gate: one check before a take starts, in Device and Cloud mode alike. It only stops the next take;
        // a recording that already exists is never touched.
        let gate = await MeetingAllowance.shared.check()
        guard gate.isOpen else {
            phase = .idle
            blockedGate = gate
            return
        }
        meetingsLeftLine = PlanCopy.meetingsLeftLine(gate.afterThisMeeting)
        let target = RecordingStartTarget.take(armed: true)
        let title = target?.title.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty ?? Self.defaultTitle()
        attendees = target?.attendees ?? []
        eventTitle = target?.title.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
        do {
            let core = try await RecordingCore.shared.core()
            self.core = core
            professionalUse = await core.professionalUse()
            let intro = core.recordingIntro()
            showMarkHint = intro.showMarkHint
            playPowerOn = intro.playPowerOn
            // Live transcription: the meeting's language picks the engine (Danish: hviske when it is installed, everything
            // else: Whisper; Parakeet, when chosen, reads everything). Whisper is registered here; hviske and Parakeet are
            // registered lazily at launch. Only the engine that will read the starting language is loaded now: a phone cannot
            // hold hviske and Whisper together, and the other one loads when the language changes.
            let attached = await SpeechEngine.attach(to: core)
            _ = try? await core.enginesApplySavedChoiceLazy()
            core.enginesSetDeviceRamMib(mib: ProcessInfo.processInfo.physicalMemory / (1024 * 1024))
            meetingLanguage = MeetingLanguage.startsAs(spoken: core.spokenLanguage())
            let wanted = core.enginesRoutePreview(language: meetingLanguage == .auto ? nil : meetingLanguage.rawValue)
            if wanted.engine == "whisper" || wanted.engine == "localWhisper" {
                // Whisper loads in the background while consent is sorted out, as it always did.
                if attached?.modelPresent == true { SpeechEngine.preload(core: core) }
                setReader(wanted)
            } else {
                startingEngine = wanted.engine
                setReader(await core.enginesPrepareTake(language: meetingLanguage == .auto ? nil : meetingLanguage.rawValue))
                startingEngine = nil
            }
            diagNote(category: "recording", message: "started, speech engine \(readerEngine) (\(readerLabel)), \(ProcessMemory.footprintMB() ?? -1) MB in use")
            if meetingLanguage != .auto { try? core.recordingSetLanguage(language: meetingLanguage.rawValue) }
            // Where the write-up happens and what leaves the phone (the announcement says it). One lookup, shared with
            // the Watch participant card.
            let take = await CloudTake.read(core: core, speechModelPresent: attached?.modelPresent == true)
            writePlace = take.writePlace
            cloudSend = take.cloudSend
            let recordOnly = take.recordsOnly
            recordsOnDevice = !recordOnly
            applyScreenAwake()
            let settings = await core.consentSettings()
            consentSettings = settings
            announce = await core.announceBeforeRecording()

            guard await MicrophoneCapture.requestPermission() else { throw MicrophoneCapture.CaptureError.permissionDenied }

            // Where everyone must agree, the audio is held in memory until Record (consent hold).
            core.recordingArmHold(armed: settings.strict)
            // Armed last: it is consumed by this start, so a start that never happens (no microphone) arms nothing.
            if recordOnly { _ = await core.cloudArmRecording() }
            try core.recordingStart(title: title)
            if let id = target?.eventId, let source = target?.source {
                core.recordingSetCalendarEvent(id: id, source: source, attendees: attendees)
            }

            capture.onSamples = { [weak core] samples in core?.recordingPushAudio(samples: samples) }
            capture.onInterruption = { [weak self] event in Task { @MainActor in self?.handle(event) } }
            capture.onRouteChange = { [weak self] in Task { @MainActor in
                self?.refreshPlaybackNotice()
                self?.refreshInputs()
            } }
            capture.onStall = { [weak self] stalled in Task { @MainActor in self?.microphoneStalled(stalled) } }
            capture.onPeak = { [weak self] peak in Task { @MainActor in self?.micPeak = peak } }
            do {
                // The room check already armed the microphone, on the chosen input: only the samples
                // change hands here, so the meter runs through the start without a gap.
                if !capture.isArmed { try await capture.start() }
                refreshInputs()
            } catch {
                core.recordingDiscard()
                _ = try? await core.recordingStop()
                throw error
            }

            phase = .live
            consentPending = RecordingConsentRules.announcementRequired(announce: announce ?? true, strict: settings.strict)
            participants = RecordingConsentRules.seed(participants, attendees)
            playbackNotice = MicrophoneCapture.playbackIsBluetooth
                ? "Playing through Bluetooth. Review this recording on speakers or wired headphones."
                : nil
            held = core.recordingPersistenceState().held
            startObserving(core)
        } catch {
            // The raw error (an AVAudioSession code, a core message) goes to the diagnostics; the person sees the sentence.
            diagNote(category: "recording", message: "could not start: \(error)")
            errorMessage = error.skjaldText
            teardown()
            phase = .idle
        }
    }

    /// "Meeting - Oct 1, 14:30" (date-fns `MMM d, HH:mm`, English).
    static func defaultTitle(_ date: Date = Date()) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "MMM d, HH:mm"
        return "Meeting - \(f.string(from: date))"
    }

    private func reset() {
        blockedGate = nil
        meetingsLeftLine = nil
        professionalUse = false
        pendingSubject = ""
        state = nil
        previousLine = ""
        shownLine = ""
        errorMessage = nil
        finished = nil
        markers = []
        notes = []
        interruptedAt = nil
        lowBattery = nil
        meetingLanguage = .auto
        readerEngine = "localWhisper"
        readerLabel = ""
        readerNote = nil
        startingEngine = nil
        playbackNotice = nil
        freeBytes = nil
        dismissedNotices = []
        transcriptionFailures = 0
        transcriptionFallingBehind = false
        audioProblem = nil
        stopLine = 0
        consentPending = false
        participants = []
        held = nil
        holdOverflowed = false
        clockBase = 0
        clockAt = Date()
        interruptionWallStart = nil
        recentConfidences = []
        micPeak = 0
    }

    private func teardown() {
        pollTask?.cancel(); eventsTask?.cancel(); healthTask?.cancel()
        pollTask = nil; eventsTask = nil; healthTask = nil
        if let batteryObserver { NotificationCenter.default.removeObserver(batteryObserver) }
        batteryObserver = nil
        UIDevice.current.isBatteryMonitoringEnabled = false
        capture.stop()
        capture.onSamples = nil
        capture.onInterruption = nil
        capture.onRouteChange = nil
        capture.onStall = nil
        capture.onPeak = nil
        micPeak = 0
    }

    /// The Bluetooth notice follows the route: it appears when a Bluetooth device takes the output
    /// and goes when it leaves.
    private func refreshPlaybackNotice() {
        guard phase == .live else { return }
        playbackNotice = MicrophoneCapture.playbackIsBluetooth
            ? "Playing through Bluetooth. Review this recording on speakers or wired headphones."
            : nil
    }

    /// The room microphones the session offers now (a USB or Bluetooth one can come and go) and the
    /// one the take is reading, so the menu shows what the recording really uses.
    private func refreshInputs() {
        inputOptions = MicrophoneCapture.availableInputs()
            .filter { CaptureInputRules.isRoomInput(portType: $0.portType) }
        currentInput = MicrophoneCapture.currentInput()
    }

    /// The person chose a microphone for this take; nil goes back to the system's route.
    func chooseInput(_ uid: String?) {
        do {
            try capture.selectInput(uid: uid)
            preferredInputUID = uid
            capture.applyInputChange()
        } catch {
            diagNote(category: "recording", message: "could not select the microphone: \(error)")
        }
        refreshInputs()
    }

    // MARK: Observing the core

    private func startObserving(_ core: SkjaldCore) {
        refresh(core)
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 500_000_000)
                guard let self, !Task.isCancelled else { return }
                self.refresh(core)
            }
        }
        eventsTask = Task { [weak self] in
            for await event in CoreEvents.shared.stream() {
                guard let self else { return }
                self.handle(event)
            }
        }
        healthTask = Task { [weak self] in
            while !Task.isCancelled {
                let free = core.recordingStorageStatus().freeBytes
                self?.freeBytes = free
                try? await Task.sleep(nanoseconds: 60_000_000_000)
            }
        }
        // iOS: a low-battery warning (<= 10% and not charging); the recording carries on.
        UIDevice.current.isBatteryMonitoringEnabled = true
        batteryObserver = NotificationCenter.default.addObserver(forName: UIDevice.batteryLevelDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.checkBattery() }
        }
        checkBattery()
    }

    private func checkBattery() {
        let device = UIDevice.current
        guard phase == .live, lowBattery == nil, device.batteryLevel >= 0, device.batteryLevel <= 0.10,
              device.batteryState != .charging, device.batteryState != .full else { return }
        lowBattery = Double(device.batteryLevel)
    }

    private func refresh(_ core: SkjaldCore) {
        let next = core.recordingState()
        if phase == .live || phase == .saving {
            clockBase = next.activeDuration
            clockAt = Date()
        }
        state = next
        // In auto-detect the engine follows what Whisper has heard (Danish: hviske takes the later utterances).
        if phase == .live { setReader(core.enginesRoutePreview(language: meetingLanguage == .auto ? nil : meetingLanguage.rawValue)) }
        let lines = RecordingFaceRules.advanceLines(previous: previousLine, current: shownLine, incoming: next.latestLine)
        previousLine = lines.previous
        shownLine = lines.current
        if phase == .live { held = next.hold.held }
    }

    private struct TranscriptUpdate: Decodable {
        let isPartial: Bool?
        let confidence: Float?
        enum CodingKeys: String, CodingKey { case isPartial = "is_partial", confidence }
    }

    private struct ShutdownProgress: Decodable { let stage: String }
    private struct WriteFailure: Decodable { let reason: String? }

    private func handle(_ event: CoreEvent) {
        switch event.name {
        case "transcript-update":
            guard let update = event.decode(TranscriptUpdate.self), update.isPartial != true else { return }
            recentConfidences = Array((recentConfidences + [update.confidence]).suffix(RecordingNotices.noisyWindow))
            if transcriptionFailures > 0 {
                transcriptionFailures = 0
                dismissedNotices.remove(.transcription)
            }
        case "transcription-error":
            transcriptionFailures += 1
        case "transcription-falling-behind":
            transcriptionFallingBehind = true
        case "recording-persistence-hold-overflow":
            // Past the memory cap the core dropped what it held: nothing is kept, so the take ends.
            holdOverflowed = true
            if consentPending { Task { await discard() } }
        case "recording-write-failed":
            // The core stopped counting and transcribing: the file ends where the write failed. Release the microphone
            // and say so; Done saves the take as far as it got.
            let problem = AudioProblem.fromWriteFailure(event.decode(WriteFailure.self)?.reason)
            diagNote(category: "recording", message: "the audio could not be written: \(problem)")
            audioProblem = problem
            capture.pause()
        case "recording-shutdown-progress":
            if let p = event.decode(ShutdownProgress.self) {
                stopLine = ProcessingRules.stopLineIndex(saving: p.stage == "finalizing" || p.stage == "complete")
            }
        default:
            break
        }
    }

    // MARK: Transport

    func togglePause() async {
        guard phase == .live, let core, interruptedAt == nil, audioProblem?.endsTheTake != true else { return }
        clearSilentMicrophone()
        do {
            if isPaused {
                try await capture.resume()
                try core.recordingResume()
            } else {
                capture.pause()
                try core.recordingPause()
            }
            refresh(core)
            RecordingHaptics.impact(.light)
        } catch {
            diagNote(category: "recording", message: "could not pause or resume: \(error)")
            errorMessage = error.skjaldText
        }
    }

    /// Done. Where the take is still held for consent nothing has been kept, so it is thrown away
    /// like a Not now.
    func done() async {
        guard phase == .live, let core else { return }
        if interruptedAt != nil { closeInterruption() }
        lowBattery = nil
        if held == true && consentPending {
            await discard()
            return
        }
        await finish(core)
    }

    /// Not now: the take is thrown away (the held audio, the transcript text, the folder).
    func discard() async {
        guard phase == .live, let core, consentReady || holdOverflowed else { return }
        core.recordingDiscard()
        await finish(core)
    }

    private func finish(_ core: SkjaldCore) async {
        guard phase == .live else { return }
        phase = .saving
        stopLine = 0
        capture.stop()
        RecordingHaptics.impact(.medium)
        do {
            let result = try await core.recordingStop()
            diagNote(category: "recording", message: "stopped after \(Int(result.duration)) s, \(ProcessMemory.footprintMB() ?? -1) MB in use")
            teardown()
            // Filed before the screen moves on, so the Processing and Session screens already show it. A failure here
            // loses only the label, never the take; the field is on the Session screen too.
            let subject = pendingSubject.trimmingCharacters(in: .whitespacesAndNewlines)
            if professionalUse, !subject.isEmpty, let id = result.meetingId {
                _ = try? await core.setMeetingSubject(meetingId: id, subject: subject)
            }
            finished = result
            // Compact audio: the WAV becomes an m4a once nothing is being recorded (see AudioCompactor).
            if result.meetingId != nil { CompactionQueue.shared.schedule(folder: result.folderPath) }
            if result.meetingId != nil { RecordingHaptics.success() }
        } catch {
            diagNote(category: "recording", message: "could not stop and save: \(error)")
            teardown()
            errorMessage = error.skjaldText
            phase = .idle
            finished = StopResult(meetingId: nil, discarded: true, folderPath: nil, duration: 0)
            return
        }
        phase = .idle
        state = nil
        // A saved take is something new to sync (a no-op unless sync is on).
        SyncModel.shared.trigger(.recordingSaved)
        CompactionQueue.shared.resume()
    }

    /// The screen has acted on `finished`.
    func acknowledgeFinished() { finished = nil }

    /// The screen has shown the gate's dialog and the person has answered it.
    func acknowledgeBlocked() { blockedGate = nil }

    // MARK: Marks, notes, language

    /// The face has appeared with its first-time cues: the coach mark is done for good and the
    /// power-on for today. The values for this take were read at its start, so they stay put.
    func noteIntroShown() {
        try? core?.noteRecordingIntroShown()
    }

    func mark(at seconds: Double) {
        guard phase == .live, let core else { return }
        markers.append(seconds)
        core.recordingAddMarker(t: seconds)
        RecordingHaptics.impact(.light)
    }

    func addNote(at seconds: Double, text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard phase == .live, let core, !trimmed.isEmpty else { return }
        notes.append(RecordingNote(t: seconds, text: trimmed))
        core.recordingAddNote(t: seconds, text: trimmed)
    }

    func setLanguage(_ next: MeetingLanguage) {
        guard let core, next != meetingLanguage else { return }
        let previous = meetingLanguage
        meetingLanguage = next
        do {
            try core.recordingSetLanguage(language: next == .auto ? nil : next.rawValue)
            // Later utterances go to the engine for the new language (the core swaps between two utterances, so nothing
            // already said is read again). Free the one that goes idle and load the other now, off the main thread, so the
            // next words are not late; the label follows at once.
            let language = next == .auto ? nil : next.rawValue
            setReader(core.enginesRoutePreview(language: language))
            Task.detached(priority: .userInitiated) { [weak self] in
                let preview = await core.enginesPrepareTake(language: language)
                await MainActor.run { self?.setReader(preview) }
            }
        } catch {
            meetingLanguage = previous
        }
    }

    private func setReader(_ preview: RoutePreview) {
        readerEngine = preview.engine
        readerLabel = preview.label
        readerNote = preview.note
    }

    /// The label under the status chip, e.g. "DA · hviske".
    var readerSpoken: String {
        SpeechRoute.spoken(language: meetingLanguage, engine: readerEngine)
    }

    func dismissNotice(_ kind: RecordingNoticeKind) { dismissedNotices.insert(kind) }
    func dismissBattery() { lowBattery = nil }

    // MARK: Interruptions

    /// The microphone watchdog's word: no sound for several seconds although the capture was started again, or sound again.
    private func microphoneStalled(_ stalled: Bool) {
        guard phase == .live else { return }
        if stalled {
            if audioProblem == nil {
                diagNote(category: "recording", message: "the microphone has gone silent")
                audioProblem = .micStopped
            }
        } else if audioProblem == .micStopped {
            audioProblem = nil
            dismissedNotices.remove(.audio)
        }
    }

    /// A pause or a call is the person's or the system's doing: the silence that was reported is theirs to explain.
    private func clearSilentMicrophone() {
        guard audioProblem == .micStopped else { return }
        audioProblem = nil
        dismissedNotices.remove(.audio)
    }

    private func handle(_ event: MicrophoneCapture.Interruption) {
        switch event {
        case .began:
            guard phase == .live, !isPaused, interruptedAt == nil, let core else { return }
            clearSilentMicrophone()
            interruptedAt = seconds(at: Date())
            interruptionWallStart = Date()
            capture.pause()
            try? core.recordingPause()
            refresh(core)
        case .ended(let shouldResume):
            if shouldResume && interruptedAt != nil { Task { await resumeAfterInterruption() } }
        }
    }

    /// Resumes after a call: reactivates the audio session iOS left inactive, resumes capture and
    /// writes the call as a gap.
    func resumeAfterInterruption() async {
        guard let core, let at = interruptedAt else { return }
        let lost = interruptionWallStart.map { Date().timeIntervalSince($0) } ?? 0
        interruptedAt = nil
        interruptionWallStart = nil
        do {
            try await capture.resume()
            try core.recordingResume()
        } catch {
            diagNote(category: "recording", message: "could not resume after the interruption: \(error)")
            errorMessage = error.skjaldText
        }
        core.recordingAddGap(t: at, duration: max(0, lost))
        refresh(core)
    }

    /// Ends an interruption without resuming (Stop and keep): the gap still counts.
    private func closeInterruption() {
        guard let core, let at = interruptedAt else { return }
        let lost = interruptionWallStart.map { Date().timeIntervalSince($0) } ?? 0
        interruptedAt = nil
        interruptionWallStart = nil
        core.recordingAddGap(t: at, duration: max(0, lost))
    }

    // MARK: Consent

    func addParticipant(_ raw: String) { participants = RecordingConsentRules.add(participants, raw) }
    func removeParticipant(_ name: String) { participants = RecordingConsentRules.remove(participants, name) }
    func toggleParticipant(_ name: String) { participants = RecordingConsentRules.toggle(participants, name) }

    /// Record on the announcement: whatever is held is released, and the consent record is kept
    /// with the session.
    func confirmConsent() async {
        guard consentReady, let core, let settings = consentSettings, let wording = consentWording else { return }
        guard RecordingConsentRules.confirm(strict: settings.strict, participants: participants).enabled else { return }
        if held == true {
            do { _ = try core.recordingReleaseHold() } catch {
                errorMessage = "Part of the recording could not be saved"
            }
        }
        core.recordingSetConsentRecord(record: ConsentRecordInput(
            announcedAt: ISO8601DateFormatter().string(from: Date()),
            region: wording.region,
            language: wording.language,
            wording: wording.announced,
            strict: settings.strict,
            participants: settings.strict ? participants.map { ConsentParticipantRecord(name: $0.name, agreed: $0.agreed) } : []
        ))
        consentPending = false
        participants = []
        held = false
    }

    /// The region chip: DK, DE, FR. Who has agreed is asked again for the new rule.
    func setRegion(_ region: String) async {
        guard let core, region != consentSettings?.region else { return }
        do {
            consentSettings = try await core.setConsentRegion(region: region)
            participants = participants.map { ConsentParticipantState(name: $0.name, agreed: false) }
        } catch {}
    }
}

private extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
}

// MARK: - RecordingHaptics

enum RecordingHaptics {
    static func impact(_ style: UIImpactFeedbackGenerator.FeedbackStyle) {
        UIImpactFeedbackGenerator(style: style).impactOccurred()
    }
    static func success() {
        UINotificationFeedbackGenerator().notificationOccurred(.success)
    }
}

#if DEBUG
extension RecordingModel {
    /// Puts the model in a running take with fake values so the screen can be seen without a microphone.
    /// `-skjaldRoute recording:<state>`: live | paused | noisy | storage | long | call | battery | consent | strict | saving
    func debugPresent(_ state: String) {
        reset()
        phase = state == "saving" ? .saving : .live
        clockBase = state == "long" ? 2 * 3600 + 5 : 754
        clockAt = Date()
        debugPaused = state == "paused"
        debugHeard = ["da", "en"]
        debugLine = state == "paused" ? "" : "Okay, so first half in week 41, rest the week after."
        markers = [120, 340, 610]
        notes = [RecordingNote(t: 95, text: "Ask Mette about the budget"), RecordingNote(t: 410, text: "Send the revised plan Friday")]
        playbackNotice = state == "bluetooth" ? "Playing through Bluetooth. Review this recording on speakers or wired headphones." : nil
        if state == "storage" { freeBytes = 300 * 1024 * 1024 }
        if state == "noisy" { recentConfidences = [0.2, 0.3, 0.9, 0.1] }
        if state == "call" { interruptedAt = 300 }
        if state == "battery" { lowBattery = 0.08 }
        if state == "consent" || state == "strict" {
            consentSettings = ConsentSettings(region: state == "strict" ? "DE" : "DK", strict: state == "strict", language: "en", source: "user")
            announce = true
            held = state == "strict"
            consentPending = true
            if state == "strict" { participants = [ConsentParticipantState(name: "Mette", agreed: true), ConsentParticipantState(name: "Jonas", agreed: false)] }
        }
    }
}
#endif
