import AVFoundation
import LocalAuthentication
import Tauri
import UIKit

struct StartActivityArgs: Decodable {
  let startedAtMs: Double
  let title: String
}

struct ShareFilesArgs: Decodable {
  let paths: [String]
}

struct GenerateArgs: Decodable {
  let request: String
  let id: String
}

struct ProtectDataArgs: Decodable {
  let paths: [String]
  /// Directory names not walked (the downloaded models: large, not sensitive).
  let skip: [String]
}

struct CancelGenerateArgs: Decodable {
  let id: String
}

struct UpdateActivityArgs: Decodable {
  let paused: Bool
  let startedAtMs: Double
  let elapsedSeconds: Double
}

/// Notification names shared, by string, with the app target: its
/// `SkjaldLiveActivityController` (gen/apple/Sources/skjald) listens for
/// `command`, and the Live Activity's Stop button (`StopRecordingIntent`,
/// gen/apple/Shared) posts `stopRequested`.
///
/// ActivityKit types cannot live in this package: an `ActivityAttributes` type
/// must be compiled into both the app and the widget extension, and a Swift
/// package linked into the app is not visible to the extension. So this plugin
/// only relays, and the app target owns the Live Activity.
enum SkjaldLiveActivityNotification {
  static let command = Notification.Name("skjald.liveActivity.command")
  static let stopRequested = Notification.Name("skjald.liveActivity.stopRequested")
  /// Mark, Start, Stop and Send-the-last-outcome from outside the app (the Live Activity's Mark,
  /// Shortcuts, the Control Center button, the Action button). The kinds wait in
  /// `UserDefaults` under `pendingKey` (`SkjaldSystemAction`, gen/apple/Shared), because an
  /// intent that launches the app cold runs before this plugin exists.
  static let systemAction = Notification.Name("skjald.systemAction")
  static let pendingKey = "skjald.pendingSystemActions"
}

/// iOS-only: audio-session interruptions and the recording Live Activity.
///
/// Events are delivered by long-poll: the app's Rust side calls `nextEvent`
/// from a dedicated thread, and this plugin resolves that call with the next
/// queued event. That keeps every call Rust-to-native, like the web-auth
/// plugin, with no webview listener or capability entry to maintain.
class RecordingSessionPlugin: Plugin {
  private let lock = NSLock()
  private var queue: [JsonObject] = []
  private var waiting: Invoke?
  /// The app target's Live Activity controller, created by name so this
  /// package does not depend on the app target. Nil on a build without it.
  private var liveActivityController: NSObject?
  /// True between `startActivity` and `endActivity`: a recording is running,
  /// so battery level is watched. Touched on the main thread only.
  private var recordingActive = false
  /// True once `low_battery` has been sent for this dip. Re-armed when the
  /// level climbs back above `batteryRearmLevel`, so one dip is one event.
  private var lowBatteryReported = false
  private static let lowBatteryLevel: Float = 0.10
  private static let batteryRearmLevel: Float = 0.15

  override init() {
    super.init()
    NotificationCenter.default.addObserver(
      self,
      selector: #selector(handleInterruption(_:)),
      name: AVAudioSession.interruptionNotification,
      object: AVAudioSession.sharedInstance()
    )
    NotificationCenter.default.addObserver(
      self,
      selector: #selector(handleStopRequested(_:)),
      name: SkjaldLiveActivityNotification.stopRequested,
      object: nil
    )
    NotificationCenter.default.addObserver(
      self,
      selector: #selector(handleSystemAction(_:)),
      name: SkjaldLiveActivityNotification.systemAction,
      object: nil
    )
    NotificationCenter.default.addObserver(
      self,
      selector: #selector(handleBatteryLevel(_:)),
      name: UIDevice.batteryLevelDidChangeNotification,
      object: nil
    )
    NotificationCenter.default.addObserver(
      self,
      selector: #selector(handleCloudPush(_:)),
      name: SkjaldCloudPush.pushReceived,
      object: nil
    )
    drainSystemActions()  // whatever launched the app
    drainCloudPushes()  // a silent push that launched the app (CloudPush.swift)
    if let controllerClass = NSClassFromString("SkjaldLiveActivityController") as? NSObject.Type {
      liveActivityController = controllerClass.init()
    }
  }

  deinit {
    NotificationCenter.default.removeObserver(self)
  }

  // MARK: Skjald Cloud push

  @objc private func handleCloudPush(_ notification: Notification) { drainCloudPushes() }

  /// A push for a finished cloud job becomes a `cloud_push_received` event (with `jobId`) for the
  /// core, which fetches the result. Ids wait in defaults until this plugin exists.
  private func drainCloudPushes() {
    for id in SkjaldCloudPush.drainPending() { push(["kind": "cloud_push_received", "jobId": id]) }
  }

  // MARK: System actions

  @objc private func handleSystemAction(_ notification: Notification) { drainSystemActions() }

  /// Turns what intents left in defaults into events, oldest first.
  private func drainSystemActions() {
    let defaults = UserDefaults.standard
    let pending = defaults.stringArray(forKey: SkjaldLiveActivityNotification.pendingKey) ?? []
    guard !pending.isEmpty else { return }
    defaults.removeObject(forKey: SkjaldLiveActivityNotification.pendingKey)
    let known: Set<String> = ["mark_requested", "start_requested", "stop_requested", "send_last_requested"]
    for kind in pending where known.contains(kind) { push(["kind": kind]) }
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

  @objc private func handleInterruption(_ notification: Notification) {
    guard
      let info = notification.userInfo,
      let rawType = info[AVAudioSessionInterruptionTypeKey] as? UInt,
      let type = AVAudioSession.InterruptionType(rawValue: rawType)
    else { return }

    switch type {
    case .began:
      push(["kind": "interruption_began"])
    case .ended:
      var shouldResume = false
      if let rawOptions = info[AVAudioSessionInterruptionOptionKey] as? UInt {
        shouldResume = AVAudioSession.InterruptionOptions(rawValue: rawOptions).contains(.shouldResume)
      }
      push(["kind": "interruption_ended", "shouldResume": shouldResume])
    @unknown default:
      break
    }
  }

  @objc private func handleStopRequested(_ notification: Notification) {
    push(["kind": "stop_requested"])
  }

  // MARK: Battery

  /// Watching starts and stops with the recording (`startActivity` /
  /// `endActivity`), so the battery is never monitored outside a recording.
  private func setBatteryWatch(_ active: Bool) {
    DispatchQueue.main.async {
      self.recordingActive = active
      UIDevice.current.isBatteryMonitoringEnabled = active
      self.lowBatteryReported = false
      if active { self.evaluateBattery() }
    }
  }

  @objc private func handleBatteryLevel(_ notification: Notification) {
    DispatchQueue.main.async { self.evaluateBattery() }
  }

  /// Emits `{kind: "low_battery", level: 0..1}` once when the level falls to
  /// 10% or below; above 15% it re-arms. `level` is -1 when the OS cannot say
  /// (Simulator), which is ignored.
  private func evaluateBattery() {
    guard recordingActive else { return }
    let level = UIDevice.current.batteryLevel
    guard level >= 0 else { return }
    if level > RecordingSessionPlugin.batteryRearmLevel {
      lowBatteryReported = false
    } else if level <= RecordingSessionPlugin.lowBatteryLevel && !lowBatteryReported {
      lowBatteryReported = true
      push(["kind": "low_battery", "level": Double(level)])
    }
  }

  // MARK: Live Activity (relayed to the app target's controller)

  private func postCommand(_ userInfo: [String: Any]) {
    DispatchQueue.main.async {
      NotificationCenter.default.post(name: SkjaldLiveActivityNotification.command, object: nil, userInfo: userInfo)
    }
  }

  @objc public func startActivity(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(StartActivityArgs.self)
    postCommand(["action": "start", "startedAtMs": args.startedAtMs, "title": args.title])
    setBatteryWatch(true)
    invoke.resolve([:])
  }

  @objc public func updateActivity(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UpdateActivityArgs.self)
    postCommand([
      "action": "update",
      "paused": args.paused,
      "startedAtMs": args.startedAtMs,
      "elapsedSeconds": args.elapsedSeconds,
    ])
    invoke.resolve([:])
  }

  @objc public func endActivity(_ invoke: Invoke) {
    postCommand(["action": "end"])
    setBatteryWatch(false)
    invoke.resolve([:])
  }

  // MARK: Share sheet

  /// Exported files (Settings › Export / Share as a file): the system share
  /// sheet, from which the user saves to Files, mails, or AirDrops them.
  @objc public func shareFiles(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ShareFilesArgs.self)
    let urls = args.paths.map { URL(fileURLWithPath: $0) }
    DispatchQueue.main.async {
      guard let presenter = self.manager.viewController else {
        invoke.reject("Nothing to present the share sheet from")
        return
      }
      let sheet = UIActivityViewController(activityItems: urls, applicationActivities: nil)
      // iPad presents share sheets as popovers, which need an anchor.
      sheet.popoverPresentationController?.sourceView = presenter.view
      sheet.popoverPresentationController?.sourceRect = CGRect(
        x: presenter.view.bounds.midX, y: presenter.view.bounds.maxY - 80, width: 1, height: 1)
      presenter.present(sheet, animated: true)
      invoke.resolve([:])
    }
  }

  // MARK: On-device outcome model

  /// The app target's `SkjaldLlamaGenerator` (gen/apple/Sources/skjald), which
  /// links llama.framework. Looked up by name, like the Live Activity
  /// controller, so this package does not depend on llama.
  private var generatorClass: NSObject.Type? {
    NSClassFromString("SkjaldLlamaGenerator") as? NSObject.Type
  }

  /// Runs the llama-helper sidecar's JSON `generate` request in-process and
  /// resolves with its JSON response. Blocks a background queue for the whole
  /// generation (minutes on a phone), never the main thread.
  @objc public func generate(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(GenerateArgs.self)
    guard let generator = generatorClass else {
      invoke.reject("This build has no on-device model")
      return
    }
    DispatchQueue.global(qos: .userInitiated).async {
      let reply = generator.perform(NSSelectorFromString("generate:id:"), with: args.request, with: args.id)?
        .takeUnretainedValue() as? String
      if let reply = reply {
        invoke.resolve(["response": reply])
      } else {
        invoke.reject("The on-device model returned nothing")
      }
    }
  }

  /// Stops a running `generate` at its next token.
  @objc public func cancelGenerate(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CancelGenerateArgs.self)
    _ = generatorClass?.perform(NSSelectorFromString("cancel:"), with: args.id)
    invoke.resolve([:])
  }

  // MARK: Data Protection

  /// Sets `completeUntilFirstUserAuthentication` on everything under `paths` that has another
  /// class, then reads each item's class back. Idempotent; never throws. That class (not
  /// `complete`) is deliberate: a recording must keep writing while the phone is locked.
  /// Resolves with `total`, `changed`, `failed` (could not set) and `mismatched` (the class read
  /// back is not the one asked for, e.g. on a Simulator, which has no Data Protection).
  @objc public func protectData(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ProtectDataArgs.self)
    DispatchQueue.global(qos: .utility).async {
      let wanted = FileProtectionType.completeUntilFirstUserAuthentication
      let fm = FileManager.default
      var total = 0, changed = 0, failed = 0, mismatched = 0

      func protect(_ url: URL) {
        total += 1
        let current = (try? fm.attributesOfItem(atPath: url.path))?[.protectionKey] as? FileProtectionType
        if current != wanted {
          do {
            try fm.setAttributes([.protectionKey: wanted], ofItemAtPath: url.path)
            changed += 1
          } catch {
            failed += 1
            return
          }
          let after = (try? fm.attributesOfItem(atPath: url.path))?[.protectionKey] as? FileProtectionType
          if after != wanted { mismatched += 1 }
        }
      }

      for path in args.paths {
        let root = URL(fileURLWithPath: path)
        guard fm.fileExists(atPath: root.path) else { continue }
        protect(root)
        guard let walker = fm.enumerator(at: root, includingPropertiesForKeys: nil, options: []) else { continue }
        for case let url as URL in walker {
          if args.skip.contains(url.lastPathComponent) {
            walker.skipDescendants()
            continue
          }
          protect(url)
        }
      }
      invoke.resolve(["total": total, "changed": changed, "failed": failed, "mismatched": mismatched])
    }
  }

  /// Whether the device has a passcode. `canEvaluatePolicy(.deviceOwnerAuthentication)` is true
  /// when a passcode is set (Face ID / Touch ID cannot be enrolled without one) and fails with
  /// `.passcodeNotSet` when none is. Any other failure is "unknown" (`passcodeSet` omitted).
  @objc public func passcodeStatus(_ invoke: Invoke) {
    var error: NSError?
    let context = LAContext()
    if context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) {
      invoke.resolve(["passcodeSet": true])
    } else if let code = error?.code, code == LAError.passcodeNotSet.rawValue {
      invoke.resolve(["passcodeSet": false])
    } else {
      invoke.resolve([:])
    }
  }

  // MARK: Audio session

  /// After an interruption iOS leaves the session inactive; it has to be
  /// reactivated before capture can resume.
  @objc public func reactivateAudioSession(_ invoke: Invoke) {
    do {
      try AVAudioSession.sharedInstance().setActive(true)
      invoke.resolve([:])
    } catch {
      invoke.reject(error.localizedDescription)
    }
  }
}

@_cdecl("init_plugin_recording_session")
func initPlugin() -> Plugin {
  return RecordingSessionPlugin()
}
