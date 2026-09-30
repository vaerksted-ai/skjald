import Foundation
import WatchConnectivity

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
  }

  @Published private(set) var phase: Phase = .idle
  @Published private(set) var inQueue = 0
  @Published private(set) var queuedBytes: Int64 = 0

  private var progressTimer: Timer?
  private var lastDelivered: QueuedRecording?

  func activate() {
    guard WCSession.isSupported() else { return }
    WCSession.default.delegate = self
    WCSession.default.activate()
    refresh()
  }

  /// Hands every queued recording to the system. Safe to call repeatedly: one already in
  /// flight is not queued twice.
  func sendPending() {
    guard WCSession.isSupported(), WCSession.default.activationState == .activated else { return }
    let inFlight = Set(WCSession.default.outstandingFileTransfers.compactMap { Self.key($0.file.metadata) })
    for item in RecordingQueue.shared.pending {
      for (index, name) in item.chunks.enumerated() {
        let metadata: [String: Any] = [
          Wire.id: item.id,
          Wire.chunkIndex: index,
          Wire.chunkCount: item.chunks.count,
          Wire.startedAtMs: item.startedAt.timeIntervalSince1970 * 1000,
          Wire.durationSeconds: item.durationSeconds,
          Wire.markersSeconds: item.markersSeconds,
        ]
        if inFlight.contains(Self.key(metadata) ?? "") { continue }
        WCSession.default.transferFile(RecordingQueue.chunkURL(item.id, name), metadata: metadata)
      }
    }
    refresh()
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
        self.phase = self.lastDelivered.map(Phase.delivered) ?? .idle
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
    }
  }

  func dismissDelivered() {
    lastDelivered = nil
    refresh()
  }

  // MARK: WCSessionDelegate

  func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
    if state == .activated { sendPending() }
  }

  func sessionReachabilityDidChange(_ session: WCSession) {
    if session.isReachable { sendPending() }
  }

  func session(_ session: WCSession, didFinish fileTransfer: WCSessionFileTransfer, error: Error?) {
    // Completed is not delivered: the recording stays queued until the phone acknowledges.
    // A failed transfer is retried by the next sendPending().
    refresh()
    if error != nil { DispatchQueue.main.asyncAfter(deadline: .now() + 30) { [weak self] in self?.sendPending() } }
  }

  func session(_ session: WCSession, didReceiveUserInfo userInfo: [String: Any] = [:]) {
    guard let id = userInfo[Wire.acknowledged] as? String else { return }
    if let item = RecordingQueue.shared.all.first(where: { $0.id == id }), !item.delivered {
      lastDelivered = item
    }
    RecordingQueue.shared.markDelivered(id)
    refresh()
  }
}
