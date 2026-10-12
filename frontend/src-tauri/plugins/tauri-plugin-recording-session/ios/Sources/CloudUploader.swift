import Foundation
import UIKit
import ObjectiveC

/// Skjald Cloud upload that survives a locked phone, a suspended app and a killed process.
///
/// A Rust `reqwest` upload dies when iOS suspends the app. A *background* `URLSession` is run by the
/// system (`nsurlsessiond`), keeps going with the phone locked, and relaunches the app when the
/// answer arrives. The body is a multipart file built by `CloudMultipartBody`.
///
/// What is persisted (`Application Support/cloud-uploads/state.json`, one `Entry` per key):
/// the key (the caller's id: the meeting id), the source audio path, the body file path, and, once
/// the task ends, the HTTP status and the service's answer. The bearer token is NOT written there:
/// it lives only in the request the system holds for the task. After a relaunch the delegate callbacks
/// are delivered to this object (the session is recreated with the same identifier early in launch,
/// see `install()`), the answer is written to the state file, and Rust picks it up with `take`.
///
/// A swipe-up force quit makes iOS cancel background transfers (Apple's documented behaviour): the
/// entry then ends as `failed` with `retryable = true`, and the caller restarts it.
final class SkjaldCloudUploader: NSObject, URLSessionDataDelegate {
  static let shared = SkjaldCloudUploader()
  static let sessionIdentifier = "skjald.vaerksted.ai.cloud-upload"

  struct Entry: Codable {
    var key: String
    var audioPath: String
    var bodyPath: String
    var state: String  // uploading | finished | failed
    var sent: Int64 = 0
    var total: Int64 = 0
    var httpStatus: Int? = nil
    var responseBody: String? = nil
    var error: String? = nil
    var retryable: Bool = false
    var seq: Int = 0
    var startedAt: Double = Date().timeIntervalSince1970
  }

  private let lock = NSLock()
  private var entries: [String: Entry] = [:]
  private var buffers: [String: Data] = [:]
  private var cancelling: Set<String> = []
  private var lastProgressAt: [String: Date] = [:]
  private var waiters: [String: [(afterSeq: Int, resolve: ([String: Any]) -> Void)]] = [:]
  private var eventsCompletionHandler: (() -> Void)?
  private lazy var session: URLSession = {
    let config = URLSessionConfiguration.background(withIdentifier: SkjaldCloudUploader.sessionIdentifier)
    config.sessionSendsLaunchEvents = true  // relaunch the app when the answer is in
    config.isDiscretionary = false  // the person just stopped a meeting: do not wait for power/Wi-Fi
    config.allowsCellularAccess = true
    config.timeoutIntervalForResource = 24 * 60 * 60
    return URLSession(configuration: config, delegate: self, delegateQueue: nil)
  }()

  private override init() {
    super.init()
    loadState()
  }

  // MARK: Launch hook

  private static var installed = false

  /// Called as early as the plugin can (its Rust `init`, before `UIApplicationMain`): recreates the
  /// session, so a relaunch caused by a finished transfer has a delegate to receive it, and adds
  /// `application:handleEventsForBackgroundURLSession:completionHandler:` to tao's `AppDelegate`
  /// class (tao declares it without that method, and UIKit reads which methods a delegate has when
  /// the delegate is set, so this has to happen before `UIApplicationMain`).
  static func install() {
    guard !installed else { return }
    installed = true
    _ = shared.session
    guard let cls = NSClassFromString("AppDelegate") else {
      NSLog("[skjald-cloud-upload] no AppDelegate class yet; relying on delegate callbacks only")
      return
    }
    let sel = NSSelectorFromString("application:handleEventsForBackgroundURLSession:completionHandler:")
    if class_getInstanceMethod(cls, sel) != nil { return }
    let imp: @convention(c) (AnyObject, Selector, AnyObject, NSString, Any) -> Void = { _, _, _, identifier, handler in
      SkjaldCloudUploader.shared.handleEvents(identifier: identifier as String, handler: handler)
    }
    let added = class_addMethod(cls, sel, unsafeBitCast(imp, to: IMP.self), "v@:@@@?")
    NSLog("[skjald-cloud-upload] handleEventsForBackgroundURLSession hook added: \(added)")
  }

  private func handleEvents(identifier: String, handler: Any) {
    guard identifier == SkjaldCloudUploader.sessionIdentifier else {
      // Not ours (another library): the completion handler must still be called.
      (unsafeBitCast(handler as AnyObject, to: (@convention(block) () -> Void).self))()
      return
    }
    let block = unsafeBitCast(handler as AnyObject, to: (@convention(block) () -> Void).self)
    lock.lock()
    eventsCompletionHandler = block
    lock.unlock()
    _ = session  // delegate callbacks follow, then urlSessionDidFinishEvents
  }

  func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
    lock.lock()
    let handler = eventsCompletionHandler
    eventsCompletionHandler = nil
    lock.unlock()
    if let handler { DispatchQueue.main.async { handler() } }
  }

  // MARK: Files

  private static var directory: URL = {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    var dir = base.appendingPathComponent("cloud-uploads", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    var values = URLResourceValues()
    values.isExcludedFromBackup = true  // a half-uploaded multipart body is not worth backing up
    try? dir.setResourceValues(values)
    return dir
  }()
  private var stateURL: URL { SkjaldCloudUploader.directory.appendingPathComponent("state.json") }

  private func loadState() {
    guard let data = try? Data(contentsOf: stateURL),
      let decoded = try? JSONDecoder().decode([String: Entry].self, from: data)
    else { return }
    entries = decoded
  }

  /// Caller holds `lock`.
  private func persist() {
    guard let data = try? JSONEncoder().encode(entries) else { return }
    try? data.write(to: stateURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
  }

  private func deleteBody(_ path: String) { try? FileManager.default.removeItem(atPath: path) }

  // MARK: Commands

  struct StartError: Error, CustomStringConvertible { let description: String }

  /// Builds the body file and hands the task to the system. Resolves as soon as the task is
  /// resumed. A live upload for the same key and audio is attached to instead of restarted.
  func start(key: String, baseURL: String, token: String, audioPath: String, metadataJSON: String, clientHeader: String = "") throws -> [String: Any] {
    lock.lock()
    if let existing = entries[key], existing.audioPath == audioPath, existing.state != "failed" {
      let snap = snapshot(existing)
      lock.unlock()
      return snap
    }
    if let old = entries[key] { deleteBody(old.bodyPath) }
    lock.unlock()

    let requestId = UUID().uuidString.lowercased()
    let bodyURL = SkjaldCloudUploader.directory.appendingPathComponent("\(requestId).body")
    let boundary = CloudMultipartBody.makeBoundary()
    let length = try CloudMultipartBody.build(
      boundary: boundary, metadataJSON: metadataJSON, audioURL: URL(fileURLWithPath: audioPath), bodyURL: bodyURL)
    try? FileManager.default.setAttributes(
      [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: bodyURL.path)

    guard var comps = URLComponents(string: baseURL) else {
      deleteBody(bodyURL.path)
      throw StartError(description: "Bad service address")
    }
    comps.path = (comps.path.hasSuffix("/") ? String(comps.path.dropLast()) : comps.path) + "/v1/jobs"
    guard let url = comps.url else {
      deleteBody(bodyURL.path)
      throw StartError(description: "Bad service address")
    }
    var request = URLRequest(url: url)
    request.httpMethod = "POST"
    request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    // The service enforces a minimum app version from this header, so an upload must carry it too.
    if !clientHeader.isEmpty { request.setValue(clientHeader, forHTTPHeaderField: "X-Skjald-Client") }
    request.setValue("multipart/form-data; boundary=\(boundary)", forHTTPHeaderField: "Content-Type")
    request.setValue(String(length), forHTTPHeaderField: "Content-Length")

    var entry = Entry(key: key, audioPath: audioPath, bodyPath: bodyURL.path, state: "uploading")
    entry.total = Int64(length)
    lock.lock()
    entries[key] = entry
    buffers[key] = Data()
    cancelling.remove(key)
    persist()
    lock.unlock()

    let task = session.uploadTask(with: request, fromFile: bodyURL)
    task.taskDescription = key
    task.resume()
    lock.lock()
    let snap = snapshot(entries[key] ?? entry)
    lock.unlock()
    return snap
  }

  /// Cancels the task for `key` and deletes the body file and the record.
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
    for w in pending { w.resolve(["kind": "cancelled", "key": key, "seq": Int.max]) }
    session.getAllTasks { tasks in
      for t in tasks where t.taskDescription == key { t.cancel() }
    }
  }

  /// A finished or failed entry is returned once and forgotten; one still uploading is returned as is.
  func take(key: String) -> [String: Any]? {
    lock.lock()
    defer { lock.unlock() }
    guard let e = entries[key] else { return nil }
    let snap = snapshot(e)
    if e.state != "uploading" {
      entries[key] = nil
      buffers[key] = nil
      persist()
    }
    return snap
  }

  func list() -> [[String: Any]] {
    lock.lock()
    defer { lock.unlock() }
    return entries.values.map(snapshot)
  }

  /// Resolves when the entry's `seq` passes `afterSeq` (progress or a state change), or after
  /// `timeoutMs` with `kind: "idle"`, so the caller's thread is never parked forever.
  func wait(key: String, afterSeq: Int, timeoutMs: Int, resolve: @escaping ([String: Any]) -> Void) {
    lock.lock()
    guard let e = entries[key] else {
      lock.unlock()
      resolve(["kind": "gone", "key": key, "seq": Int.max])
      return
    }
    if e.seq > afterSeq || e.state != "uploading" {
      let snap = snapshot(e)
      lock.unlock()
      resolve(snap)
      return
    }
    // Resolve exactly once: by an update, or by the timeout.
    var fired = false
    let once: ([String: Any]) -> Void = { [weak self] value in
      guard let self else { return }
      self.lock.lock()
      if fired { self.lock.unlock(); return }
      fired = true
      self.lock.unlock()
      resolve(value)
    }
    waiters[key, default: []].append((afterSeq, once))
    lock.unlock()
    DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(timeoutMs)) { [weak self] in
      guard let self else { return }
      self.lock.lock()
      let cur = self.entries[key]
      self.lock.unlock()
      once(cur.map { self.snapshotLocked($0, kind: "idle") } ?? ["kind": "gone", "key": key, "seq": Int.max])
    }
  }

  // MARK: Snapshot / notify

  private func snapshotLocked(_ e: Entry, kind: String) -> [String: Any] {
    var s = snapshot(e)
    s["kind"] = kind
    return s
  }

  /// Caller holds `lock` (or no one else can see `e`).
  private func snapshot(_ e: Entry) -> [String: Any] {
    var s: [String: Any] = [
      "kind": e.state, "key": e.key, "audioPath": e.audioPath, "state": e.state,
      "sent": e.sent, "total": e.total, "retryable": e.retryable, "seq": e.seq,
    ]
    if let v = e.httpStatus { s["httpStatus"] = v }
    if let v = e.responseBody { s["responseBody"] = v }
    if let v = e.error { s["error"] = v }
    return s
  }

  /// Caller holds `lock`. Returns the waiters to resolve once the lock is released.
  private func bump(_ key: String) -> [(([String: Any]) -> Void, [String: Any])] {
    guard var e = entries[key] else { return [] }
    e.seq += 1
    entries[key] = e
    let snap = snapshot(e)
    let ready = (waiters[key] ?? []).filter { $0.afterSeq < e.seq }
    waiters[key] = (waiters[key] ?? []).filter { $0.afterSeq >= e.seq }
    return ready.map { ($0.resolve, snap) }
  }

  private func fire(_ list: [(([String: Any]) -> Void, [String: Any])]) { for (r, s) in list { r(s) } }

  // MARK: URLSession delegate

  func urlSession(
    _ session: URLSession, task: URLSessionTask, didSendBodyData bytesSent: Int64, totalBytesSent: Int64,
    totalBytesExpectedToSend: Int64
  ) {
    guard let key = task.taskDescription else { return }
    lock.lock()
    guard var e = entries[key] else { lock.unlock(); return }
    e.sent = totalBytesSent
    if totalBytesExpectedToSend > 0 { e.total = totalBytesExpectedToSend }
    entries[key] = e
    let now = Date()
    let due = (lastProgressAt[key].map { now.timeIntervalSince($0) >= 0.25 } ?? true) || totalBytesSent == totalBytesExpectedToSend
    var ready: [(([String: Any]) -> Void, [String: Any])] = []
    if due {
      lastProgressAt[key] = now
      ready = bump(key)
    }
    lock.unlock()
    fire(ready)
  }

  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    guard let key = dataTask.taskDescription else { return }
    lock.lock()
    if buffers[key] != nil || entries[key] != nil {
      buffers[key, default: Data()].append(data)
      if (buffers[key]?.count ?? 0) > 64 * 1024 { buffers[key] = Data(buffers[key]!.prefix(64 * 1024)) }
    }
    lock.unlock()
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    guard let key = task.taskDescription else { return }
    lock.lock()
    let wasCancelledByUs = cancelling.remove(key) != nil
    guard var e = entries[key], !wasCancelledByUs else {
      buffers[key] = nil
      lock.unlock()
      return
    }
    let body = buffers.removeValue(forKey: key).flatMap { String(data: $0, encoding: .utf8) }
    if let http = task.response as? HTTPURLResponse, error == nil {
      e.state = "finished"
      e.httpStatus = http.statusCode
      e.responseBody = body
      e.sent = e.total
    } else {
      e.state = "failed"
      let ns = error as NSError?
      // NSURLErrorCancelled we did not ask for is iOS cancelling the transfer: the person
      // force-quit the app. The audio is untouched, so starting again is safe.
      e.retryable = ns?.code == NSURLErrorCancelled
      e.error = e.retryable
        ? "The upload was interrupted. It will be restarted."
        : (ns?.localizedDescription ?? "The upload failed.")
    }
    entries[key] = e
    let body_ = e.bodyPath
    let ready = bump(key)
    persist()
    lock.unlock()
    deleteBody(body_)
    fire(ready)
  }
}

// MARK: C entry points for the plugin's Rust `init`

@_cdecl("skjald_cloud_upload_install")
public func skjaldCloudUploadInstall() { SkjaldCloudUploader.install() }
