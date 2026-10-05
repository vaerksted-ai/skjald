import AVFoundation
import Foundation

/// Compact audio. A take is written as a growing 16 kHz WAV (about 115 MB an hour) so a crash loses
/// nothing; after Stop it is encoded to AAC in an `.m4a` (about a tenth of that), the way the
/// Tauri app keeps it. The encoding is here (AVFoundation); the decision to let the `.m4a` replace the
/// WAV is the core's (`recordingFinishCompaction` decodes the copy with its own decoder, compares
/// it with the WAV and only then swaps), so a bad encode can never cost a recording.
enum AudioCompactor {
    enum CompactError: LocalizedError {
        case noWav
        case empty
        var errorDescription: String? {
            switch self {
            case .noWav: return "There is no recording to compress here."
            case .empty: return "The recording is empty."
            }
        }
    }

    /// The name the core expects for the half-written copy (`COMPACTING_FILE` in
    /// skjald-core/src/recording/compact.rs). Never `audio.m4a`, so a crash mid-encode leaves the WAV
    /// as the only audio.
    static let compactingFileName = "audio-compacting.m4a"

    /// Encodes `<folder>/audio.wav` to `<folder>/audio-compacting.m4a` (AAC-LC, 16 kHz mono, 32 kbit/s:
    /// the same settings the Watch records with, plenty for speech). Reads in 10 second blocks, so
    /// memory stays flat for a three-hour take.
    @discardableResult
    static func encode(folder: URL) throws -> URL {
        let wav = folder.appendingPathComponent("audio.wav")
        let out = folder.appendingPathComponent(compactingFileName)
        guard FileManager.default.fileExists(atPath: wav.path) else { throw CompactError.noWav }
        try? FileManager.default.removeItem(at: out)

        let source = try AVAudioFile(forReading: wav)
        guard source.length > 0 else { throw CompactError.empty }
        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatMPEG4AAC,
            AVSampleRateKey: 16_000,
            AVNumberOfChannelsKey: 1,
            AVEncoderBitRateKey: 32_000,
        ]
        do {
            // The file is finished when `target` goes away at the end of this scope: nothing may
            // read it before that.
            let target = try AVAudioFile(forWriting: out, settings: settings, commonFormat: .pcmFormatFloat32, interleaved: false)
            let capacity: AVAudioFrameCount = 16_000 * 10
            guard let buffer = AVAudioPCMBuffer(pcmFormat: source.processingFormat, frameCapacity: capacity) else {
                throw CompactError.empty
            }
            while source.framePosition < source.length {
                try source.read(into: buffer, frameCount: capacity)
                if buffer.frameLength == 0 { break }
                try target.write(from: buffer)
            }
        } catch {
            try? FileManager.default.removeItem(at: out)
            throw error
        }
        return out
    }
}
