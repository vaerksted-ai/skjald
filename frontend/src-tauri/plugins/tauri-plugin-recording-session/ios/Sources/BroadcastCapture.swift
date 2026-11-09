import ReplayKit
import Tauri
import UIKit

/// Other apps' audio on iOS (docs/IOS_SYSTEM_AUDIO.md): the app's half of the ReplayKit
/// broadcast. The extension itself (`SkjaldBroadcast`, gen/apple) writes the audio to a ring file
/// in the App Group container; Rust reads that file (`skjald-core/src/recording/broadcast_ring.rs`).
/// This file does the two things only UIKit can: say whether the extension is in this build, and
/// show the system's broadcast picker.
///
/// A build without the extension (the default, so a free Personal Team still signs) answers
/// `available: false` and the webview hides the control.
enum SkjaldBroadcastShared {
  /// Must equal `SampleHandler.appGroup` and the entitlement in gen/apple/project.broadcast.yml.
  static let appGroup = "group.skjald.vaerksted.ai"
  static let ringFileName = "broadcast-app-audio.ring"
  static let extensionFileName = "SkjaldBroadcast.appex"

  /// The extension's bundle id: the app's, plus `.Broadcast` (project.broadcast.yml).
  static var extensionBundleId: String? {
    Bundle.main.bundleIdentifier.map { $0 + ".Broadcast" }
  }

  /// True when the .appex is inside this app, i.e. the build was generated with SKJALD_BROADCAST=1.
  static var extensionEmbedded: Bool {
    guard let plugIns = Bundle.main.builtInPlugInsURL else { return false }
    return FileManager.default.fileExists(
      atPath: plugIns.appendingPathComponent(extensionFileName).path)
  }

  /// The shared container, or nil when the app was signed without the App Group.
  static var containerURL: URL? {
    FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroup)
  }
}

extension RecordingSessionPlugin {
  /// `{ available, ringPath? }`. Available means: the extension is embedded AND the App Group
  /// container resolves (a signing profile without the group would embed the extension but give
  /// the app no container, and the hand-off could not work).
  @objc public func broadcastInfo(_ invoke: Invoke) {
    guard SkjaldBroadcastShared.extensionEmbedded, let container = SkjaldBroadcastShared.containerURL else {
      invoke.resolve(["available": false])
      return
    }
    invoke.resolve([
      "available": true,
      "ringPath": container.appendingPathComponent(SkjaldBroadcastShared.ringFileName).path,
    ])
  }

  /// Shows the system's "Start Broadcast" sheet, preselected to Skjald's extension.
  ///
  /// iOS gives an app no way to start a broadcast by itself: the only entry is
  /// `RPSystemBroadcastPickerView`, a button the person has to press. Apple's picker has no
  /// public "present" method, so this adds one off-screen and presses its button in code; this is
  /// the widely used approach and it still ends in the system sheet where the person must tap
  /// Start Broadcast, but it is a view hierarchy walk Apple could change (App Review risk and
  /// fallback: show a visible picker view in the webview's place).
  @objc public func broadcastPresentPicker(_ invoke: Invoke) {
    guard SkjaldBroadcastShared.extensionEmbedded, let bundleId = SkjaldBroadcastShared.extensionBundleId else {
      invoke.reject("Call audio is not available in this build")
      return
    }
    DispatchQueue.main.async {
      guard let host = self.manager.viewController?.view else {
        invoke.reject("Nothing to present the broadcast picker from")
        return
      }
      let picker = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 44, height: 44))
      picker.preferredExtension = bundleId
      // The microphone is recorded by the app itself; the system sheet's own mic switch would
      // only confuse.
      picker.showsMicrophoneButton = false
      picker.alpha = 0.011
      host.addSubview(picker)
      if let button = picker.subviews.compactMap({ $0 as? UIButton }).first {
        button.sendActions(for: .allTouchEvents)
        invoke.resolve([:])
      } else {
        invoke.reject("The system broadcast picker has no button on this iOS version")
      }
      // The sheet is the system's now; the helper view can go.
      DispatchQueue.main.asyncAfter(deadline: .now() + 2) { picker.removeFromSuperview() }
    }
  }
}
