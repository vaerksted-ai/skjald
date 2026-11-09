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

  /// Shows a small native sheet holding the system's broadcast picker, visibly.
  ///
  /// iOS gives an app no way to start a broadcast by itself: the only entry is
  /// `RPSystemBroadcastPickerView`, a button the person has to press. The picker has no public
  /// "present" method, so the earlier version pressed an invisible one in code (a walk of Apple's
  /// view hierarchy, an App Review risk). This one shows the real picker in a sheet and the
  /// person taps it: its tap opens the system's own sheet, where they tap Start Broadcast.
  @objc public func broadcastPresentPicker(_ invoke: Invoke) {
    guard SkjaldBroadcastShared.extensionEmbedded, let bundleId = SkjaldBroadcastShared.extensionBundleId else {
      invoke.reject("Call audio is not available in this build")
      return
    }
    DispatchQueue.main.async {
      guard let host = self.manager.viewController else {
        invoke.reject("Nothing to present the broadcast picker from")
        return
      }
      // Present from the top-most controller, so a second tap while the sheet is up does nothing.
      var top = host
      while let next = top.presentedViewController { top = next }
      if top is SkjaldBroadcastPickerSheet {
        invoke.resolve([:])
        return
      }
      top.present(SkjaldBroadcastPickerSheet(extensionBundleId: bundleId), animated: true)
      invoke.resolve([:])
    }
  }
}

/// The sheet: a title, a line of plain words, and the system's own picker button, large and in
/// plain sight. The picker draws the system's broadcast glyph and opens the system sheet itself.
final class SkjaldBroadcastPickerSheet: UIViewController {
  private let extensionBundleId: String

  init(extensionBundleId: String) {
    self.extensionBundleId = extensionBundleId
    super.init(nibName: nil, bundle: nil)
    modalPresentationStyle = .pageSheet
    if let sheet = sheetPresentationController {
      sheet.detents = [.medium()]
      sheet.prefersGrabberVisible = true
    }
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .systemBackground

    let title = UILabel()
    title.text = "Skjald call audio"
    title.font = .preferredFont(forTextStyle: .title2)
    title.textAlignment = .center

    let body = UILabel()
    body.text =
      "Tap the button below, choose \u{201C}Skjald call audio\u{201D}, then Start Broadcast. "
      + "Only sound from other apps is kept. Your screen is not recorded."
    body.font = .preferredFont(forTextStyle: .body)
    body.textColor = .secondaryLabel
    body.numberOfLines = 0
    body.textAlignment = .center

    // The real system picker: visible, user-tappable, 64 pt.
    let picker = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 64, height: 64))
    picker.preferredExtension = extensionBundleId
    // The microphone is recorded by the app itself; the system sheet's own mic switch would only confuse.
    picker.showsMicrophoneButton = false
    picker.translatesAutoresizingMaskIntoConstraints = false
    NSLayoutConstraint.activate([
      picker.widthAnchor.constraint(equalToConstant: 64),
      picker.heightAnchor.constraint(equalToConstant: 64),
    ])

    let close = UIButton(type: .system)
    close.setTitle("Close", for: .normal)
    close.addAction(UIAction { [weak self] _ in self?.dismiss(animated: true) }, for: .touchUpInside)

    let stack = UIStackView(arrangedSubviews: [title, body, picker, close])
    stack.axis = .vertical
    stack.alignment = .center
    stack.spacing = 18
    stack.translatesAutoresizingMaskIntoConstraints = false
    view.addSubview(stack)
    NSLayoutConstraint.activate([
      stack.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor, constant: 12),
      stack.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor, constant: -12),
      stack.centerYAnchor.constraint(equalTo: view.centerYAnchor),
    ])

    // When the person goes to the call app (the broadcast has started) the sheet has done its job.
    NotificationCenter.default.addObserver(
      self, selector: #selector(appLeft), name: UIApplication.didEnterBackgroundNotification, object: nil)
  }

  @objc private func appLeft() { dismiss(animated: false) }
}
