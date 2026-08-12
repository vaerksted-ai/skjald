import UIKit
import SwiftUI

// iOS Dictation Phase 2 - see /Users/magnus/.claude/plans/snoopy-hatching-stroustrup.md.
// A custom keyboard's mic button cannot record audio itself (a hard Apple sandbox restriction
// for ALL custom keyboards - confirmed via Apple's own App Extension Programming Guide and
// current developer-forum reports, not something Full Access unlocks). So this keyboard:
//   1. On mic tap, opens the containing app via a SwiftUI `Link` (NOT `extensionContext.open`,
//      which is Today-Widget-only and returns false from a keyboard - confirmed on-device; NOT
//      the classic responder-chain `openURL:` walk either, which iOS 18 broke outright - UIKit
//      now intercepts it with "BUG IN CLIENT OF UIKIT" and force-returns false, confirmed via
//      current developer reports including KeyboardKit, a shipping commercial keyboard SDK,
//      documenting this exact break and adopting this exact fix). `Link`'s underlying
//      `openURL` action routes through a system path extensions are still permitted to use even
//      though the manual UIApplication-reaching methods are not.
//   2. The app does the actual recording/transcription using the full, non-memory-constrained
//      DictationSession pipeline and writes the result to UIPasteboard.general (see
//      QuickDictationIntent.swift's identical clipboard-write step, and the app-side
//      skjalddictation://quick-dictation deep link handler / /quick-dictation route).
//   3. On becoming visible again (including on return from that app-switch, via iOS's automatic
//      "Back to [App]" banner), checks the pasteboard for a transcript that wasn't there before
//      and offers to insert it.
// No QWERTY row - dictation keyboards don't implement one (matches how Wispr Flow's own
// keyboard works); the mandatory "next keyboard" globe button is the only other affordance.
class KeyboardViewController: UIInputViewController {
    private let statusLabel = UILabel()
    private var dictateHostingController: UIHostingController<AnyView>!
    private let insertButton = UIButton(type: .system)

    /// The pasteboard value already offered/inserted, so re-appearing for an unrelated reason
    /// (e.g. just switching fields) doesn't re-offer or re-insert stale text.
    private var lastHandledTranscript: String?

    override func viewDidLoad() {
        super.viewDidLoad()

        view.heightAnchor.constraint(equalToConstant: 160).isActive = true

        statusLabel.numberOfLines = 0
        statusLabel.font = .systemFont(ofSize: 13)
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        let dictateLink = Link(destination: URL(string: "skjalddictation://quick-dictation")!) {
            Text("\u{1F3A4} Dictate")
        }
        let hosting = UIHostingController(rootView: AnyView(dictateLink))
        hosting.view.backgroundColor = .clear
        addChild(hosting)
        hosting.view.translatesAutoresizingMaskIntoConstraints = false
        dictateHostingController = hosting

        insertButton.setTitle("Insert dictated text", for: .normal)
        insertButton.addTarget(self, action: #selector(insertTapped), for: .touchUpInside)
        insertButton.isHidden = true
        insertButton.translatesAutoresizingMaskIntoConstraints = false

        let nextKeyboardButton = UIButton(type: .system)
        nextKeyboardButton.setTitle("\u{1F310}", for: .normal)
        nextKeyboardButton.addTarget(self, action: #selector(handleInputModeList(from:with:)), for: .allTouchEvents)
        nextKeyboardButton.translatesAutoresizingMaskIntoConstraints = false

        view.addSubview(statusLabel)
        view.addSubview(hosting.view)
        view.addSubview(insertButton)
        view.addSubview(nextKeyboardButton)
        hosting.didMove(toParent: self)

        NSLayoutConstraint.activate([
            nextKeyboardButton.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 8),
            nextKeyboardButton.topAnchor.constraint(equalTo: view.topAnchor, constant: 8),

            hosting.view.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -8),
            hosting.view.topAnchor.constraint(equalTo: view.topAnchor, constant: 8),

            insertButton.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -8),
            insertButton.topAnchor.constraint(equalTo: hosting.view.bottomAnchor, constant: 8),

            statusLabel.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 8),
            statusLabel.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -8),
            statusLabel.topAnchor.constraint(equalTo: insertButton.bottomAnchor, constant: 8),
            statusLabel.bottomAnchor.constraint(lessThanOrEqualTo: view.bottomAnchor, constant: -8),
        ])
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        refreshState()
    }

    private func refreshState() {
        guard hasFullAccess else {
            statusLabel.text = "Enable Full Access: Settings \u{2192} General \u{2192} Keyboard \u{2192} Keyboards \u{2192} Skjald Dictation \u{2192} Allow Full Access."
            dictateHostingController.view.isHidden = true
            insertButton.isHidden = true
            return
        }
        dictateHostingController.view.isHidden = false

        let current = UIPasteboard.general.string
        if let current, !current.isEmpty, current != lastHandledTranscript {
            statusLabel.text = "A dictated transcript is ready."
            insertButton.isHidden = false
        } else {
            statusLabel.text = "Tap Dictate, speak in Skjald, then come back here."
            insertButton.isHidden = true
        }
    }

    @objc private func insertTapped() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else { return }
        textDocumentProxy.insertText(text)
        lastHandledTranscript = text
        insertButton.isHidden = true
        statusLabel.text = "Inserted."
    }
}
