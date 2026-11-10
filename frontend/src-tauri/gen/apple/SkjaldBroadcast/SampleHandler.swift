import AVFoundation
import CoreMedia
import ReplayKit

/// The ReplayKit Broadcast Upload Extension that carries other apps' audio to Skjald
/// (docs/IOS_SYSTEM_AUDIO.md).
///
/// The person starts it from the app (an `RPSystemBroadcastPickerView`, then "Start Broadcast" in
/// the system sheet); iOS then runs this process, separate from the app, and hands it every
/// sample buffer. Only `.audioApp` (what the call app plays: the remote participants) is kept.
/// `.audioMic` is dropped on purpose: the app records the microphone itself, and sending it
/// through here too would put the person's voice in twice. `.video` is dropped without being
/// touched.
///
/// Hard limit: iOS kills a broadcast extension at about 50 MB. Nothing here retains more than
/// one buffer, and the ring file is written with `pwrite`, not mapped.
///
/// The extension never decides anything about consent or transcription. It copies samples into
/// the shared container, only while the app has opened the capture gate, and says whether it is
/// alive; the app decides what to do with them.
class SampleHandler: RPBroadcastSampleHandler {
  /// Must equal `SkjaldBroadcastShared.appGroup` in the plugin and the entitlement in project.broadcast.yml.
  static let appGroup = "group.skjald.vaerksted.ai"
  static let ringFileName = "broadcast-app-audio.ring"

  private var ring: BroadcastRingWriter?
  private let converter = BroadcastAudioConverter()
  // No gap filling here: when the other app plays nothing, ReplayKit sends no buffers, and the app
  // side (`ios_broadcast.rs`) paces the stream by the clock, padding quiet stretches with silence.
  /// A call app may play nothing for a while (everyone is quiet), and ReplayKit then sends no
  /// `.audioApp` buffers. The heartbeat keeps the app from reading that as "the broadcast died".
  private var heartbeat: DispatchSourceTimer?

  override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
    guard
      let container = FileManager.default.containerURL(
        forSecurityApplicationGroupIdentifier: Self.appGroup)
    else {
      // No App Group: this build was signed without the capability. Say so and stop; the app
      // reports the same condition as "not available".
      finishBroadcastWithError(Self.error(1, "Skjald cannot share audio in this build."))
      return
    }
    let url = container.appendingPathComponent(Self.ringFileName)
    // Audio is written only while the app holds this gate open, i.e. while its recording is past
    // consent (docs/IOS_SYSTEM_AUDIO.md). A broadcast started from Control Centre first writes nothing.
    let gate = container.appendingPathComponent(BroadcastCaptureGate.fileName)
    guard let ring = BroadcastRingWriter(url: url, gate: gate, session: UInt64.random(in: 1...UInt64.max)) else {
      finishBroadcastWithError(Self.error(2, "Skjald could not open its audio file."))
      return
    }
    self.ring = ring
    // Same Data Protection class as the rest of the app's data (data_protection.rs): readable
    // after the first unlock, so a locked phone keeps recording but a stolen one at rest is not open.
    try? FileManager.default.setAttributes(
      [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: url.path)
    ring.beat(nowMs: Self.nowMs())
    let timer = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "skjald.broadcast.heartbeat"))
    timer.schedule(deadline: .now() + 1, repeating: 1)
    timer.setEventHandler { [weak self] in self?.ring?.beat(nowMs: Self.nowMs()) }
    timer.resume()
    heartbeat = timer
  }

  override func broadcastPaused() {}
  override func broadcastResumed() {}

  override func broadcastFinished() {
    heartbeat?.cancel()
    heartbeat = nil
    ring?.setState(.stopped)
    ring = nil
  }

  override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
    guard sampleBufferType == .audioApp, let ring else { return }

    // The app asks for the broadcast to end when its recording stops, so a broadcast (and the
    // red status bar) does not outlive the meeting.
    if ring.stopRequested {
      ring.setState(.stopped)
      finishBroadcastWithError(Self.error(0, "Skjald stopped sharing audio because the recording ended."))
      return
    }

    let now = Self.nowMs()
    guard let samples = converter.convert(sampleBuffer), !samples.isEmpty else { return }
    _ = samples.withUnsafeBufferPointer { ring.append($0, nowMs: now) }
  }

  private static func nowMs() -> UInt64 { UInt64(Date().timeIntervalSince1970 * 1000) }

  private static func error(_ code: Int, _ message: String) -> NSError {
    NSError(
      domain: "skjald.vaerksted.ai.broadcast", code: code,
      userInfo: [NSLocalizedFailureReasonErrorKey: message])
  }
}
