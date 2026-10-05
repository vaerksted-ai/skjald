import Foundation
import UIKit

/// Skjald Cloud upload that survives a locked phone, a suspended app and a killed process: the Swift
/// side of the core's `CloudUploader` seam (`skjald-ffi/src/cloud.rs`).
///
/// A Rust `reqwest` upload dies when iOS suspends the app. A *background* `URLSession` is run by the
/// system, keeps going with the phone locked, and relaunches the app when the answer arrives. The
/// body is a multipart file built by `CloudMultipartBody` (a background session can only upload from
/// a file). Same design as the Tauri app's `SkjaldCloudUploader`, with the Tauri IPC replaced by the
/// seam: `upload` waits for the answer; after a relaunch the core asks `adopt`.
///
/// State is `Application Support/cloud-uploads/state.json`, one `CloudUploadEntry` per key (the
/// recording's audio path). The bearer token is NOT written there. A swipe-up force quit makes iOS
/// cancel background transfers (documented behaviour): the entry then ends as a retryable failure.
final class NativeCloudUploader: NSObject, CloudUploader, URLSessionDataDelegate, @unchecked Sendable {
    static let shared = NativeCloudUploader()
    static let sessionIdentifier = "skjald.vaerksted.ai.native.cloud-upload"

    private let lock = NSLock()
    private var entries: [String: CloudUploadEntry] = [:]
    private var buffers: [String: Data] = [:]
    private var cancelling: Set<String> = []
    private var waiters: [String: [CheckedContinuation<Void, Never>]] = [:]
    private var eventsCompletionHandler: (() -> Void)?

    private lazy var session: URLSession = {
        let config = URLSessionConfiguration.background(withIdentifier: Self.sessionIdentifier)
        config.sessionSendsLaunchEvents = true     // relaunch the app when the answer is in
        config.isDiscretionary = false             // the person just stopped a meeting: do not wait for power or Wi-Fi
        config.allowsCellularAccess = true
        config.timeoutIntervalForResource = 24 * 60 * 60
        return URLSession(configuration: config, delegate: self, delegateQueue: nil)
    }()

    private override init() {
        super.init()
        loadState()
    }

    /// Recreates the session at launch, so a relaunch caused by a finished transfer has a delegate to
    /// receive it. Call from `App.init`.
    func resume() { _ = session }

    // MARK: Files

    private static let directory: URL = {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        var dir = base.appendingPathComponent("cloud-uploads", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true   // a half-uploaded multipart body is not worth backing up
        try? dir.setResourceValues(values)
        return dir
    }()
    private var stateURL: URL { Self.directory.appendingPathComponent("state.json") }

    private func loadState() {
        guard let data = try? Data(contentsOf: stateURL),
              let decoded = try? JSONDecoder().decode([String: CloudUploadEntry].self, from: data)
        else { return }
        entries = decoded
    }

    /// Caller holds `lock`.
    private func persist() {
        guard let data = try? JSONEncoder().encode(entries) else { return }
        try? data.write(to: stateURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    private func deleteBody(_ path: String) { try? FileManager.default.removeItem(atPath: path) }

    /// Runs `body` under the lock. Async functions go through this: `NSLock` may not be taken directly
    /// in an asynchronous context.
    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }

    // MARK: CloudUploader

    func upload(key: String, baseUrl: String, token: String, clientHeader: String, audioPath: String, requestJson: String) async throws -> CloudUploadAnswer {
        try await start(key: key, baseURL: baseUrl, token: token, clientHeader: clientHeader, audioPath: audioPath, metadataJSON: requestJson)
        await waitUntilSettled(key)
        switch CloudUploadRules.outcome(of: forget(key)) {
        case .finished(let status, let body):
            return CloudUploadAnswer(status: UInt16(clamping: status), body: body)
        case .failed(let message):
            throw SkjaldError.Failed(message: message)
        case .stillUploading, .lost:
            throw SkjaldError.Failed(message: "The upload was cancelled.")
        }
    }

    func cancel(key: String) {
        lock.lock()
        cancelling.insert(key)
        let body = entries[key]?.bodyPath
        entries[key] = nil
        buffers[key] = nil
        persist()
        let pending = waiters.removeValue(forKey: key) ?? []
        lock.unlock()
        if let body { deleteBody(body) }
        pending.forEach { $0.resume() }
        session.getAllTasks { tasks in
            for task in tasks where task.taskDescription == key { task.cancel() }
        }
    }

    func adopt(key: String) async -> CloudAdoption {
        let entry = locked { entries[key] }
        switch CloudUploadRules.outcome(of: entry) {
        case .lost: return .lost
        case .stillUploading: return .stillUploading
        case .finished(let status, let body):
            _ = forget(key)
            return .finished(answer: CloudUploadAnswer(status: UInt16(clamping: status), body: body))
        case .failed(let message):
            _ = forget(key)
            return .failed(message: message)
        }
    }

    func configurePoll(baseUrl: String, sessionToken: String, jobIds: [String]) {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
        CloudBackgroundPoll.configure(baseURL: baseUrl, token: sessionToken, jobIds: jobIds, clientHeader: "ios/\(version)")
    }

    // MARK: Starting and waiting

    private struct StartError: Error, LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    /// Builds the body file and hands the task to the system. A live upload for the same key and audio
    /// is attached to instead of restarted.
    private func start(key: String, baseURL: String, token: String, clientHeader: String, audioPath: String, metadataJSON: String) async throws {
        let old: CloudUploadEntry? = locked { entries[key] }
        if CloudUploadRules.attaches(existing: old, audioPath: audioPath) { return }
        if let old { deleteBody(old.bodyPath) }

        do {
            // Building the body copies the whole recording: not on the caller's thread.
            let (bodyURL, length, boundary) = try await Task.detached(priority: .userInitiated) { () -> (URL, UInt64, String) in
                let url = Self.directory.appendingPathComponent("\(UUID().uuidString.lowercased()).body")
                let boundary = CloudMultipartBody.makeBoundary()
                let length = try CloudMultipartBody.build(
                    boundary: boundary, metadataJSON: metadataJSON, audioURL: URL(fileURLWithPath: audioPath), bodyURL: url)
                try? FileManager.default.setAttributes(
                    [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: url.path)
                return (url, length, boundary)
            }.value

            guard var comps = URLComponents(string: baseURL) else {
                deleteBody(bodyURL.path)
                throw StartError(message: "Bad service address")
            }
            comps.path = (comps.path.hasSuffix("/") ? String(comps.path.dropLast()) : comps.path) + "/v1/jobs"
            guard let url = comps.url else {
                deleteBody(bodyURL.path)
                throw StartError(message: "Bad service address")
            }
            var request = URLRequest(url: url)
            request.httpMethod = "POST"
            request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            // The service enforces a minimum app version from this header, so an upload carries it too.
            if !clientHeader.isEmpty { request.setValue(clientHeader, forHTTPHeaderField: "X-Skjald-Client") }
            request.setValue("multipart/form-data; boundary=\(boundary)", forHTTPHeaderField: "Content-Type")
            request.setValue(String(length), forHTTPHeaderField: "Content-Length")

            register(CloudUploadEntry(key: key, audioPath: audioPath, bodyPath: bodyURL.path))

            let task = session.uploadTask(with: request, fromFile: bodyURL)
            task.taskDescription = key
            task.resume()
        } catch let error as CloudMultipartBody.BuildError {
            throw SkjaldError.Failed(message: error.description)
        } catch let error as StartError {
            throw SkjaldError.Failed(message: error.message)
        }
    }

    private func register(_ entry: CloudUploadEntry) {
        lock.lock()
        entries[entry.key] = entry
        buffers[entry.key] = Data()
        cancelling.remove(entry.key)
        persist()
        lock.unlock()
    }

    /// Returns once the entry is no longer uploading, or was cancelled (it is gone).
    private func waitUntilSettled(_ key: String) async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let parked = locked { () -> Bool in
                guard let entry = entries[key], entry.state == .uploading else { return false }
                waiters[key, default: []].append(continuation)
                return true
            }
            if !parked { continuation.resume() }
        }
    }

    /// Reads the entry and forgets it.
    private func forget(_ key: String) -> CloudUploadEntry? {
        lock.lock()
        defer { lock.unlock() }
        let entry = entries[key]
        entries[key] = nil
        buffers[key] = nil
        persist()
        return entry
    }

    // MARK: Relaunch

    /// `application(_:handleEventsForBackgroundURLSession:completionHandler:)`: the system relaunched the
    /// app because a transfer finished. The delegate callbacks follow, then `urlSessionDidFinishEvents`.
    func handleEvents(identifier: String, completionHandler: @escaping () -> Void) {
        guard identifier == Self.sessionIdentifier else {
            completionHandler()   // not ours; the handler must still be called
            return
        }
        lock.lock()
        eventsCompletionHandler = completionHandler
        lock.unlock()
        _ = session
    }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        lock.lock()
        let handler = eventsCompletionHandler
        eventsCompletionHandler = nil
        lock.unlock()
        if let handler { DispatchQueue.main.async { handler() } }
    }

    // MARK: URLSession delegate

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard let key = dataTask.taskDescription else { return }
        lock.lock()
        if entries[key] != nil {
            buffers[key, default: Data()].append(data)
            // The answer is a small JSON object; never keep more than 64 KiB of anything else.
            if (buffers[key]?.count ?? 0) > 64 * 1024 { buffers[key] = Data(buffers[key]!.prefix(64 * 1024)) }
        }
        lock.unlock()
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let key = task.taskDescription else { return }
        lock.lock()
        let cancelledByUs = cancelling.remove(key) != nil
        guard var entry = entries[key], !cancelledByUs else {
            buffers[key] = nil
            lock.unlock()
            return
        }
        let body = buffers.removeValue(forKey: key).flatMap { String(data: $0, encoding: .utf8) }
        if let http = task.response as? HTTPURLResponse, error == nil {
            entry.state = .finished
            entry.httpStatus = http.statusCode
            entry.responseBody = body
        } else {
            let ns = error as NSError?
            let failure = CloudUploadRules.failure(code: ns?.code, localized: ns?.localizedDescription)
            entry.state = .failed
            entry.error = failure.message
            entry.retryable = failure.retryable
        }
        entries[key] = entry
        let bodyPath = entry.bodyPath
        let ready = waiters.removeValue(forKey: key) ?? []
        persist()
        lock.unlock()
        deleteBody(bodyPath)
        ready.forEach { $0.resume() }
    }
}
