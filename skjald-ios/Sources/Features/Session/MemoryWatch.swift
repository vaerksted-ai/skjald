import Foundation

/// Writes the app's memory to the diagnostics log while it is high, so that a kill for passing the limit leaves a trail: what
/// the memory was, and when it grew. On an iPhone 13 iOS stops the app near 2,000 MB. Numbers only, nothing about content.
///
/// A line is written when the footprint passes 800 MB, each time it has grown by another 150 MB since the last line, and every
/// 10 seconds while it stays above 1,000 MB. Below 800 MB nothing is written.
enum MemoryWatch {
    private static var task: Task<Void, Never>?

    static func start() {
        guard task == nil else { return }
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
