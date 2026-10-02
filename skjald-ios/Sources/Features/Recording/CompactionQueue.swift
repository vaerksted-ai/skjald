import Foundation

/// Encodes finished takes in the background, one at a time, and never while a take is being
/// recorded (it would compete with the live transcript for the CPU). A paused or interrupted take is
/// still a live take: compaction waits for Stop. Anything left over (the app was closed mid-encode,
/// or a take from before this existed) is found at launch.
@MainActor
final class CompactionQueue {
    static let shared = CompactionQueue()

    private var pending: [String] = []
    private var running = false
    /// Bytes saved since launch (WAV minus m4a), for a log line and the harness.
    private(set) var savedBytes: Int64 = 0

    /// A take that has just been saved.
    func schedule(folder: String?) {
        guard let folder, !pending.contains(folder) else { return }
        pending.append(folder)
        Task { await drain() }
    }

    /// Takes whose WAV is still there, found by the core (launch).
    func sweep(core: SkjaldCore) async {
        let folders = await core.recordingUncompactedFolders()
        for folder in folders where !pending.contains(folder) { pending.append(folder) }
        await drain()
    }

    /// A recording ended or was discarded: whatever waited goes on.
    func resume() { Task { await drain() } }

    private func drain() async {
        guard !running else { return }
        running = true
        defer { running = false }
        while let folder = pending.first {
            if RecordingModel.shared.phase != .idle { return }
            pending.removeFirst()
            await compact(folder)
        }
    }

    private func compact(_ folder: String) async {
        let url = URL(fileURLWithPath: folder, isDirectory: true)
        do {
            // Low priority: the encode is minutes of CPU for an hour of audio.
            try await Task.detached(priority: .utility) { try AudioCompactor.encode(folder: url) }.value
            let core = try await RecordingCore.shared.core()
            let done = try await core.recordingFinishCompaction(folder: folder)
            savedBytes += Int64(done.wavBytes) - Int64(done.m4aBytes)
        } catch {
            // The WAV is still there and everything works with it; the next launch tries again.
            try? FileManager.default.removeItem(at: url.appendingPathComponent(AudioCompactor.compactingFileName))
            NSLog("Skjald: compacting %@ failed: %@", folder, String(describing: error))
        }
    }
}
