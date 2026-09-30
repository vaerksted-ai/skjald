import AVFoundation
import Foundation

/// Records to AAC in one-minute chunks, so a killed app loses at most the minute in flight,
/// and hands the chunks to the queue at Stop. A chunk directory with a `session.json` that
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

  static let chunkSeconds: TimeInterval = 60
  /// Below this much free space recording refuses to start and stops if it is reached.
  static let minimumFreeBytes: Int64 = 100 * 1024 * 1024
  /// Longest recording; the watch stops itself here.
  static let maximumSeconds: TimeInterval = 3 * 60 * 60

  @Published private(set) var isRecording = false
  @Published private(set) var elapsed: TimeInterval = 0
  @Published private(set) var markCount = 0
  @Published private(set) var level: Float = 0

  /// The recording in progress, so launch recovery never mistakes it for an interrupted one.
  nonisolated(unsafe) private static var activeID: String?
  private var recorder: AVAudioRecorder?
  private var session: SessionFile?
  private var chunkIndex = 0
  private var chunkTimer: Timer?
  private var tick: Timer?
  private var startedAt = Date()
  private var carried: TimeInterval = 0
  private var singleCAF = false
  private let keepAlive = WorkoutKeepAlive()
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
    }
    try startChunk()
    // After audio is running: the first-use HealthKit permission sheet must not delay it.
    if Experiment.workout { Task { await keepAlive.start() } }
    await MainActor.run {
      isRecording = true
      if !singleCAF {
        chunkTimer = Timer.scheduledTimer(withTimeInterval: Self.chunkSeconds, repeats: true) { [weak self] _ in self?.rotate() }
      }
      tick = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in self?.update() }
    }
  }

  /// Tap on the waveform: a moment to come back to.
  func mark() {
    guard var file = session, isRecording else { return }
    file.markersSeconds.append(currentElapsed())
    session = file
    markCount = file.markersSeconds.count
    try? persist(file)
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
    isRecording = false
    try? AVAudioSession.sharedInstance().setActive(false)
    keepAlive.stop()
    NotificationCenter.default.removeObserver(self, name: AVAudioSession.interruptionNotification, object: nil)
    let minutes = Int(totalSeconds / 60)
    Experiment.setLastRun("\(singleCAF ? "CAF" : "m4a chunks")\(Experiment.workout ? " + workout" : ""): battery \(batteryAtStart)% to \(BatteryProbe.level())% in \(minutes) min")
    guard let file = session else { throw Failure.nothingRecorded }
    session = nil
    Self.activeID = nil
    return try await Self.finish(file)
  }

  // MARK: Chunks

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
  }

  /// A call or Siri takes the microphone: close the chunk in hand (so what was said is on
  /// disk), keep the recording open, and start a new chunk when the interruption ends.
  /// Whatever was said during the interruption is not captured.
  @objc private func handleInterruption(_ notification: Notification) {
    guard isRecording, let raw = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
      let type = AVAudioSession.InterruptionType(rawValue: raw)
    else { return }
    DispatchQueue.main.async { [weak self] in
      guard let self, self.isRecording else { return }
      switch type {
      case .began:
        self.carried += self.recorder?.currentTime ?? 0
        self.recorder?.stop()
        self.recorder = nil
      case .ended:
        guard self.recorder == nil else { return }
        // Resume whatever the system says: the person pressed Record, and a call ending is not
        // a reason to stop listening. If the microphone cannot be had, stop and keep what exists.
        try? AVAudioSession.sharedInstance().setActive(true)
        self.chunkIndex += 1
        if (try? self.startChunk()) == nil { Task { _ = try? await self.stop() } }
      @unknown default:
        break
      }
    }
  }

  private func rotate() {
    guard recorder != nil else { return }  // interrupted: the resume starts the next chunk
    carried += recorder?.currentTime ?? 0
    recorder?.stop()
    chunkIndex += 1
    if carried >= Self.maximumSeconds || Self.freeBytes() < Self.minimumFreeBytes {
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
    let target = RecordingQueue.directory(for: file.id)
    try? FileManager.default.removeItem(at: target)
    try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
    var names: [String] = []
    var bytes: Int64 = 0
    for (index, chunk) in readable.enumerated() {
      let name = String(format: "chunk-%05d.%@", index, chunk.url.pathExtension)
      let destination = target.appendingPathComponent(name)
      try? FileManager.default.removeItem(at: destination)
      try FileManager.default.copyItem(at: chunk.url, to: destination)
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
        Experiment.setLastRecovery("\(kind): recovered \(timeString(item.durationSeconds))")
      } else {
        Experiment.setLastRecovery("\(kind): nothing readable")
        try? FileManager.default.removeItem(at: dir)
      }
    }
  }
}
