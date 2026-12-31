import AVFoundation
import Foundation
import UserNotifications
import WatchKit

/// Records to AAC in two-minute chunks, so a killed app loses at most the minute in flight.
/// Each chunk is copied into the queue and sent to the phone the moment it closes (`publishClosedChunk`),
/// so the phone has the recording as it is made; Stop queues what is left and says the recording is finished. A chunk directory with a `session.json` that
/// is still there at launch is a recording that was cut short: `recoverInterrupted` queues
/// the chunks that can be read.
final class Recorder: NSObject, ObservableObject, AVAudioRecorderDelegate {
  /// What the wrist did before recording started: the announcement said, and the phone card asked.
  struct ConsentMeta {
    var requestId: String?
    var announcedAtMs: Double
    var announceLine: String
  }

  enum Failure: Error { case permissionDenied, couldNotStart, lowStorage, nothingRecorded }

  /// How long one chunk is. A chunk the app is killed in the middle of cannot be read, so this is also the most that
  /// a kill can cost; a longer chunk means fewer radio wake-ups. Two minutes pending the battery test.
  static let chunkSeconds: TimeInterval = 120
  /// Below this much free space recording refuses to start and stops if it is reached.
  static let minimumFreeBytes: Int64 = 100 * 1024 * 1024
  /// Longest recording; the watch stops itself here. Recorded time, not wall time (`RecordingLimit`).
  static let maximumSeconds: TimeInterval = RecordingLimit.recordedSeconds

  @Published private(set) var isRecording = false
  @Published private(set) var elapsed: TimeInterval = 0
  @Published private(set) var markCount = 0
  @Published private(set) var level: Float = 0
  /// Something took the microphone and it could not be had back while the app was in the background:
  /// the recording is still open, the person has been told, and it continues when they return.
  @Published private(set) var waitingToResume = false
  /// The person pressed Pause: the recording is open but nothing is written until Resume (`PauseRules`).
  /// Never the same as `waitingToResume`, which is the watch waiting for the microphone after a call.
  @Published private(set) var paused = false

  /// The recording in progress, so launch recovery never mistakes it for an interrupted one.
  nonisolated(unsafe) private static var activeID: String?
  private var recorder: AVAudioRecorder?
  private var session: SessionFile?
  private var chunkIndex = 0
  /// The chunk being recorded: closed and published when the next one starts, or at Stop.
  private var currentChunkURL: URL?
  private var chunkTimer: Timer?
  private var tick: Timer?
  private var startedAt = Date()
  private var carried: TimeInterval = 0
  private var singleCAF = false
  private var interruptionBeganAt: Date?
  private var waitingSince: Date?
  private var noticeTimer: Timer?
  private var giveUpTimer: Timer?
  private static let pausedNoticeID = "recording-paused"
  private static let endedEarlyNoticeID = "recording-ended-early"
  private var batteryAtStart = 0

  /// `session.json`: enough to rebuild a recording after a kill.
  private struct SessionFile: Codable {
    var id: String
    var startedAt: Date
    var markersSeconds: [Double]
    /// What was agreed before recording (see `ConsentMeta`); the phone keeps it with the session.
    var consentRequestId: String?
    var announcedAtMs: Double?
    var announceLine: String?
  }

  private static var root: URL {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    let dir = base.appendingPathComponent("Recording", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  private static func freeBytes() -> Int64 {
    let attributes = try? FileManager.default.attributesOfFileSystem(forPath: NSHomeDirectory())
    return (attributes?[.systemFreeSize] as? NSNumber)?.int64Value ?? .max
  }

  // MARK: Start, mark, stop

  func start(consent: ConsentMeta? = nil) async throws {
    guard Self.freeBytes() > Self.minimumFreeBytes else { throw Failure.lowStorage }
    EarlyEndNotice.clear()  // a new recording: the last one's notice has been seen
    let allowed = await withCheckedContinuation { continuation in
      AVAudioSession.sharedInstance().requestRecordPermission { continuation.resume(returning: $0) }
    }
    guard allowed else { throw Failure.permissionDenied }

    let audioSession = AVAudioSession.sharedInstance()
    try audioSession.setCategory(.record, mode: .default)
    try audioSession.setActive(true)
    NotificationCenter.default.addObserver(
      self, selector: #selector(handleInterruption(_:)), name: AVAudioSession.interruptionNotification, object: audioSession)

    singleCAF = Experiment.singleCAF
    batteryAtStart = BatteryProbe.level()
    let id = UUID().uuidString.lowercased()
    try FileManager.default.createDirectory(at: Self.chunkDirectory(id), withIntermediateDirectories: true)
    let file = SessionFile(
      id: id, startedAt: Date(), markersSeconds: [], consentRequestId: consent?.requestId,
      announcedAtMs: consent?.announcedAtMs, announceLine: consent?.announceLine)
    try persist(file)
    Self.activeID = id

    await MainActor.run {
      session = file
      chunkIndex = 0
      carried = 0
      startedAt = file.startedAt
      markCount = 0
      elapsed = 0
      paused = false
    }
    try startChunk()
    // Asked once, after audio is running, so the prompt never delays the first recording: it is what
    // lets "Recording paused" reach the wrist if a call takes the microphone with the wrist down.
    Task { _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) }
    await MainActor.run {
      isRecording = true
      startChunkTimer()
      tick = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in self?.update() }
    }
  }

  private func startChunkTimer() {
    chunkTimer?.invalidate()
    guard !singleCAF else { return }
    chunkTimer = Timer.scheduledTimer(withTimeInterval: Self.chunkSeconds, repeats: true) { [weak self] _ in self?.rotate() }
  }

  /// Tap on the waveform: a moment to come back to. False while paused: there is nothing to mark.
  @discardableResult
  func mark() -> Bool {
    guard var file = session, PauseRules.canMark(isRecording: isRecording, paused: paused) else { return false }
    file.markersSeconds.append(currentElapsed())
    session = file
    markCount = file.markersSeconds.count
    try? persist(file)
    return true
  }

  // MARK: Pause and resume (the person's, not an interruption's)

  /// Pause closes the chunk in hand (so it is on disk and on its way to the phone, like an interruption
  /// does) and gives the microphone up: the orange dot goes, and nothing is written. The recording stays
  /// open; the timer shows recorded time and stands still. The chunk timer stops too, so the chunk
  /// after Resume is a full one. With the wrist down the app may be suspended, or killed, while paused:
  /// a killed app's recording is queued at the next launch (`recoverInterrupted`), saved as it was.
  func pause() {
    guard PauseRules.canPause(isRecording: isRecording, paused: paused, waitingToResume: waitingToResume), recorder != nil else { return }
    chunkTimer?.invalidate(); chunkTimer = nil
    closeCurrentChunk()
    paused = true
    try? AVAudioSession.sharedInstance().setActive(false)
    update()
  }

  /// Takes the microphone back and opens the next chunk. False if the system refuses it right now; the
  /// recording then stays paused and the person can try again or stop.
  @discardableResult
  func resume() -> Bool {
    guard PauseRules.canResume(isRecording: isRecording, paused: paused), recorder == nil else { return false }
    guard resumeCapture() else { return false }
    paused = false
    startChunkTimer()
    return true
  }

  /// Stops and queues. Returns the queued recording.
  @discardableResult
  func stop() async throws -> QueuedRecording {
    guard isRecording else { throw Failure.nothingRecorded }  // already stopped (a tap and a rotation can race)
    chunkTimer?.invalidate(); tick?.invalidate()
    chunkTimer = nil; tick = nil
    let totalSeconds = currentElapsed()
    recorder?.stop()
    recorder = nil
    publishClosedChunk(currentChunkURL)  // nil when rotate or an interruption already closed it
    currentChunkURL = nil
    isRecording = false
    paused = false
    try? AVAudioSession.sharedInstance().setActive(false)
    clearWaiting()
    NotificationCenter.default.removeObserver(self, name: AVAudioSession.interruptionNotification, object: nil)
    let minutes = Int(totalSeconds / 60)
    Experiment.setLastRun("\(singleCAF ? "CAF" : "m4a chunks"): battery \(batteryAtStart)% to \(BatteryProbe.level())% in \(minutes) min")
    guard let file = session else { throw Failure.nothingRecorded }
    session = nil
    Self.activeID = nil
    let item = try await Self.finish(file)
    // Whatever way the recording ended (Stop, the time limit, low storage, a call that never gave the
    // microphone back): the rest of the chunks and the "finished" message go to the phone.
    Transfer.shared.sendPending()
    return item
  }

  // MARK: Chunks

  /// A chunk has just been closed: check it can be read, copy it into the queue folder (so it
  /// outlives the recording's working folder) and hand it to the phone at once.
  private func publishClosedChunk(_ url: URL?) {
    guard let url, let file = session else { return }
    // "Send while recording" off (the battery test): the chunk is still copied into the queue, and
    // `sendPending` at Stop sends them all.
    let stream = Experiment.streamWhileRecording
    var consent: [String: Any] = [:]
    if let v = file.consentRequestId { consent[Wire.consentRequestId] = v }
    if let v = file.announcedAtMs { consent[Wire.announcedAtMs] = v }
    if let v = file.announceLine { consent[Wire.announceLine] = v }
    let id = file.id, startedAt = file.startedAt
    Task.detached {
      // A chunk with no audio in it (the app was interrupted before it wrote anything) is not sent.
      guard let length = try? await AVURLAsset(url: url).load(.duration), length.seconds > 0 else { return }
      let target = RecordingQueue.directory(for: id)
      try? FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
      let destination = target.appendingPathComponent(url.lastPathComponent)
      try? FileManager.default.removeItem(at: destination)
      guard (try? FileManager.default.copyItem(at: url, to: destination)) != nil else { return }
      guard stream else { return }
      Transfer.shared.streamChunk(recordingId: id, name: url.lastPathComponent, startedAt: startedAt, consent: consent)
    }
  }

  /// Stops the chunk being recorded, counts its length and sends it on. The next `startChunk` (after
  /// `chunkIndex += 1`) continues the recording; the gap in between is not in the audio.
  private func closeCurrentChunk() {
    carried += recorder?.currentTime ?? 0
    recorder?.stop()
    recorder = nil
    publishClosedChunk(currentChunkURL)
    currentChunkURL = nil
  }

  private static func chunkDirectory(_ id: String) -> URL { root.appendingPathComponent(id, isDirectory: true) }
  private static func sessionURL(_ id: String) -> URL { chunkDirectory(id).appendingPathComponent("session.json") }

  private func persist(_ file: SessionFile) throws {
    try JSONEncoder().encode(file).write(to: Self.sessionURL(file.id), options: .atomic)
  }

  private func startChunk() throws {
    guard let file = session else { throw Failure.couldNotStart }
    let url = Self.chunkDirectory(file.id).appendingPathComponent(String(format: "chunk-%05d.\(singleCAF ? "caf" : "m4a")", chunkIndex))
    let settings: [String: Any] = [
      AVFormatIDKey: kAudioFormatMPEG4AAC,
      AVSampleRateKey: 16_000,
      AVNumberOfChannelsKey: 1,
      AVEncoderBitRateKey: 32_000,
    ]
    let next = try AVAudioRecorder(url: url, settings: settings)
    next.delegate = self
    next.isMeteringEnabled = true
    guard next.record() else { throw Failure.couldNotStart }
    recorder = next
    currentChunkURL = url
  }

  /// A call, Siri or a timer takes the microphone: close the chunk in hand (so what was said is on
  /// disk) and keep the recording open. When the interruption ends the microphone is taken back; if
  /// that cannot be done in the background (watchOS is strict about it), the recording waits for the
  /// person instead of ending (`InterruptionPolicy`). Whatever was said in between is not captured.
  @objc private func handleInterruption(_ notification: Notification) {
    guard isRecording, let raw = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
      let type = AVAudioSession.InterruptionType(rawValue: raw)
    else { return }
    DispatchQueue.main.async { [weak self] in
      guard let self, self.isRecording else { return }
      switch type {
      case .began:
        guard self.recorder != nil else { return }  // paused, or already closed: nothing to take
        self.closeCurrentChunk()
        self.interruptionBeganAt = Date()
        // No end heard in the background: say so, instead of recording nothing for an hour.
        self.noticeTimer?.invalidate()
        self.noticeTimer = Timer.scheduledTimer(withTimeInterval: InterruptionPolicy.silenceBeforeNotice, repeats: false) { [weak self] _ in
          guard let self, self.isRecording, self.recorder == nil, !self.waitingToResume, !self.paused else { return }
          let since = Date().timeIntervalSince(self.interruptionBeganAt ?? Date())
          if InterruptionPolicy.shouldNotifyForSilence(secondsSinceBegan: since, appIsActive: Self.appIsActive) { self.beginWaiting() }
        }
      case .ended:
        // A deliberate pause is left alone: only Resume takes the microphone back.
        guard self.recorder == nil, PauseRules.resumesOnInterruptionEnd(paused: self.paused) else { return }
        self.noticeTimer?.invalidate()
        self.noticeTimer = nil
        switch InterruptionPolicy.afterEnd(resumed: self.resumeCapture(), appIsActive: Self.appIsActive) {
        case .continueRecording: self.interruptionBeganAt = nil
        case .waitForUser: self.beginWaiting()
        case .stopAndKeep: Task { _ = try? await self.stop() }
        }
      @unknown default:
        break
      }
    }
  }

  private static var appIsActive: Bool { WKApplication.shared().applicationState == .active }

  /// Takes the microphone back and starts the next chunk. False when the system will not give it.
  @discardableResult
  private func resumeCapture() -> Bool {
    do {
      try AVAudioSession.sharedInstance().setActive(true)
      chunkIndex += 1
      try startChunk()
      return true
    } catch {
      return false
    }
  }

  /// The recording stays open, the person is told on the wrist, and it is saved as it is if they do
  /// not come back within `InterruptionPolicy.maximumWait`.
  private func beginWaiting() {
    guard isRecording, !waitingToResume, !paused else { return }
    waitingToResume = true
    waitingSince = Date()
    postPausedNotice()
    giveUpTimer?.invalidate()
    giveUpTimer = Timer.scheduledTimer(withTimeInterval: InterruptionPolicy.maximumWait, repeats: false) { [weak self] _ in
      guard let self, self.waitingToResume else { return }
      let waited = Date().timeIntervalSince(self.waitingSince ?? Date())
      if InterruptionPolicy.shouldGiveUp(waitedSeconds: waited) {
        Task {
          // Saved as it is: the wearer is told on the wrist and, if they are not looking, by notification.
          if let item = try? await self.stop() {
            EarlyEndNotice.remember(seconds: item.durationSeconds)
            Self.postEndedEarlyNotice(seconds: item.durationSeconds)
          }
          Transfer.shared.sendPending()
        }
      }
    }
  }

  /// The wrist is back (the app came to the front) or the person tapped continue. Never resumes a
  /// deliberate pause (`PauseRules.resumesOnActivate`).
  func resumeIfWaiting() {
    guard isRecording, recorder == nil, PauseRules.resumesOnActivate(paused: paused, waitingToResume: waitingToResume) else { return }
    if resumeCapture() {
      interruptionBeganAt = nil
      clearWaiting()
    }
    // Still not possible: stay waiting; the banner and the time limit still stand.
  }

  private func clearWaiting() {
    waitingToResume = false
    waitingSince = nil
    noticeTimer?.invalidate(); noticeTimer = nil
    giveUpTimer?.invalidate(); giveUpTimer = nil
    UNUserNotificationCenter.current().removePendingNotificationRequests(withIdentifiers: [Self.pausedNoticeID])
    UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [Self.pausedNoticeID])
  }

  private func postPausedNotice() {
    let content = UNMutableNotificationContent()
    content.title = WatchCopy.t("Recording paused")
    content.body = WatchCopy.t("Something took the microphone. Tap to continue. What was said until then is saved.")
    content.sound = .default
    let request = UNNotificationRequest(
      identifier: Self.pausedNoticeID, content: content, trigger: UNTimeIntervalNotificationTrigger(timeInterval: 1, repeats: false))
    UNUserNotificationCenter.current().add(request)
  }

  private static func postEndedEarlyNotice(seconds: TimeInterval) {
    let content = UNMutableNotificationContent()
    content.title = EarlyEndNotice.title()
    content.body = EarlyEndNotice.saved(seconds: seconds) + "."
    content.sound = .default
    let request = UNNotificationRequest(
      identifier: endedEarlyNoticeID, content: content, trigger: UNTimeIntervalNotificationTrigger(timeInterval: 1, repeats: false))
    UNUserNotificationCenter.current().add(request)
  }

  private func rotate() {
    guard recorder != nil else { return }  // interrupted or paused: the resume starts the next chunk
    closeCurrentChunk()
    chunkIndex += 1
    // `carried` is recorded seconds, so the limit is on what was recorded, not on how long ago it started.
    if RecordingLimit.reached(recordedSeconds: carried) || Self.freeBytes() < Self.minimumFreeBytes {
      Task { _ = try? await stop() }
      return
    }
    do { try startChunk() } catch { Task { _ = try? await stop() } }
  }

  private func currentElapsed() -> TimeInterval { carried + (recorder?.currentTime ?? 0) }

  private func update() {
    elapsed = currentElapsed()
    recorder?.updateMeters()
    let power = recorder?.averagePower(forChannel: 0) ?? -60
    level = Float(max(0, min(1, (power + 50) / 50)))
  }

  // MARK: Finishing and recovery

  /// Moves a recording's chunks into `Queue/<id>/` and queues it. The chunks are not joined
  /// here: AVAssetExportSession does not exist on watchOS, so the phone does that.
  private static func finish(_ file: SessionFile) async throws -> QueuedRecording {
    let directory = chunkDirectory(file.id)
    let found = ((try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? [])
      .filter { $0.lastPathComponent.hasPrefix("chunk-") && ["m4a", "caf"].contains($0.pathExtension) }
      .sorted { $0.lastPathComponent < $1.lastPathComponent }

    // A chunk the app was killed in the middle of has no moov atom and cannot be read; it is
    // dropped rather than sent. What was written before it is kept.
    var readable: [(url: URL, seconds: Double)] = []
    for chunk in found {
      if let length = try? await AVURLAsset(url: chunk).load(.duration), length.seconds > 0 {
        readable.append((chunk, length.seconds))
      }
    }
    guard !readable.isEmpty else { throw Failure.nothingRecorded }

    // Copy, not move: if anything below throws, the originals are intact for the next attempt.
    // The queue folder may already hold chunks sent while recording; they are kept (and their
    // transfers with them), and only what is missing is copied. Names keep the chunk's own position,
    // which is what the phone joins by: a dropped unreadable chunk leaves a gap, never a renumbering.
    let target = RecordingQueue.directory(for: file.id)
    try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
    var names: [String] = []
    var bytes: Int64 = 0
    for chunk in readable {
      let name = chunk.url.lastPathComponent
      let destination = target.appendingPathComponent(name)
      if !FileManager.default.fileExists(atPath: destination.path) {
        try FileManager.default.copyItem(at: chunk.url, to: destination)
      }
      bytes += (try? FileManager.default.attributesOfItem(atPath: destination.path)[.size] as? Int64) ?? 0
      names.append(name)
    }
    let seconds = readable.reduce(0) { $0 + $1.seconds }
    let item = QueuedRecording(
      id: file.id,
      title: titleFor(file.startedAt),
      startedAt: file.startedAt,
      durationSeconds: seconds,
      markersSeconds: file.markersSeconds.filter { $0 <= seconds },
      bytes: bytes,
      chunks: names,
      consentRequestId: file.consentRequestId,
      announcedAtMs: file.announcedAtMs,
      announceLine: file.announceLine
    )
    RecordingQueue.shared.add(item)
    try? FileManager.default.removeItem(at: directory)
    return item
  }

  static func titleFor(_ date: Date) -> String {
    let formatter = DateFormatter()
    formatter.dateFormat = "d MMM HH:mm"
    return formatter.string(from: date)
  }

  /// At launch: recordings the app was killed in the middle of are joined and queued.
  static func recoverInterrupted() async {
    let dirs = (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
    for dir in dirs {
      guard let data = try? Data(contentsOf: dir.appendingPathComponent("session.json")),
        let file = try? JSONDecoder().decode(SessionFile.self, from: data)
      else { continue }
      if file.id == activeID { continue }
      let kind = (try? FileManager.default.contentsOfDirectory(atPath: dir.path))?.contains { $0.hasSuffix(".caf") } == true ? "CAF" : "m4a chunks"
      if let item = try? await finish(file) {
        EarlyEndNotice.remember(seconds: item.durationSeconds)
        Experiment.setLastRecovery("\(kind): recovered \(timeString(item.durationSeconds))")
      } else {
        Experiment.setLastRecovery("\(kind): nothing readable")
        try? FileManager.default.removeItem(at: dir)
      }
    }
  }
}
