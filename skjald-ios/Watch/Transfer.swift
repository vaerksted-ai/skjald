import Foundation
import WatchConnectivity
import WidgetKit

/// Sends queued recordings to the phone and learns when each one has been imported.
///
/// `transferFile` is queued by the system and survives the app being suspended; it waits for
/// the phone to be reachable. A recording stays in the queue until the phone's acknowledgement
/// arrives by `transferUserInfo`, so a transfer that completes but is never imported is sent
/// again at the next launch.
final class Transfer: NSObject, ObservableObject, WCSessionDelegate {
  static let shared = Transfer()

  enum Phase: Equatable {
    case idle
    case waiting(QueuedRecording)
    case sending(QueuedRecording, fraction: Double)
    case delivered(QueuedRecording)
    /// The phone has written it up: "Ready on iPhone".
    case ready(QueuedRecording, ReadyInfo)
  }

  @Published private(set) var phase: Phase = .idle
  @Published private(set) var inQueue = 0
  @Published private(set) var queuedBytes: Int64 = 0

  @Published private(set) var context = PhoneContext()
  @Published private(set) var consentProgress: ConsentProgress?
  @Published private(set) var isReachable = false
  /// When the phone took a recording and started the write-up; nil once it says the write-up is ready. Shown as
  /// "Writing up" under Record (`StartNote`). Not kept across launches.
  @Published private(set) var writingUpSince: Date?

  private var progressTimer: Timer?
  private var lastDelivered: QueuedRecording?
  private var readyInfo: ReadyInfo?

  private var activated = false

  func activate() {
    guard WCSession.isSupported(), !activated else { return }
    activated = true
    WCSession.default.delegate = self
    WCSession.default.activate()
    Self.forgetAllSent()
    // The last context the phone sent while this app was not running.
    applyContext(WCSession.default.receivedApplicationContext)
    refresh()
  }

  /// Whether a recording finished now would go to the phone, wait, or go to the cloud.
  var route: Route {
    Routing.decide(phoneNearby: isReachable, processOnCloud: context.processOnCloud, uploadFromWatch: context.uploadFromWatch)
  }

  /// A chunk's position, from `chunk-00007.m4a`.
  static func chunkIndex(of name: String) -> Int? {
    guard name.hasPrefix("chunk-") else { return nil }
    let digits = name.dropFirst("chunk-".count).prefix { $0.isNumber }
    return digits.isEmpty ? nil : Int(digits)
  }

  // Chunks the system has finished handing to the phone. Not the same as delivered (that is the phone's
  // acknowledgement), but enough not to send the same minute twice. Forgotten at launch, so a recording the
  // phone never acknowledged is offered again in full.
  private static let sentKey = "skjald.watch.sentChunks"
  private static let sentLock = NSLock()
  private static func sentChunks() -> Set<String> { Set(UserDefaults.standard.stringArray(forKey: sentKey) ?? []) }
  private static func markSent(_ key: String) {
    sentLock.lock(); defer { sentLock.unlock() }
    var all = sentChunks(); all.insert(key)
    UserDefaults.standard.set(Array(all), forKey: sentKey)
  }
  private static func forgetSent(recording id: String) {
    sentLock.lock(); defer { sentLock.unlock() }
    UserDefaults.standard.set(sentChunks().filter { !$0.hasPrefix("\(id)#") }.sorted(), forKey: sentKey)
  }
  private static func forgetAllSent() {
    sentLock.lock(); defer { sentLock.unlock() }
    UserDefaults.standard.removeObject(forKey: sentKey)
  }

  /// A chunk of a recording that is still going, sent the moment it is closed: the phone has the
  /// first chunks while the later ones are being recorded.
  /// The file must be in the queue folder (it is not touched until the phone has imported the recording).
  func streamChunk(recordingId: String, name: String, startedAt: Date, consent: [String: Any]) {
    guard WCSession.isSupported(), WCSession.default.activationState == .activated,
      let index = Self.chunkIndex(of: name)
    else { return }  // not active yet: `sendPending` after Stop sends everything that is missing
    let key = "\(recordingId)#\(index)"
    if WCSession.default.outstandingFileTransfers.contains(where: { Self.key($0.file.metadata) == key }) { return }
    let metadata: [String: Any] = [
      Wire.id: recordingId,
      Wire.chunkIndex: index,
      Wire.startedAtMs: startedAt.timeIntervalSince1970 * 1000,
    ].merging(consent) { $1 }
    WCSession.default.transferFile(RecordingQueue.chunkURL(recordingId, name), metadata: metadata)
  }

  private var finishedSent = Set<String>()

  /// Tells the phone the recording has stopped and which chunks it is made of. By `transferUserInfo`, which
  /// is queued: it arrives (and wakes the phone's app) even if the phone was out of reach when Stop was tapped.
  private func sendFinished(_ item: QueuedRecording) {
    guard !finishedSent.contains(item.id) else { return }
    finishedSent.insert(item.id)
    var info: [String: Any] = [
      Wire.kind: Wire.kindRecordingFinished,
      Wire.id: item.id,
      Wire.chunkIndices: item.chunks.compactMap(Self.chunkIndex(of:)),
      Wire.startedAtMs: item.startedAt.timeIntervalSince1970 * 1000,
      Wire.durationSeconds: item.durationSeconds,
      Wire.markersSeconds: item.markersSeconds,
    ]
    info.merge(Self.consentMetadata(item)) { $1 }
    WCSession.default.transferUserInfo(info)
  }

  /// Hands every queued recording to the system: the chunks not already on their way, then the
  /// message that the recording is finished. Safe to call repeatedly.
  func sendPending() {
    guard WCSession.isSupported(), WCSession.default.activationState == .activated else { return }
    let inFlight = Set(WCSession.default.outstandingFileTransfers.compactMap { Self.key($0.file.metadata) })
    let sent = Self.sentChunks()
    for item in RecordingQueue.shared.pending {
      let indices = item.chunks.compactMap(Self.chunkIndex(of:))
      for name in item.chunks {
        guard let index = Self.chunkIndex(of: name) else { continue }
        let key = "\(item.id)#\(index)"
        if inFlight.contains(key) || sent.contains(key) { continue }
        let metadata: [String: Any] = [
          Wire.id: item.id,
          Wire.chunkIndex: index,
          Wire.chunkIndices: indices,
          Wire.startedAtMs: item.startedAt.timeIntervalSince1970 * 1000,
          Wire.durationSeconds: item.durationSeconds,
          Wire.markersSeconds: item.markersSeconds,
        ]
        .merging(Self.consentMetadata(item)) { $1 }
        WCSession.default.transferFile(RecordingQueue.chunkURL(item.id, name), metadata: metadata)
      }
      sendFinished(item)
    }
    refresh()
  }

  private static func consentMetadata(_ item: QueuedRecording) -> [String: Any] {
    var out: [String: Any] = [:]
    if let v = item.consentRequestId { out[Wire.consentRequestId] = v }
    if let v = item.announcedAtMs { out[Wire.announcedAtMs] = v }
    if let v = item.announceLine { out[Wire.announceLine] = v }
    return out
  }

  private static func key(_ metadata: [String: Any]?) -> String? {
    guard let id = metadata?[Wire.id] as? String, let index = metadata?[Wire.chunkIndex] as? Int else { return nil }
    return "\(id)#\(index)"
  }

  func refresh() {
    DispatchQueue.main.async {
      let pending = RecordingQueue.shared.pending
      self.inQueue = pending.count
      self.queuedBytes = pending.reduce(0) { $0 + $1.bytes }
      guard let head = pending.first else {
        self.progressTimer?.invalidate(); self.progressTimer = nil
        if let info = self.readyInfo, let item = RecordingQueue.shared.all.first(where: { $0.id == info.watchId }) {
          self.phase = .ready(item, info)
        } else {
          self.phase = self.lastDelivered.map(Phase.delivered) ?? .idle
        }
        self.publishQueue()
        return
      }
      let active = WCSession.default.outstandingFileTransfers.filter { ($0.file.metadata?[Wire.id] as? String) == head.id && $0.isTransferring }
      if !active.isEmpty {
        // Chunks are equal-sized but the last, so the average is close enough for a bar.
        let still = active.reduce(0.0) { $0 + $1.progress.fractionCompleted }
        let outstanding = WCSession.default.outstandingFileTransfers.filter { ($0.file.metadata?[Wire.id] as? String) == head.id }.count
        let done = Double(head.chunks.count - outstanding)
        self.phase = .sending(head, fraction: min(1, (done + still) / Double(max(1, head.chunks.count))))
        if self.progressTimer == nil {
          self.progressTimer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in self?.refresh() }
        }
      } else {
        self.progressTimer?.invalidate(); self.progressTimer = nil
        self.phase = .waiting(head)
      }
      self.publishQueue()
    }
  }

  func dismissDelivered() {
    lastDelivered = nil
    readyInfo = nil
    refresh()
  }

  // MARK: Talking to the phone

  /// Tells the phone how much is waiting here (Settings > Apple Watch shows it). Only the
  /// latest state matters, so this is an application context, not a queue.
  private var publishedQueue: (Int, Int64)?
  private func publishQueue() {
    guard WCSession.isSupported(), WCSession.default.activationState == .activated else { return }
    let now = (inQueue, queuedBytes)
    if let last = publishedQueue, last == now { return }
    publishedQueue = now
    try? WCSession.default.updateApplicationContext([Wire.queueCount: now.0, Wire.queueBytes: now.1])
  }

  /// "Ask on iPhone": the phone shows the participant card and answers with progress. Returns
  /// false if the phone cannot be reached right now (the card needs the app to be running).
  func askPhoneForConsent(requestId: String) -> Bool {
    guard WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isReachable else { return false }
    consentProgress = nil
    WCSession.default.sendMessage([Wire.kind: Wire.kindConsentRequest, Wire.requestId: requestId], replyHandler: nil, errorHandler: nil)
    return true
  }

  func cancelConsent(requestId: String) {
    consentProgress = nil
    guard WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isReachable else { return }
    WCSession.default.sendMessage([Wire.kind: Wire.kindConsentCancel, Wire.requestId: requestId], replyHandler: nil, errorHandler: nil)
  }

  /// "Open on iPhone". The Handoff activity (see `HandoffActivity`) is what opens the app from
  /// the phone's lock screen; the message lets an already running app go straight to the session.
  func openOnPhone(_ info: ReadyInfo) {
    HandoffActivity.offer(meetingId: info.meetingId, title: info.title)
    guard WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isReachable else { return }
    WCSession.default.sendMessage([Wire.kind: Wire.kindOpenSession, Wire.meetingId: info.meetingId], replyHandler: nil, errorHandler: nil)
  }

  private func applyContext(_ raw: [String: Any]) {
    guard !raw.isEmpty else { return }
    DispatchQueue.main.async {
      var next = self.context
      next.apply(raw)
      self.context.save(raw)
      self.context = next
      if let title = raw[Wire.ctxNextTitle] as? String {
        SharedState.setNextMeeting(title: title, startMs: raw[Wire.ctxNextStartMs] as? Double)
      } else if raw.keys.contains(Wire.ctxAnnounce) {
        SharedState.setNextMeeting(title: nil, startMs: nil)
      }
      WidgetCenter.shared.reloadAllTimelines()
      if let c = raw[Wire.ctxConsent] as? [String: Any] { self.applyConsent(c) }
    }
  }

  private func applyConsent(_ c: [String: Any]) {
    guard let id = c[Wire.requestId] as? String, let agreed = c[Wire.agreed] as? Int, let total = c[Wire.total] as? Int else { return }
    consentProgress = ConsentProgress(requestId: id, agreed: agreed, total: total)
  }

  // MARK: WCSessionDelegate

  func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
    DispatchQueue.main.async { self.isReachable = session.isReachable }
    applyContext(session.receivedApplicationContext)
    if state == .activated { sendPending() }
  }

  func sessionReachabilityDidChange(_ session: WCSession) {
    DispatchQueue.main.async { self.isReachable = session.isReachable }
    if session.isReachable { sendPending() }
  }

  func session(_ session: WCSession, didReceiveApplicationContext applicationContext: [String: Any]) {
    applyContext(applicationContext)
  }

  func session(_ session: WCSession, didReceiveMessage message: [String: Any]) {
    if message[Wire.kind] as? String == "consent_progress" { DispatchQueue.main.async { self.applyConsent(message) } }
  }

  func session(_ session: WCSession, didFinish fileTransfer: WCSessionFileTransfer, error: Error?) {
    // Completed is not delivered: the recording stays queued until the phone acknowledges.
    // A failed transfer is retried by the next sendPending().
    if error == nil, let key = Self.key(fileTransfer.file.metadata) { Self.markSent(key) }
    refresh()
    if error != nil { DispatchQueue.main.asyncAfter(deadline: .now() + 30) { [weak self] in self?.sendPending() } }
  }

  func session(_ session: WCSession, didReceiveUserInfo userInfo: [String: Any] = [:]) {
    if let id = userInfo[Wire.outcomeReady] as? String {
      readyInfo = ReadyInfo(
        watchId: id, meetingId: userInfo[Wire.meetingId] as? String ?? "", title: userInfo[Wire.title] as? String ?? "")
      RecordingQueue.shared.markDelivered(id)  // the write-up exists, so the import certainly happened
      DispatchQueue.main.async { self.writingUpSince = nil }
      Self.forgetSent(recording: id)
      refresh()
      return
    }
    guard let id = userInfo[Wire.acknowledged] as? String else { return }
    if let item = RecordingQueue.shared.all.first(where: { $0.id == id }), !item.delivered {
      lastDelivered = item
    }
    RecordingQueue.shared.markDelivered(id)
    Self.forgetSent(recording: id)
    DispatchQueue.main.async { self.writingUpSince = Date() }
    refresh()
  }
}
