import GameController
import SwiftUI

/// Keyboard shortcuts for iPad with a keyboard (useDeskShortcuts in DeskShell.tsx): Cmd+R record or stop,
/// Cmd+M mark, Cmd+F search, Cmd+E export, Cmd+Return send, Cmd+T tag, Cmd+I import, Cmd+, settings,
/// Shift+Cmd+S share, Space pause or play. Zero-size hidden buttons carry `keyboardShortcut`; iOS
/// lists them in the Cmd-hold overlay. Placed inside Home (it needs HomeModel).
struct DeskShortcuts: View {
    @EnvironmentObject private var model: HomeModel
    @EnvironmentObject private var router: AppRouter

    private var currentSessionId: String? {
        if case .session(let id)? = router.path.first { return id }
        return nil
    }

    var body: some View {
        ZStack {
            key("Record or stop", "r", .command) {
                if model.recording != nil { model.onStop() } else if router.path.last != .recording { router.push(.recording) }
            }
            key("Mark", "m", .command) {
                // Marked from any screen while recording (the recording screen only shows the pin).
                let recording = RecordingModel.shared
                recording.mark(at: recording.seconds(at: Date()))
            }
            key("Search", "f", .command) { if model.search == nil { model.search = "" } }
            key("Export", "e", .command) { NotificationCenter.default.post(name: .deskExportSession, object: nil) }
            key("Send", .return, .command) { NotificationCenter.default.post(name: .deskSendDefault, object: nil) }
            key("Tag", "t", .command) { NotificationCenter.default.post(name: .deskTagSession, object: nil) }
            key("Import", "i", .command) { router.presentedSheet = .importAudio }
            key("Settings", ",", .command) { router.push(.settings) }
            key("Share", "s", [.command, .shift]) {
                if let id = currentSessionId { DeskSendRequest.shared.sendTo = nil; router.presentedSheet = .share(sessionId: id) }
            }
            key("Pause or play", .space, []) {
                if model.recording != nil { model.onPauseResume() }
                else { NotificationCenter.default.post(name: .deskPlayPause, object: nil) }
            }
        }
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }

    private func key(_ title: String, _ key: KeyEquivalent, _ mods: EventModifiers, _ action: @escaping () -> Void) -> some View {
        Button(title, action: action).keyboardShortcut(key, modifiers: mods)
    }
}

/// Whether a hardware keyboard is attached, so the Record pill can show "⌘R". `GCKeyboard.coalesced` is nil without one;
/// the notifications fire on connect and disconnect.
@MainActor
final class HardwareKeyboard: ObservableObject {
    static let shared = HardwareKeyboard()
    @Published private(set) var attached = GCKeyboard.coalesced != nil
    private var observers: [NSObjectProtocol] = []

    private init() {
        let center = NotificationCenter.default
        for name in [Notification.Name.GCKeyboardDidConnect, .GCKeyboardDidDisconnect] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.attached = GCKeyboard.coalesced != nil }
            })
        }
    }
}
