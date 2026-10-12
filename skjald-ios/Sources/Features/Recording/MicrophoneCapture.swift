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
        /// The audio session would not activate (`AudioSessionActivation`): a call, another app, or
        /// the app not being on screen. `code` is what iOS said, for the diagnostics.
        case sessionUnavailable(AudioSessionActivation.Decision, code: Int)

        var errorDescription: String? {
            switch self {
            case .permissionDenied: return "Microphone access is off. Turn it on for Skjald in Settings."
            case .noInput: return "There is no microphone to record from."
            case .converter: return "The microphone's format could not be read."
            case .sessionUnavailable(let decision, _):
                return AudioSessionActivation.message(decision, device: deviceWordNow())
            }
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
    /// The route changed (a headset or Bluetooth device came or went): the capture has already
    /// carried on if it could.
    var onRouteChange: (() -> Void)?

    static let sampleRate = 16_000.0

    private let engine = AVAudioEngine()
    private let queue = DispatchQueue(label: "skjald.microphone", qos: .userInitiated)
    private var running = false
    private var paused = false
    private var observers: [NSObjectProtocol] = []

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
    /// The `audio` background mode (Info.plist) keeps the capture alive with the screen locked.
    @MainActor
    private func configureSession() async throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playAndRecord, mode: .default, options: [.allowBluetooth, .defaultToSpeaker])
        try await Self.activate(session)
    }

    /// Reactivates the session iOS left inactive after an interruption.
    @MainActor
    func reactivate() async throws {
        try await Self.activate(AVAudioSession.sharedInstance())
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
    }

    /// Releases the microphone (the orange dot goes out) without ending the take.
    func pause() {
        paused = true
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
    }

    @MainActor
    func resume() async throws {
        paused = false
        try await reactivate()
        try startEngine()
    }

    func stop() {
        running = false
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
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
        let samples = Array(UnsafeBufferPointer(start: channel, count: Int(out.frameLength)))
        queue.async { [weak self] in self?.onSamples?(samples) }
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
                try? self.startEngine()
            }
        })
        // A headset connected or dropped: the input format changed under the tap.
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { [weak self] _ in
            guard let self, self.running, !self.paused, !self.engine.isRunning else { return }
            try? self.startEngine()
        })
    }

    /// Headset unplugged, Bluetooth connected, the category changed under us: the input format may
    /// have changed, so a stopped engine is started again, and the screen is told (its Bluetooth notice).
    private func routeChanged(_ note: Notification) {
        guard running else { return }
        let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt ?? 0
        switch AVAudioSession.RouteChangeReason(rawValue: raw) {
        case .newDeviceAvailable, .oldDeviceUnavailable, .override, .categoryChange:
            if !paused, !engine.isRunning { try? startEngine() }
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
