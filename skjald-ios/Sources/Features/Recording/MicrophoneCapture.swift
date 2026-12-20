import AVFoundation
import CallKit
import UIKit

/// The microphone: configures `AVAudioSession`, taps `AVAudioEngine`, converts to 16 kHz mono
/// `Float` and hands the samples on. Everything that decides what happens to them (the consent
/// hold, the file, the transcript) is the Rust core's (`recording_push_audio`).
///
/// Written against the iOS SDK and NOT run on a device: category, route changes and interruptions
/// need a real phone to confirm (see the stream report).
final class MicrophoneCapture {
    enum CaptureError: LocalizedError {
        case permissionDenied
        case noInput
        case converter
        /// The chosen microphone left the session (a USB or Bluetooth input unplugged or turned off).
        case inputGone
        /// The audio session would not activate (`AudioSessionActivation`): a call, another app, or
        /// the app not being on screen. `code` is what iOS said, for the diagnostics.
        case sessionUnavailable(AudioSessionActivation.Decision, code: Int)

        var errorDescription: String? {
            switch self {
            case .permissionDenied: return "Microphone access is off. Turn it on for Skjald in Settings."
            case .noInput: return "There is no microphone to record from."
            case .converter: return "The microphone's format could not be read."
            case .inputGone: return "That microphone is not connected any more."
            case .sessionUnavailable(let decision, _):
                return AudioSessionActivation.message(decision, device: deviceWordNow())
            }
        }
    }

    /// One microphone the session offers, so the screen can list them without holding a port.
    struct Input: Identifiable, Equatable {
        let uid: String
        let name: String
        let portType: String
        var id: String { uid }
        /// "Built-in", "USB", "Bluetooth": the menu's second line.
        var kindLabel: String { CaptureInputRules.kind(portType: portType).label }

        init(uid: String, name: String, portType: String) {
            self.uid = uid
            self.name = name
            self.portType = portType
        }

        init(_ port: AVAudioSessionPortDescription) {
            self.init(uid: port.uid, name: port.portName, portType: port.portType.rawValue)
        }
    }

    enum Interruption {
        case began
        case ended(shouldResume: Bool)
    }

    /// 16 kHz mono samples, on a background queue.
    var onSamples: (([Float]) -> Void)?
    /// A call, Siri or another app took the microphone, or gave it back.
    var onInterruption: ((Interruption) -> Void)?
    /// The buffer's peak, 0 to 1, at most once every `meteringInterval` (and 0 when the capture pauses
    /// or stops). The screen draws the level meter from it.
    var onPeak: ((Float) -> Void)?
    /// The route changed (a headset or Bluetooth device came or went): the capture has already
    /// carried on if it could.
    var onRouteChange: (() -> Void)?
    /// No samples have come in for `reportAfter` seconds although the capture was started again (`true`), or they came back (`false`).
    /// The screen says so: without this a Bluetooth connect or a headset unplug can leave a take recording silence.
    var onStall: ((Bool) -> Void)?

    static let sampleRate = 16_000.0
    /// How often the level meter is fed. 10 a second is smooth and free: the work is one pass over the
    /// converted buffer, on the audio thread.
    static let meteringInterval: TimeInterval = 0.1
    /// Without samples for this long the engine is started again, and again every this many seconds.
    static let stallAfter: TimeInterval = 3
    /// Without samples for this long, with the engine started again at least once, the screen is told.
    static let reportAfter: TimeInterval = 6

    private let engine = AVAudioEngine()
    private let queue = DispatchQueue(label: "skjald.microphone", qos: .userInitiated)
    private var running = false
    private var paused = false

    /// The engine is on the input and the meter is fed. True during the room check too, where no
    /// take exists yet and the samples go nowhere.
    var isArmed: Bool { running }
    private var observers: [NSObjectProtocol] = []
    /// The input the person chose, by port uid; nil means the system's route. It is applied again
    /// whenever the session is configured, since a call or a route change drops the preference.
    private var preferredInputUID: String?
    /// The audio thread only.
    private var lastPeakAt: TimeInterval = 0

    // The no-samples watchdog. `lastSampleAt` moves on every converted buffer (the audio thread), so it has a lock.
    private let health = NSLock()
    private var lastSampleAt = Date()
    private var lastRestartAt = Date()
    private var stallReported = false
    private var watchdog: Task<Void, Never>?

    // MARK: Permission

    static func requestPermission() async -> Bool {
        if #available(iOS 17.0, *) {
            return await AVAudioApplication.requestRecordPermission()
        }
        return await withCheckedContinuation { continuation in
            AVAudioSession.sharedInstance().requestRecordPermission { continuation.resume(returning: $0) }
        }
    }

    // MARK: Session

    /// Play-and-record so a call or a notification sound does not fight the session, Bluetooth
    /// headsets can be the microphone, and the speaker (not the earpiece) is the default output.
    /// The mode is `measurement`: this app records a room, not a voice call, so the system's
    /// voice-processing chain (which tunes for a phone held to the ear) stays out of the take.
    /// The `audio` background mode (Info.plist) keeps the capture alive with the screen locked.
    @MainActor
    private func configureSession() async throws {
        let session = AVAudioSession.sharedInstance()
        let room = CaptureInputRules.room
        try session.setCategory(
            AVAudioSession.Category(rawValue: room.category),
            mode: AVAudioSession.Mode(rawValue: room.mode),
            options: [.allowBluetooth, .defaultToSpeaker]
        )
        try await Self.activate(session)
        preferInput()
    }

    /// The chosen microphone, else the first room microphone the session offers. `playAndRecord` can
    /// leave the receiver as the input after a call; that one can never hear a table.
    @MainActor
    private func preferInput() {
        let session = AVAudioSession.sharedInstance()
        let ports = session.availableInputs ?? []
        if let uid = preferredInputUID, let port = ports.first(where: { $0.uid == uid }) {
            try? session.setPreferredInput(port)
            return
        }
        let index = CaptureInputRules.preferredIndex(
            current: session.currentRoute.inputs.first?.portType.rawValue,
            available: ports.map { $0.portType.rawValue }
        )
        if let index { try? session.setPreferredInput(ports[index]) }
    }

    /// Every microphone the session offers now (built in, USB, Bluetooth, wired).
    @MainActor
    static func availableInputs() -> [Input] {
        (AVAudioSession.sharedInstance().availableInputs ?? []).map { Input($0) }
    }

    /// The microphone the take is actually reading, after the session's own routing.
    @MainActor
    static func currentInput() -> Input? {
        AVAudioSession.sharedInstance().currentRoute.inputs.first.map { Input($0) }
    }

    /// Chooses the microphone for this take and the ones after it; nil goes back to the system's route.
    @MainActor
    func selectInput(uid: String?) throws {
        let session = AVAudioSession.sharedInstance()
        guard let uid else {
            try? session.setPreferredInput(nil)
            preferredInputUID = nil
            return
        }
        guard let port = session.availableInputs?.first(where: { $0.uid == uid }) else {
            throw CaptureError.inputGone
        }
        try session.setPreferredInput(port)
        preferredInputUID = uid
    }

    /// Picks the new input up while a take runs: the engine is built again on it, the way a route
    /// change is handled.
    @MainActor
    func applyInputChange() {
        guard running, !paused else { return }
        restartEngine("the microphone changed")
    }

    /// Reactivates the session iOS left inactive after an interruption and keeps the chosen microphone.
    @MainActor
    func reactivate() async throws {
        try await Self.activate(AVAudioSession.sharedInstance())
        preferInput()
    }

    /// `setActive(true)`, with "Session activation failed" turned into what a person can act on.
    /// A call (phone, FaceTime, VoIP) keeps the audio for itself and the error is reported in words
    /// (Magnus's report: `'!pri'` 561017449). The app not being in the foreground yet, when a
    /// Shortcut or a reminder's Record starts the take, clears itself and is waited out
    /// (`AudioSessionActivation`).
    private static func activate(_ session: AVAudioSession) async throws {
        var attempt = 0
        while true {
            do {
                try session.setActive(true)
                return
            } catch let error as NSError {
                let decision = AudioSessionActivation.decide(
                    code: error.code, inCall: inCall, foreground: await isForeground, attempt: attempt)
                switch decision {
                case .retry:
                    attempt += 1
                    // A cancelled wait (the screen went away) is not an error of its own: the next try reports.
                    try? await Task.sleep(nanoseconds: UInt64(AudioSessionActivation.retryDelay * 1_000_000_000))
                case .other:
                    throw error
                case .inCall, .microphoneBusy, .notOnScreen:
                    throw CaptureError.sessionUnavailable(decision, code: error.code)
                }
            }
        }
    }

    /// A phone, FaceTime or CallKit (VoIP) call is under way on this device.
    private static var inCall: Bool {
        CXCallObserver().calls.contains { !$0.hasEnded }
    }

    @MainActor
    private static var isForeground: Bool {
        UIApplication.shared.applicationState == .active
    }

    // MARK: Start / pause / stop

    @MainActor
    func start() async throws {
        try await configureSession()
        try startEngine()
        running = true
        observe()
        resetHealth()
        startWatchdog()
    }

    /// Releases the microphone (the orange dot goes out) without ending the take.
    func pause() {
        paused = true
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        publishPeak(0)
    }

    @MainActor
    func resume() async throws {
        paused = false
        try await reactivate()
        try startEngine()
        resetHealth()
    }

    func stop() {
        running = false
        watchdog?.cancel()
        watchdog = nil
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        publishPeak(0)
    }

    private func startEngine() throws {
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw CaptureError.noInput }
        guard
            let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Self.sampleRate, channels: 1, interleaved: false),
            let converter = AVAudioConverter(from: format, to: target)
        else { throw CaptureError.converter }

        input.removeTap(onBus: 0)
        input.installTap(onBus: 0, bufferSize: 4096, format: format) { [weak self] buffer, _ in
            self?.convert(buffer, with: converter, to: target)
        }
        engine.prepare()
        try engine.start()
    }

    private func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter, to target: AVAudioFormat) {
        let ratio = target.sampleRate / buffer.format.sampleRate
        let capacity = AVAudioFrameCount(Double(buffer.frameLength) * ratio) + 64
        guard let out = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else { return }
        var consumed = false
        var error: NSError?
        converter.convert(to: out, error: &error) { _, status in
            if consumed {
                status.pointee = .noDataNow
                return nil
            }
            consumed = true
            status.pointee = .haveData
            return buffer
        }
        guard error == nil, out.frameLength > 0, let channel = out.floatChannelData?[0] else { return }
        noteSample()
        notePeak(channel, count: Int(out.frameLength))
        // During the room check nobody reads the samples: the meter is all there is, so skip the copy.
        guard let sink = onSamples else { return }
        let samples = Array(UnsafeBufferPointer(start: channel, count: Int(out.frameLength)))
        queue.async { sink(samples) }
    }

    /// The buffer's peak for the level meter, throttled to `meteringInterval`. Runs on the audio
    /// thread: no locks, no allocation, and the hop to the screen is the only cost.
    private func notePeak(_ samples: UnsafePointer<Float>, count: Int) {
        let now = Date().timeIntervalSinceReferenceDate
        guard now - lastPeakAt >= Self.meteringInterval else { return }
        lastPeakAt = now
        var peak: Float = 0
        for i in 0..<count {
            let value = abs(samples[i])
            if value > peak { peak = value }
        }
        publishPeak(peak)
    }

    private func publishPeak(_ peak: Float) {
        DispatchQueue.main.async { [weak self] in self?.onPeak?(peak) }
    }

    // MARK: No-samples watchdog

    private func resetHealth() {
        health.lock()
        lastSampleAt = Date()
        lastRestartAt = Date()
        stallReported = false
        health.unlock()
    }

    /// A converted buffer arrived: the microphone is alive. Tells the screen if it had been reported silent.
    private func noteSample() {
        health.lock()
        lastSampleAt = Date()
        let recovered = stallReported
        stallReported = false
        health.unlock()
        if recovered { DispatchQueue.main.async { [weak self] in self?.onStall?(false) } }
    }

    /// Starts the engine again after the system stopped it. A failure is written to the diagnostics and left to the
    /// watchdog, which tries again every few seconds and tells the screen when nothing comes in: a Bluetooth headset
    /// often takes a moment before the input can start.
    private func restartEngine(_ why: String) {
        do {
            try startEngine()
        } catch {
            diagNote(category: "recording", message: "could not start the microphone again (\(why)): \(error)")
        }
    }

    private func startWatchdog() {
        watchdog?.cancel()
        watchdog = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                guard let self, !Task.isCancelled else { return }
                await self.checkHealth()
            }
        }
    }

    @MainActor
    private func checkHealth() async {
        guard running, !paused else { return }
        let now = Date()
        health.lock()
        let silence = now.timeIntervalSince(lastSampleAt)
        let sinceRestart = now.timeIntervalSince(lastRestartAt)
        let reported = stallReported
        health.unlock()
        guard silence >= Self.stallAfter else { return }
        if sinceRestart >= Self.stallAfter {
            health.lock()
            lastRestartAt = now
            health.unlock()
            diagNote(category: "recording", message: "no audio for \(Int(silence)) s, starting the microphone again")
            try? await reactivate()
            guard running, !paused else { return }
            restartEngine("no audio came in")
        }
        if silence >= Self.reportAfter, !reported {
            health.lock()
            stallReported = true
            health.unlock()
            onStall?(true)
        }
    }

    // MARK: Interruptions and route changes

    private func observe() {
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            guard
                let info = note.userInfo,
                let raw = info[AVAudioSessionInterruptionTypeKey] as? UInt,
                let type = AVAudioSession.InterruptionType(rawValue: raw)
            else { return }
            switch type {
            case .began:
                self?.onInterruption?(.began)
            case .ended:
                var shouldResume = false
                if let options = info[AVAudioSessionInterruptionOptionKey] as? UInt {
                    shouldResume = AVAudioSession.InterruptionOptions(rawValue: options).contains(.shouldResume)
                }
                self?.onInterruption?(.ended(shouldResume: shouldResume))
            @unknown default:
                break
            }
        })
        observers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            self?.routeChanged(note)
        })
        // The audio daemon restarted (rare): everything built on the session has to be built again.
        observers.append(center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { [weak self] _ in
            guard let self, self.running, !self.paused else { return }
            Task { @MainActor [weak self] in
                guard let self, self.running, !self.paused else { return }
                try? await self.configureSession()
                self.restartEngine("the audio services were reset")
            }
        })
        // A headset connected or dropped: the input format changed under the tap.
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { [weak self] _ in
            guard let self, self.running, !self.paused, !self.engine.isRunning else { return }
            self.restartEngine("the input changed")
        })
    }

    /// Headset unplugged, Bluetooth connected, the category changed under us: the input format may
    /// have changed, so a stopped engine is started again, and the screen is told (its Bluetooth notice).
    private func routeChanged(_ note: Notification) {
        guard running else { return }
        let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt ?? 0
        switch AVAudioSession.RouteChangeReason(rawValue: raw) {
        case .newDeviceAvailable, .oldDeviceUnavailable, .override, .categoryChange:
            if !paused, !engine.isRunning { restartEngine("the route changed") }
            onRouteChange?()
        default:
            break
        }
    }

    // MARK: Route

    /// True when audio plays out through Bluetooth (recordings can sound sped up or distorted
    /// through it; the recording itself is fine).
    static var playbackIsBluetooth: Bool {
        AVAudioSession.sharedInstance().currentRoute.outputs.contains {
            [.bluetoothA2DP, .bluetoothHFP, .bluetoothLE].contains($0.portType)
        }
    }
}
