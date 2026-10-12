import Foundation
import Network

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
///
/// The rules of the Models page (`ModelDownloadRules`) are applied here, before a transfer starts: there must be twice
/// the model's size free, else it throws `NO_SPACE:`; off Wi-Fi a transfer waits ("Waiting for Wi-Fi") when the Settings
/// switch is on or the model is over the cellular cap, until Wi-Fi returns or the person taps `allowCellular`. A stopped
/// transfer keeps what it had (`cancel(byProducingResumeData:)`) and the next `download` for the file continues from it;
/// if the server will not continue, the file is fetched again from the start without the person doing anything.
final class BackgroundModelDownloader: NSObject, ModelFileDownloader, URLSessionDownloadDelegate, @unchecked Sendable {
    static let shared = BackgroundModelDownloader()
    static let sessionIdentifier = "skjald.vaerksted.ai.model-download"

    private let lock = NSLock()
    private var received: [String: UInt64] = [:]
    private var waiters: [String: CheckedContinuation<Void, Error>] = [:]
    private var eventsCompletionHandler: (() -> Void)?
    private let defaults = UserDefaults.standard

    // MARK: Rules' inputs (replaced by the tests)

    /// "Download on Wi-Fi only" (the core's `models_wifi_only`). On until the app has read the setting; the Models
    /// page and `ModelDownloadWiring.install` keep it current.
    var wifiOnly: Bool {
        get { lock.lock(); defer { lock.unlock() }; return wifiOnlyValue }
        set { lock.lock(); wifiOnlyValue = newValue; lock.unlock(); reevaluateWaiting() }
    }
    private var wifiOnlyValue = true
    /// Free bytes for important usage on the volume that holds `path`.
    var freeSpace: (String) -> UInt64 = { path in
        let url = URL(fileURLWithPath: path).deletingLastPathComponent()
        let values = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return UInt64(max(0, values?.volumeAvailableCapacityForImportantUsage ?? Int64.max))
    }
    /// What the phone is on. Set by the path monitor; a test sets it by hand.
    var network: ModelDownloadRules.Network {
        get { lock.lock(); defer { lock.unlock() }; return networkValue }
        set { lock.lock(); networkValue = newValue; lock.unlock(); reevaluateWaiting() }
    }
    private var networkValue = ModelDownloadRules.Network.wifi
    private var monitor: NWPathMonitor?

    // MARK: Transfers the screens can show

    /// Where one file stands, for the Models page.
    struct Transfer: Equatable {
        enum State: Equatable { case running, waitingForWiFi, paused }
        let key: String
        let state: State
        /// The size the core announced (0 when unknown).
        let bytes: UInt64
        /// What had arrived (a paused transfer keeps it).
        let received: UInt64
    }

    /// Posted on the main queue whenever a transfer starts waiting, runs, pauses or ends.
    static let transfersChanged = Notification.Name("skjald.model-download.transfers-changed")

    private struct Waiting { let url: URL; let bytes: UInt64; var allowed: Bool }
    private var waiting: [String: Waiting] = [:]
    private var running: [String: UInt64] = [:]          // key -> announced bytes
    private var addresses: [String: URL] = [:]         // key -> where it is fetched from, for a fresh start
    private var resumed: Set<String> = []                // tasks that were started from resume data
    private var allowedOnCellular: Set<String> = []

    /// Every file the downloader is working on or holding resume data for.
    var transfers: [Transfer] {
        lock.lock(); defer { lock.unlock() }
        var out: [Transfer] = []
        for (key, w) in waiting { out.append(Transfer(key: key, state: .waitingForWiFi, bytes: w.bytes, received: 0)) }
        for (key, bytes) in running where waiting[key] == nil {
            out.append(Transfer(key: key, state: .running, bytes: bytes, received: received[key] ?? 0))
        }
        for (key, entry) in pausedEntries() where waiting[key] == nil && running[key] == nil {
            out.append(Transfer(key: key, state: .paused, bytes: entry.bytes, received: entry.received))
        }
        return out
    }

    /// The transfer for the model called `name` ("small-q5_1", "qwen3.5:2b"): its file's path contains the name once
    /// both are reduced to letters and digits.
    func transfer(matching name: String) -> Transfer? {
        let wanted = Self.squash(name)
        return transfers.first { Self.squash($0.key).contains(wanted) }
    }

    static func squash(_ text: String) -> String {
        String(text.lowercased().unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) })
    }

    private func changed() { DispatchQueue.main.async { NotificationCenter.default.post(name: Self.transfersChanged, object: nil) } }

    private lazy var session: URLSession = {
        let config = URLSessionConfiguration.background(withIdentifier: Self.sessionIdentifier)
        config.sessionSendsLaunchEvents = true
        config.isDiscretionary = false          // the person is waiting for it
        config.allowsCellularAccess = true
        config.waitsForConnectivity = true      // a dropped connection resumes by itself
        config.timeoutIntervalForResource = 24 * 60 * 60
        return URLSession(configuration: config, delegate: self, delegateQueue: nil)
    }()

    private override init() {
        super.init()
    }

    /// Recreates the session at launch, so a relaunch for a finished file has a delegate to receive it, and starts
    /// watching the network. From `App.init`.
    func resume() {
        _ = session
        guard monitor == nil else { return }
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let now: ModelDownloadRules.Network = path.status != .satisfied ? .none : (path.isExpensive ? .cellular : .wifi)
            self?.network = now
        }
        monitor.start(queue: DispatchQueue(label: "skjald.model-download.path"))
        self.monitor = monitor
    }

    // MARK: Resume data on disk

    private var resumeDirectory: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("SkjaldNative/model-resume", isDirectory: true)
    }
    private func resumeFile(_ key: String) -> URL {
        resumeDirectory.appendingPathComponent(Self.stableHash(key) + ".resume")
    }
    /// FNV-1a over the key's UTF-8, as 16 hex digits. Not `String.hashValue`: Swift seeds that per process, so a file named
    /// after it could never be found again after the app was killed and relaunched, which is when resume data matters most.
    static func stableHash(_ key: String) -> String {
        var hash: UInt64 = 0xcbf29ce484222325
        for byte in key.utf8 { hash = (hash ^ UInt64(byte)) &* 0x100000001b3 }
        return String(format: "%016llx", hash)
    }
    private let pausedKey = "skjald.model-download.paused"
    /// key -> (announced bytes, received) of the files with resume data. Caller may hold the lock.
    private func pausedEntries() -> [String: (bytes: UInt64, received: UInt64)] {
        guard let raw = defaults.dictionary(forKey: pausedKey) as? [String: [String: UInt64]] else { return [:] }
        return raw.mapValues { (bytes: $0["bytes"] ?? 0, received: $0["received"] ?? 0) }
    }
    func savePaused(_ key: String, data: Data, bytes: UInt64) {
        try? FileManager.default.createDirectory(at: resumeDirectory, withIntermediateDirectories: true)
        guard (try? data.write(to: resumeFile(key), options: .atomic)) != nil else { return }
        var all = defaults.dictionary(forKey: pausedKey) as? [String: [String: UInt64]] ?? [:]
        all[key] = ["bytes": bytes, "received": ModelDownloadRules.resumedBytes(in: data) ?? received(key: key)]
        defaults.set(all, forKey: pausedKey)
        changed()
    }
    private func loadPaused(_ key: String) -> Data? { try? Data(contentsOf: resumeFile(key)) }
    /// Forgets what a stopped transfer had (the file is removed, or fetched from the start).
    func discardPaused(key: String) {
        try? FileManager.default.removeItem(at: resumeFile(key))
        var all = defaults.dictionary(forKey: pausedKey) as? [String: [String: UInt64]] ?? [:]
        if all.removeValue(forKey: key) != nil { defaults.set(all, forKey: pausedKey); changed() }
    }

    private func destKey(_ key: String) -> String { "skjald.model-download.dest.\(key)" }

    // MARK: ModelFileDownloader

    func download(key: String, url: String, dest: String, expectedBytes: UInt64) async throws {
        guard let address = URL(string: url) else { throw SkjaldError.Failed(message: "Not a valid address: \(url)") }
        // Room first: twice the model's size, else a short message the page turns into a link to Storage.
        let free = freeSpace(dest)
        if !ModelDownloadRules.enoughSpace(free: free, bytes: expectedBytes) {
            throw SkjaldError.Failed(message: ModelDownloadRules.noSpaceMessage(bytes: expectedBytes, free: free))
        }
        defaults.set(dest, forKey: destKey(key))
        try? FileManager.default.createDirectory(
            at: URL(fileURLWithPath: dest).deletingLastPathComponent(), withIntermediateDirectories: true)
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            lock.lock()
            waiters[key] = continuation
            received[key] = 0
            running[key] = expectedBytes
            addresses[key] = address
            lock.unlock()
            // A transfer for this file from an earlier launch is picked up instead of started again.
            session.getAllTasks { [self] tasks in
                if let existing = tasks.first(where: { $0.taskDescription == key && ($0.state == .running || $0.state == .suspended) }) {
                    existing.resume()
                    changed()
                } else {
                    lock.lock(); waiting[key] = Waiting(url: address, bytes: expectedBytes, allowed: false); lock.unlock()
                    startIfAllowed(key)
                }
            }
        }
    }

    /// Starts the transfer for `key` unless the rules say it waits for Wi-Fi.
    private func startIfAllowed(_ key: String) {
        lock.lock()
        guard let w = waiting[key] else { lock.unlock(); return }
        let wait = ModelDownloadRules.isWaitingForWiFi(
            needsWiFi: ModelDownloadRules.needsWiFi(wifiOnly: wifiOnlyValue, bytes: w.bytes, allowedOnCellular: w.allowed),
            network: networkValue)
        if wait { lock.unlock(); changed(); return }
        waiting[key] = nil
        let data = loadPaused(key)
        if data != nil { resumed.insert(key) }
        lock.unlock()
        let task: URLSessionDownloadTask
        if let data {
            task = session.downloadTask(withResumeData: data)
        } else {
            task = session.downloadTask(with: w.url)
        }
        task.taskDescription = key
        task.resume()
        changed()
    }

    /// The person tapped "Download now": every transfer that waits for Wi-Fi starts on cellular.
    func allowCellular() {
        lock.lock()
        let keys = Array(waiting.keys)
        for key in keys { waiting[key]?.allowed = true; allowedOnCellular.insert(key) }
        lock.unlock()
        keys.forEach(startIfAllowed)
    }

    /// The network or the switch changed: start what may start now.
    private func reevaluateWaiting() {
        lock.lock(); let keys = Array(waiting.keys); lock.unlock()
        keys.forEach(startIfAllowed)
        changed()
    }

    func received(key: String) -> UInt64 {
        lock.lock(); defer { lock.unlock() }
        return received[key] ?? 0
    }

    /// Stops the transfer `key` and keeps what had arrived: the next `download` for the file continues from there.
    func cancel(key: String) {
        lock.lock()
        let wasWaiting = waiting.removeValue(forKey: key) != nil
        lock.unlock()
        if wasWaiting {
            finish(key, error: SkjaldError.Failed(message: "CANCELLED: Download cancelled"))
            return
        }
        session.getAllTasks { [self] tasks in
            for case let task as URLSessionDownloadTask in tasks where task.taskDescription == key {
                lock.lock(); let bytes = running[key] ?? 0; lock.unlock()
                task.cancel { [self] data in
                    if let data { savePaused(key, data: data, bytes: bytes) }
                }
            }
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
            // A resumed request the server turns down with a status (403 for a signed address that has expired, 416,
            // 412...) arrives here as a finished "file", not as an error: start over, as for any other refused resume.
            if startOverIfResumed(key, task: downloadTask) { return }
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
            discardPaused(key: key)
            finish(key, error: nil)
        } catch {
            finish(key, error: SkjaldError.Failed(message: "The file could not be moved into place: \(error.localizedDescription)"))
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        // Success was handled when the file arrived; only a failure is left to report.
        guard let error, let key = task.taskDescription else { return }
        let nsError = error as NSError
        let cancelled = nsError.code == NSURLErrorCancelled
        // A resumed transfer the server will not continue (the file changed, no Range support, the data expired):
        // fetch the file again from the start. Once; a second failure is reported.
        if !cancelled, startOverIfResumed(key, task: task) { return }
        lock.lock(); let bytes = running[key] ?? 0; lock.unlock()
        // A transfer that failed on its way keeps what it had, so Resume can continue it.
        if !cancelled, let data = nsError.userInfo[NSURLSessionDownloadTaskResumeData] as? Data {
            savePaused(key, data: data, bytes: bytes)
        }
        defaults.removeObject(forKey: destKey(key))
        finish(key, error: SkjaldError.Failed(message: cancelled ? "CANCELLED: Download cancelled" : "Download failed: \(error.localizedDescription)"))
    }

    /// If `task` was started from resume data, forgets that data and fetches the file again from the start (once: the
    /// restarted task is not a resumed one). Returns whether it did.
    private func startOverIfResumed(_ key: String, task: URLSessionTask) -> Bool {
        lock.lock()
        let wasResumed = resumed.remove(key) != nil
        let address = addresses[key] ?? task.originalRequest?.url
        let bytes = running[key] ?? 0
        lock.unlock()
        guard wasResumed, let address else { return false }
        discardPaused(key: key)
        lock.lock(); waiting[key] = Waiting(url: address, bytes: bytes, allowed: allowedOnCellular.contains(key)); lock.unlock()
        startIfAllowed(key)
        return true
    }

    private func finish(_ key: String, error: Error?) {
        lock.lock()
        let waiter = waiters.removeValue(forKey: key)
        running[key] = nil
        waiting[key] = nil
        addresses[key] = nil
        resumed.remove(key)
        allowedOnCellular.remove(key)
        lock.unlock()
        changed()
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
