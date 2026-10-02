#if DEBUG
import Foundation

/// `-skjaldPlantCrashedTake [seconds]`: leaves a take on disk exactly as a crash would, so the recovery
/// card can be seen and walked through in the Simulator (there is no microphone to crash with). A
/// folder under `skjald-recordings/` with a WAV whose header is stale (it says 3 s; the file holds
/// `seconds`, default 31 minutes, sparse so it costs no disk), a journal with a marker and a note,
/// and `take-info.json`. The core's recovery then repairs the header like it would after a real crash.
enum RecoveryDebug {
    static var requested: Bool { ProcessInfo.processInfo.arguments.contains("-skjaldPlantCrashedTake") }

    static func plant(appDataDir: URL) {
        let args = ProcessInfo.processInfo.arguments
        var seconds = 31 * 60
        if let i = args.firstIndex(of: "-skjaldPlantCrashedTake"), args.indices.contains(i + 1), let n = Int(args[i + 1]) { seconds = n }
        let name = "Weekly sync_2026-10-01_10-00"
        let folder = appDataDir.appendingPathComponent("skjald-recordings", isDirectory: true).appendingPathComponent(name, isDirectory: true)
        let fm = FileManager.default
        guard !fm.fileExists(atPath: folder.path) else {
            NotificationCenter.default.post(name: .skjaldTakeRecoverable, object: nil)
            return
        }
        try? fm.createDirectory(at: folder, withIntermediateDirectories: true)

        // A WAV header for 3 s of 16 kHz mono 16-bit, then the real length of zeros.
        func le32(_ v: UInt32) -> [UInt8] { [UInt8(v & 255), UInt8((v >> 8) & 255), UInt8((v >> 16) & 255), UInt8((v >> 24) & 255)] }
        func le16(_ v: UInt16) -> [UInt8] { [UInt8(v & 255), UInt8(v >> 8)] }
        let stale: UInt32 = 3 * 16_000 * 2
        var header: [UInt8] = Array("RIFF".utf8) + le32(36 + stale) + Array("WAVEfmt ".utf8) + le32(16)
        header += le16(1) + le16(1) + le32(16_000) + le32(32_000) + le16(2) + le16(16)
        header += Array("data".utf8) + le32(stale)
        let path = folder.appendingPathComponent("audio.wav")
        fm.createFile(atPath: path.path, contents: Data(header))
        if let handle = try? FileHandle(forWritingTo: path) {
            try? handle.truncate(atOffset: UInt64(44 + seconds * 16_000 * 2))
            try? handle.close()
        }
        let journal = #"{"markers":[95.5],"notes":[{"t":120.0,"text":"Ask about the budget"}]}"#
        try? journal.write(to: folder.appendingPathComponent("extras-journal.json"), atomically: true, encoding: .utf8)
        let info = #"{"title":"Weekly sync","started_at":"2026-10-01T10:00:00+00:00","calendar_event":null,"consent":null,"gaps":[]}"#
        try? info.write(to: folder.appendingPathComponent("take-info.json"), atomically: true, encoding: .utf8)
        NotificationCenter.default.post(name: .skjaldTakeRecoverable, object: nil)
    }
}
#endif
