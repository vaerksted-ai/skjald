import AppIntents
import UIKit

// Backs the Action Button / Shortcuts "Quick Dictation to Clipboard" flow (see the plan this
// was implemented from: iOS dictation Phase 1). Calls straight into Rust via the plain-C FFI
// surface declared in bindings/dictation_ffi.h (frontend/src-tauri/src/dictation/ffi.rs) rather
// than Tauri's webview JS bridge, since this may run while the webview isn't loaded or focused.
//
// Toggle-based: the first invocation starts recording, the second stops it, transcribes, and
// copies the result to the clipboard. Apple's Action Button interaction contract for
// user-defined Shortcuts (discrete press-to-toggle vs. hold-then-release) isn't fully pinned
// down without a physical Action Button (iPhone 15 Pro+) to test against - a toggle is robust
// to either interpretation since each invocation just flips state.
@available(iOS 16.0, *)
struct QuickDictationIntent: AppIntent {
    static var title: LocalizedStringResource = "Quick Dictation to Clipboard"
    static var description = IntentDescription(
        "Starts or stops a dictation recording. Press once to start, press again to stop - the transcript is copied to your clipboard."
    )

    // Brings Skjald to the foreground while recording rather than running fully in the
    // background. There's no declared audio background mode, so foregrounding is what makes
    // microphone capture reliable; a background/Live-Activity-only experience (closer to what
    // Wispr Flow does) is deferred future work, not part of this phase.
    static var openAppWhenRun: Bool = true

    // Every path returns `.result(dialog:)` rather than a bare `.result()` - Shortcuts (as a
    // small "Skjald: ..." result banner) and Siri (spoken aloud) both surface that dialog text
    // as soon as the intent finishes, which is the only feedback available for a background/
    // foregrounding intent that doesn't own any UI of its own. The haptic is a second,
    // surface-independent signal for the moment recording actually starts/stops, since the
    // dialog for "stop" only appears after transcription finishes (which can take a beat).
    func perform() async throws -> some IntentResult & ProvidesDialog {
        if skjald_quick_dictation_is_active() {
            var ok = false
            // skjald_quick_dictation_stop always returns an owned, non-NULL string (transcript
            // or error message) - only NULL if the FFI call itself couldn't run at all, which
            // in practice means an unrecoverable startup problem.
            guard let cString = withUnsafeMutablePointer(to: &ok, { skjald_quick_dictation_stop($0) }) else {
                await MainActor.run {
                    UINotificationFeedbackGenerator().notificationOccurred(.error)
                }
                return .result(dialog: "Dictation failed: no result from the native layer.")
            }
            let message = String(cString: cString)
            skjald_free_string(cString)

            guard ok else {
                await MainActor.run {
                    UINotificationFeedbackGenerator().notificationOccurred(.error)
                }
                return .result(dialog: "Dictation failed: \(message)")
            }
            await MainActor.run {
                UIPasteboard.general.string = message
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            }
            if message.isEmpty {
                return .result(dialog: "No speech detected.")
            }
            return .result(dialog: "Copied \(message.count) characters to your clipboard.")
        }

        // NULL means success here; a non-NULL return is an owned error message.
        if let cString = skjald_quick_dictation_start() {
            let message = String(cString: cString)
            skjald_free_string(cString)
            await MainActor.run {
                UINotificationFeedbackGenerator().notificationOccurred(.error)
            }
            return .result(dialog: "Failed to start dictation: \(message)")
        }
        await MainActor.run {
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        }
        return .result(dialog: "Listening… run this shortcut again to stop and copy the transcript.")
    }
}

@available(iOS 16.0, *)
struct SkjaldShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: QuickDictationIntent(),
            phrases: ["Quick dictation with \(.applicationName)"],
            shortTitle: "Quick Dictation",
            systemImageName: "mic.fill"
        )
    }
}
