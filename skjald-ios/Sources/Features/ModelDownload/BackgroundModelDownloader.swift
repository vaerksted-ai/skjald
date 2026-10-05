import Foundation

/// Model downloads that survive a locked phone and a left app: the Swift side of the core's `ModelFileDownloader` seam
/// (`skjald-ffi/src/onboarding.rs`).
///
/// A download run by the core's own HTTP client stops when iOS suspends the app. A *background* `URLSession` is run by
/// the system, goes on with the phone locked, retries when the connection comes back, and wakes the app when a file is
/// whole. `download` waits for that and returns once the file is at `dest`; the core then validates it, as it did before.
///
/// If the app is killed meanwhile the system still finishes the file; on the next launch the session is recreated, the
/// delegate gets the finished file, and it is moved into place from the destination remembered in `UserDefaults`
/// (nobody is waiting for it then, and the models screens simply find the file).
final class BackgroundModelDownloader: NSObject, ModelFileDownloader, URLSessionDownloadDelegate, @unchecked Sendable {
    static let shared = BackgroundModelDownloader()
    static let sessionIdentifier = "skjald.vaerksted.ai.model-download"

    private let lock = NSLock()
    private var received: [String: UInt64] = [:]
    private var waiters: [String: CheckedContinuation<Void, Error>] = [:]
    private var eventsCompletionHandler: (() -> Void)?
    private let defaults = UserDefaults.standard

    private lazy var session: URLSession = {
        let config = URLSessionConfiguration.background(withIdentifier: Self.sessionIdentifier)
        config.sessionSendsLaunchEvents = true
        config.isDiscretionary = false          // the person is waiting for it
        config.allowsCellularAccess = true
        config.waitsForConnectivity = true      // a dropped connection resumes by itself
        config.timeoutIntervalForResource = 24 * 60 * 60
        return URLSession(configuration: config, delegate: self, delegateQueue: nil)
    }()

    private override init() { super.init() }

    /// Recreates the session at launch, so a relaunch for a finished file has a delegate to receive it. From `App.init`.
    func resume() { _ = session }

    private func destKey(_ key: String) -> String { "skjald.model-download.dest.\(key)" }

    // MARK: ModelFileDownloader

    func download(key: String, url: String, dest: String, expectedBytes: UInt64) async throws {
        guard let address = URL(string: url) else { throw SkjaldError.Failed(message: "Not a valid address: \(url)") }
        defaults.set(dest, forKey: destKey(key))
        try? FileManager.default.createDirectory(
            at: URL(fileURLWithPath: dest).deletingLastPathComponent(), withIntermediateDirectories: true)
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            lock.lock()
            waiters[key] = continuation
            received[key] = 0
            lock.unlock()
            // A transfer for this file from an earlier launch is picked up instead of started again.
            session.getAllTasks { [self] tasks in
                if let existing = tasks.first(where: { $0.taskDescription == key && $0.state != .completed }) {
                    existing.resume()
                } else {
                    let task = session.downloadTask(with: address)
                    task.taskDescription = key
                    task.resume()
                }
            }
        }
    }

    func received(key: String) -> UInt64 {
        lock.lock(); defer { lock.unlock() }
        return received[key] ?? 0
    }

    func cancel(key: String) {
        session.getAllTasks { tasks in
            tasks.filter { $0.taskDescription == key }.forEach { $0.cancel() }
        }
    }

    // MARK: URLSessionDownloadDelegate

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64,
                    totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
        guard let key = downloadTask.taskDescription else { return }
        lock.lock(); received[key] = UInt64(max(0, totalBytesWritten)); lock.unlock()
    }

    /// The file is whole: it must be moved now, the temporary one is deleted when this returns.
    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
        guard let key = downloadTask.taskDescription, let dest = defaults.string(forKey: destKey(key)) else { return }
        if let http = downloadTask.response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            finish(key, error: SkjaldError.Failed(message: "The server answered \(http.statusCode)"))
            return
        }
        do {
            let target = URL(fileURLWithPath: dest)
            try? FileManager.default.removeItem(at: target)
            try FileManager.default.moveItem(at: location, to: target)
            var values = URLResourceValues()
            values.isExcludedFromBackup = true      // a model can be downloaded again; it is not worth iCloud space
            var excluded = target
            try? excluded.setResourceValues(values)
            defaults.removeObject(forKey: destKey(key))
            finish(key, error: nil)
        } catch {
            finish(key, error: SkjaldError.Failed(message: "The file could not be moved into place: \(error.localizedDescription)"))
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        // Success was handled when the file arrived; only a failure is left to report.
        guard let error, let key = task.taskDescription else { return }
        let cancelled = (error as NSError).code == NSURLErrorCancelled
        defaults.removeObject(forKey: destKey(key))
        finish(key, error: SkjaldError.Failed(message: cancelled ? "CANCELLED: Download cancelled" : "Download failed: \(error.localizedDescription)"))
    }

    private func finish(_ key: String, error: Error?) {
        lock.lock()
        let waiter = waiters.removeValue(forKey: key)
        lock.unlock()
        if let error { waiter?.resume(throwing: error) } else { waiter?.resume() }
    }

    // MARK: Relaunch for a finished transfer

    func handleEvents(identifier: String, completionHandler: @escaping () -> Void) {
        guard identifier == Self.sessionIdentifier else {
            completionHandler()
            return
        }
        lock.lock(); eventsCompletionHandler = completionHandler; lock.unlock()
        _ = session
    }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        lock.lock()
        let handler = eventsCompletionHandler
        eventsCompletionHandler = nil
        lock.unlock()
        DispatchQueue.main.async { handler?() }
    }
}

/// Registers the downloader with the core and recreates the session. Once, from `App.init`.
enum ModelDownloadWiring {
    static func install() {
        BackgroundModelDownloader.shared.resume()
        modelSetFileDownloader(downloader: BackgroundModelDownloader.shared)
    }
}
