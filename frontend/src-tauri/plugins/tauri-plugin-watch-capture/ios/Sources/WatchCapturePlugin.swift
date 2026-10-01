import AVFoundation
import Foundation
import Tauri
import UIKit
import WatchConnectivity

struct AcknowledgeArgs: Decodable {
  let id: String
}

/// Keys of the metadata the watch attaches to each transferred file, and of the
/// acknowledgement sent back. The watch target (gen/apple/SkjaldWatch) has its own copy of
/// these strings: the two sides share a wire format, not code.
enum WatchWire {
  static let id = "id"
  static let startedAtMs = "startedAtMs"
  static let durationSeconds = "durationSeconds"
  static let markersSeconds = "markersSeconds"
  static let chunkIndex = "chunkIndex"
  static let chunkCount = "chunkCount"
  static let consentRequestId = "consentRequestId"
  static let announcedAtMs = "announcedAtMs"
  static let announceLine = "announceLine"
  /// `transferUserInfo` payload the phone sends once a recording is imported.
  static let acknowledged = "acknowledged"
  /// `transferUserInfo` payload once its write-up is finished (value: the watch recording id).
  static let outcomeReady = "outcomeReady"
  static let meetingId = "meetingId"
  static let title = "title"

  // Application context, phone -> watch: the latest settings the watch needs.
  static let ctxAnnounce = "announce"
  static let ctxStrict = "strict"
  static let ctxAnnounceLine = "announceLine"
  static let ctxShowReminders = "showReminders"
  static let ctxUploadFromWatch = "uploadFromWatch"
  static let ctxProcessOn = "processOn"
  static let ctxNextTitle = "nextTitle"
  static let ctxNextStartMs = "nextStartMs"
  static let ctxNextPlace = "nextPlace"
  static let ctxConsent = "consent"

  // Messages, watch -> phone (`kind`), and the progress message back.
  static let kind = "kind"
  static let kindConsentRequest = "consent_request"
  static let kindConsentCancel = "consent_cancel"
  static let kindConsentProgress = "consent_progress"
  static let kindOpenSession = "open_session"
  static let requestId = "requestId"
  static let agreed = "agreed"
  static let total = "total"
  // Application context, watch -> phone.
  static let queueCount = "queueCount"
  static let queueBytes = "queueBytes"
}

struct ContextArgs: Decodable {
  var announce: Bool?
  var strict: Bool?
  var announceLine: String?
  var showReminders: Bool?
  var uploadFromWatch: Bool?
  var processOn: String?
  /// Empty title clears the next meeting.
  var nextTitle: String?
  var nextStartMs: Double?
  var nextPlace: String?
}

struct ConsentProgressArgs: Decodable {
  let requestId: String
  let agreed: Int
  let total: Int
}

struct OutcomeReadyArgs: Decodable {
  let watchId: String
  let meetingId: String
  let title: String
}

/// iOS-only: the phone's end of Apple Watch capture.
///
/// The watch sends a recording as AAC chunks, one file each (watchOS cannot join them). Each
/// chunk is moved out of WatchConnectivity's temporary inbox at once (the system deletes it
/// when the delegate callback returns) into `Application Support/WatchInbox/<id>.chunks/`;
/// when the last one has arrived they are joined into `<id>.m4a`, and that is what Rust sees.
/// Events reach Rust by long-poll, exactly as in the recording-session plugin. A file stays
/// in the inbox until Rust has imported it and calls `acknowledge`; if the app dies in
/// between, the next launch offers it again. Re-sent files are harmless: once acknowledged,
/// an id leaves a `.done` marker and a repeat transfer is answered without being imported.
class WatchCapturePlugin: Plugin, WCSessionDelegate {
  private let lock = NSLock()
  private var queue: [JsonObject] = []
  private var waiting: Invoke?

  override init() {
    super.init()
    guard WCSession.isSupported() else { return }
    let session = WCSession.default
    session.delegate = self
    session.activate()
    installHandoffReceiver()
    // Anything received before the last exit and never imported.
    DispatchQueue.global(qos: .utility).async { [weak self] in self?.offerPendingFiles() }
  }

  // MARK: Handoff

  /// The watch's "Open on iPhone" offers an `NSUserActivity`; iOS hands it to the app delegate's
  /// `application(_:continue:restorationHandler:)`. Tauri's delegate has none, so this adds one
  /// (only if the class has none) that raises `open_session`. NOT verified on a device: if the
  /// plugin loads after a cold Handoff launch has already delivered the activity, the watch's
  /// message (sent when the phone is reachable) is the fallback.
  private func installHandoffReceiver() {
    DispatchQueue.main.async { [weak self] in
      guard let self, let delegate = UIApplication.shared.delegate else { return }
      let cls: AnyClass = type(of: delegate)
      let selector = #selector(UIApplicationDelegate.application(_:continue:restorationHandler:))
      guard !class_respondsToSelector(cls, selector) else { return }
      let block: @convention(block) (AnyObject, UIApplication, NSUserActivity, AnyObject) -> Bool = { [weak self] _, _, activity, _ in
        guard activity.activityType == "skjald.vaerksted.ai.open-session",
          let id = activity.userInfo?["meetingId"] as? String
        else { return false }
        self?.push(["kind": "open_session", "meetingId": id])
        return true
      }
      class_addMethod(cls, selector, imp_implementationWithBlock(block), "c@:@@@")
    }
  }

  // MARK: Events

  private func push(_ event: JsonObject) {
    lock.lock()
    defer { lock.unlock() }
    if let invoke = waiting {
      waiting = nil
      invoke.resolve(event)
    } else {
      queue.append(event)
    }
  }

  /// Resolves with the next event, now if one is queued, else when it happens.
  /// There is exactly one poller (the app's event thread).
  @objc public func nextEvent(_ invoke: Invoke) {
    lock.lock()
    defer { lock.unlock() }
    if queue.isEmpty {
      waiting = invoke
    } else {
      invoke.resolve(queue.removeFirst())
    }
  }

  // MARK: Inbox

  private static var inbox: URL {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    let dir = base.appendingPathComponent("WatchInbox", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  /// Ids become file names, so anything but a plain token is refused.
  private static func isSafe(_ id: String) -> Bool {
    !id.isEmpty && id.count <= 64
      && id.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) || $0 == "-" }
  }

  private static func audioURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).m4a") }
  private static func chunksURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).chunks", isDirectory: true) }
  private static func metaURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).json") }
  private static func doneURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).done") }

  private func event(id: String, meta: [String: Any]) -> JsonObject {
    [
      "kind": "file_received",
      "id": id,
      "path": WatchCapturePlugin.audioURL(id).path,
      "startedAtMs": (meta[WatchWire.startedAtMs] as? Double) ?? 0,
      "durationSeconds": (meta[WatchWire.durationSeconds] as? Double) ?? 0,
      "markersSeconds": (meta[WatchWire.markersSeconds] as? [Double]) ?? [],
      "consentRequestId": (meta[WatchWire.consentRequestId] as? String) ?? "",
      "announcedAtMs": (meta[WatchWire.announcedAtMs] as? Double) ?? 0,
      "announceLine": (meta[WatchWire.announceLine] as? String) ?? "",
    ]
  }

  private func readMeta(_ id: String) -> [String: Any] {
    (try? Data(contentsOf: WatchCapturePlugin.metaURL(id)))
      .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:]
  }

  private func offerPendingFiles() {
    let fm = FileManager.default
    guard let names = try? fm.contentsOfDirectory(atPath: WatchCapturePlugin.inbox.path) else { return }
    for name in names {
      if name.hasSuffix(".m4a") {
        let id = String(name.dropLast(4))
        guard WatchCapturePlugin.isSafe(id), !fm.fileExists(atPath: WatchCapturePlugin.doneURL(id).path) else { continue }
        push(event(id: id, meta: readMeta(id)))
      } else if name.hasSuffix(".chunks") {
        // Every chunk arrived but the app died before they were joined.
        let id = String(name.dropLast(".chunks".count))
        guard WatchCapturePlugin.isSafe(id), !fm.fileExists(atPath: WatchCapturePlugin.audioURL(id).path) else { continue }
        assembleIfComplete(id)
      }
    }
  }

  private var assembling = Set<String>()

  private func finishedAssembling(_ id: String) {
    lock.lock()
    assembling.remove(id)
    lock.unlock()
  }

  /// Joins the chunks into `<id>.m4a` once all of them are here, then offers the recording.
  private func assembleIfComplete(_ id: String) {
    let fm = FileManager.default
    let meta = readMeta(id)
    let count = (meta[WatchWire.chunkCount] as? Int) ?? 0
    let chunks = ((try? fm.contentsOfDirectory(at: WatchCapturePlugin.chunksURL(id), includingPropertiesForKeys: nil)) ?? [])
      .filter { $0.lastPathComponent.hasPrefix("chunk-") }
      .sorted { $0.lastPathComponent < $1.lastPathComponent }
    guard count > 0, chunks.count == count else { return }

    lock.lock()
    let first = assembling.insert(id).inserted
    lock.unlock()
    guard first else { return }

    Task {
      defer { self.finishedAssembling(id) }
      let composition = AVMutableComposition()
      guard let track = composition.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) else { return }
      var cursor = CMTime.zero
      for chunk in chunks {
        let asset = AVURLAsset(url: chunk)
        guard let source = try? await asset.loadTracks(withMediaType: .audio).first,
          let length = try? await asset.load(.duration)
        else { return }
        do { try track.insertTimeRange(CMTimeRange(start: .zero, duration: length), of: source, at: cursor) } catch { return }
        cursor = cursor + length
      }
      let output = WatchCapturePlugin.audioURL(id)
      try? fm.removeItem(at: output)
      guard let export = AVAssetExportSession(asset: composition, presetName: AVAssetExportPresetPassthrough) else { return }
      export.outputURL = output
      export.outputFileType = .m4a
      await export.export()
      guard export.status == .completed else {
        try? fm.removeItem(at: output)  // a later launch tries again from the chunks
        return
      }
      try? fm.removeItem(at: WatchCapturePlugin.chunksURL(id))
      self.push(self.event(id: id, meta: meta))
    }
  }

  /// The recording is imported: remember it, free the space, and tell the watch it may delete
  /// its copy. `transferUserInfo` is queued, so this works while the watch is out of reach.
  @objc public func acknowledge(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(AcknowledgeArgs.self)
    guard WatchCapturePlugin.isSafe(args.id) else {
      invoke.reject("Invalid recording id")
      return
    }
    let fm = FileManager.default
    fm.createFile(atPath: WatchCapturePlugin.doneURL(args.id).path, contents: Data())
    try? fm.removeItem(at: WatchCapturePlugin.audioURL(args.id))
    try? fm.removeItem(at: WatchCapturePlugin.chunksURL(args.id))
    try? fm.removeItem(at: WatchCapturePlugin.metaURL(args.id))
    sendAcknowledgement(args.id)
    invoke.resolve()
  }

  private func sendAcknowledgement(_ id: String) {
    guard WCSession.isSupported(), WCSession.default.activationState == .activated else { return }
    WCSession.default.transferUserInfo([WatchWire.acknowledged: id])
  }

  // MARK: Commands (Rust -> watch)

  /// What Settings > Apple Watch shows. `paired` and `installed` are what the watch app's
  /// presence depends on; `reachable` means the watch app is running and in range right now.
  @objc public func status(_ invoke: Invoke) {
    guard WCSession.isSupported() else {
      invoke.resolve(["supported": false, "paired": false, "installed": false, "reachable": false, "pendingCount": 0, "watchQueueCount": 0, "watchQueueBytes": 0])
      return
    }
    let session = WCSession.default
    let received = session.receivedApplicationContext
    invoke.resolve([
      "supported": true,
      "paired": session.isPaired,
      "installed": session.isWatchAppInstalled,
      "reachable": session.isReachable,
      "pendingCount": pendingInboxCount(),
      "watchQueueCount": (received[WatchWire.queueCount] as? Int) ?? 0,
      "watchQueueBytes": (received[WatchWire.queueBytes] as? Int) ?? 0,
    ])
  }

  /// Recordings (whole or partly) received and not yet imported.
  private func pendingInboxCount() -> Int {
    let names = (try? FileManager.default.contentsOfDirectory(atPath: WatchCapturePlugin.inbox.path)) ?? []
    let ids = Set(names.compactMap { name -> String? in
      if name.hasSuffix(".chunks") { return String(name.dropLast(".chunks".count)) }
      if name.hasSuffix(".m4a") { return String(name.dropLast(4)) }
      return nil
    })
    return ids.filter { !FileManager.default.fileExists(atPath: WatchCapturePlugin.doneURL($0).path) }.count
  }

  private var context: [String: Any] = [:]

  /// Merges settings into the application context and sends it. Only the latest matters, so the
  /// watch gets one dictionary, never a backlog.
  @objc public func setContext(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ContextArgs.self)
    lock.lock()
    if let v = args.announce { context[WatchWire.ctxAnnounce] = v }
    if let v = args.strict { context[WatchWire.ctxStrict] = v }
    if let v = args.announceLine { context[WatchWire.ctxAnnounceLine] = v }
    if let v = args.showReminders { context[WatchWire.ctxShowReminders] = v }
    if let v = args.uploadFromWatch { context[WatchWire.ctxUploadFromWatch] = v }
    if let v = args.processOn { context[WatchWire.ctxProcessOn] = v }
    if let title = args.nextTitle {
      context[WatchWire.ctxNextTitle] = title
      context[WatchWire.ctxNextStartMs] = args.nextStartMs ?? 0
      context[WatchWire.ctxNextPlace] = args.nextPlace ?? ""
    }
    lock.unlock()
    sendContext()
    invoke.resolve()
  }

  private func sendContext() {
    guard WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isPaired else { return }
    lock.lock()
    let snapshot = context
    lock.unlock()
    try? WCSession.default.updateApplicationContext(snapshot)
  }

  /// "n of m agreed" for the watch's consent screen. Sent as a message for immediacy and kept in
  /// the context so a watch that was not listening reads it when it wakes.
  @objc public func consentProgress(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ConsentProgressArgs.self)
    let progress: [String: Any] = [WatchWire.requestId: args.requestId, WatchWire.agreed: args.agreed, WatchWire.total: args.total]
    lock.lock()
    context[WatchWire.ctxConsent] = progress
    lock.unlock()
    sendContext()
    if WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isReachable {
      var message = progress
      message[WatchWire.kind] = WatchWire.kindConsentProgress
      WCSession.default.sendMessage(message, replyHandler: nil, errorHandler: nil)
    }
    invoke.resolve()
  }

  /// The write-up of a watch recording is finished: the watch shows "Ready on iPhone".
  @objc public func notifyOutcomeReady(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(OutcomeReadyArgs.self)
    guard WatchCapturePlugin.isSafe(args.watchId) else {
      invoke.reject("Invalid recording id")
      return
    }
    if WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isPaired {
      WCSession.default.transferUserInfo([WatchWire.outcomeReady: args.watchId, WatchWire.meetingId: args.meetingId, WatchWire.title: args.title])
    }
    invoke.resolve()
  }

  // MARK: WCSessionDelegate

  func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
    guard state == .activated else { return }
    sendContext()
    push(["kind": "state_changed"])
    // Acknowledgements sent before the session was active were dropped. Say it again for every
    // recording already imported: the watch ignores an id it no longer has.
    let names = (try? FileManager.default.contentsOfDirectory(atPath: WatchCapturePlugin.inbox.path)) ?? []
    for name in names where name.hasSuffix(".done") {
      let id = String(name.dropLast(".done".count))
      if WatchCapturePlugin.isSafe(id) { sendAcknowledgement(id) }
    }
  }
  func sessionReachabilityDidChange(_ session: WCSession) { push(["kind": "state_changed"]) }
  func sessionWatchStateDidChange(_ session: WCSession) { push(["kind": "state_changed"]) }
  func session(_ session: WCSession, didReceiveApplicationContext applicationContext: [String: Any]) {
    push(["kind": "state_changed"])  // the watch's queue changed
  }

  /// Watch -> phone messages: a consent card request or cancel, and "open this session".
  func session(_ session: WCSession, didReceiveMessage message: [String: Any]) {
    switch message[WatchWire.kind] as? String {
    case WatchWire.kindConsentRequest:
      guard let id = message[WatchWire.requestId] as? String, WatchCapturePlugin.isSafe(id) else { return }
      push(["kind": "consent_requested", "requestId": id])
    case WatchWire.kindConsentCancel:
      guard let id = message[WatchWire.requestId] as? String, WatchCapturePlugin.isSafe(id) else { return }
      push(["kind": "consent_cancelled", "requestId": id])
    case WatchWire.kindOpenSession:
      if let id = message[WatchWire.meetingId] as? String { push(["kind": "open_session", "meetingId": id]) }
    default:
      break
    }
  }

  func sessionDidBecomeInactive(_ session: WCSession) {}
  func sessionDidDeactivate(_ session: WCSession) { session.activate() }

  /// Runs on a background queue. The file at `file.fileURL` is deleted by the system as soon
  /// as this returns, so it is moved before anything else happens.
  func session(_ session: WCSession, didReceive file: WCSessionFile) {
    let meta = file.metadata ?? [:]
    guard let id = meta[WatchWire.id] as? String, WatchCapturePlugin.isSafe(id),
      let index = meta[WatchWire.chunkIndex] as? Int, let count = meta[WatchWire.chunkCount] as? Int,
      index >= 0, count > 0, count <= 2000, index < count
    else { return }
    let fm = FileManager.default

    if fm.fileExists(atPath: WatchCapturePlugin.doneURL(id).path) {
      // Already imported; the watch evidently missed the acknowledgement.
      sendAcknowledgement(id)
      return
    }
    if fm.fileExists(atPath: WatchCapturePlugin.audioURL(id).path) { return }  // joined, awaiting import

    // A repeat chunk while the others are being joined: the joined file is built from what is
    // already here, and replacing a chunk under the export would corrupt it.
    lock.lock()
    let joining = assembling.contains(id)
    lock.unlock()
    if joining { return }

    do {
      try fm.createDirectory(at: WatchCapturePlugin.chunksURL(id), withIntermediateDirectories: true)
      // The metadata first: without it `assembleIfComplete` reads a count of 0 and waits forever.
      try JSONSerialization.data(withJSONObject: meta).write(to: WatchCapturePlugin.metaURL(id))
      let destination = WatchCapturePlugin.chunksURL(id).appendingPathComponent(String(format: "chunk-%05d.%@", index, file.fileURL.pathExtension.isEmpty ? "m4a" : file.fileURL.pathExtension))
      if fm.fileExists(atPath: destination.path) { try fm.removeItem(at: destination) }
      try fm.moveItem(at: file.fileURL, to: destination)
    } catch {
      return
    }
    assembleIfComplete(id)
  }
}

@_cdecl("init_plugin_watch_capture")
func initPlugin() -> Plugin {
  return WatchCapturePlugin()
}
