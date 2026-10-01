import AVFoundation
import Foundation

/// Plays the session's recording (useSessionAudio.ts): tap a line to hear it, the player on the
/// Transcript tab. Streams from disk through AVAudioPlayer.
@MainActor
final class SessionAudio: ObservableObject {
    @Published private(set) var playing = false
    /// Seconds.
    @Published private(set) var current: Double = 0
    @Published private(set) var duration: Double

    private var player: AVAudioPlayer?
    private var timer: Timer?

    var available: Bool { player != nil }

    init(fallbackDuration: Double = 0) { duration = fallbackDuration }

    deinit { timer?.invalidate() }

    /// Points the player at the recording (nil when the session has none).
    func load(path: String?, fallbackDuration: Double) {
        guard path != currentPath else { return }
        currentPath = path
        stopTimer()
        player?.stop()
        player = nil
        playing = false
        current = 0
        duration = fallbackDuration
        guard let path else { return }
        do {
            let p = try AVAudioPlayer(contentsOf: URL(fileURLWithPath: path))
            p.prepareToPlay()
            player = p
            if p.duration.isFinite, p.duration > 0 { duration = p.duration }
        } catch {
            player = nil
        }
    }

    private var currentPath: String?

    func toggle() { playing ? pause() : play() }

    /// Seek to `t` seconds and play (tap a line).
    func playFrom(_ t: Double) {
        guard let player else { return }
        player.currentTime = max(0, t)
        current = max(0, t)
        play()
    }

    func pause() {
        player?.pause()
        playing = false
        stopTimer()
    }

    func stop() {
        player?.stop()
        playing = false
        stopTimer()
    }

    private func play() {
        guard let player else { return }
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default)
        try? AVAudioSession.sharedInstance().setActive(true)
        if player.play() {
            playing = true
            startTimer()
        }
    }

    private func startTimer() {
        stopTimer()
        timer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, let player = self.player else { return }
                self.current = player.currentTime
                if !player.isPlaying { self.playing = false; self.stopTimer() }
            }
        }
    }

    private func stopTimer() {
        timer?.invalidate()
        timer = nil
    }
}
