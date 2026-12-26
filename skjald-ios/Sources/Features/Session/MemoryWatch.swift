import Foundation
import UIKit

/// Writes the app's memory to the diagnostics log while it is high, so that a kill for passing the limit leaves a trail: what
/// the memory was, and when it grew. On an iPhone 13 iOS stops the app near 2,000 MB. Numbers only, nothing about content.
///
/// A line is written when the footprint passes 800 MB, each time it has grown by another 150 MB since the last line, and every
/// 10 seconds while it stays above 1,000 MB. Below 800 MB nothing is written.
enum MemoryWatch {
    private static var task: Task<Void, Never>?
    private static var warningObserver: NSObjectProtocol?

    /// Set once the core is open: what a memory warning frees (the speech model; it loads again on the next speech).
    @MainActor static var onWarning: (() -> Void)?
    private static let lock = NSLock()
    private static var writeUps = 0
    /// Write-ups running now. A write-up has freed the speech model already.
    static func writeUpStarted() { lock.lock(); writeUps += 1; lock.unlock() }
    static func writeUpEnded() { lock.lock(); writeUps -= 1; lock.unlock() }
    static var writingUp: Bool { lock.lock(); defer { lock.unlock() }; return writeUps > 0 }

    static func start() {
        guard task == nil else { return }
        // iOS's own warning, before it stops the app: free what can be freed and leave a line in the log.
        warningObserver = NotificationCenter.default.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated {
                diagNote(category: "memory", message: "memory warning at \(ProcessMemory.footprintMB() ?? -1) MB in use")
                if RuntimeSafeguards.shouldReleaseSpeechModelOnWarning(writingUp: writingUp) { onWarning?() }
            }
        }
        task = Task.detached(priority: .utility) {
            var lastLogged = 0
            var lastAt = Date.distantPast
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                guard let mb = ProcessMemory.footprintMB() else { continue }
                if mb < 800 { lastLogged = 0; continue }
                let grew = mb >= lastLogged + 150
                let stillHigh = mb >= 1000 && Date().timeIntervalSince(lastAt) >= 10
                if lastLogged == 0 || grew || stillHigh {
                    diagNote(category: "memory", message: "\(mb) MB in use")
                    lastLogged = mb
                    lastAt = Date()
                }
            }
        }
    }
}
