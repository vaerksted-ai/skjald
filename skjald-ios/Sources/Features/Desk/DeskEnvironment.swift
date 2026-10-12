import SwiftUI

/// How the shared sheets present themselves (components/ios/presentation.tsx): the iPhone shell shows
/// bottom sheets, the iPad shell centred dialogs. On iPad the system already presents `.sheet` as a
/// centred form sheet, so nothing re-draws; screens that want to differ read this.
enum DeskPresentation { case sheet, dialog }

private struct DeskLayoutKey: EnvironmentKey { static let defaultValue = false }
private struct DeskPresentationKey: EnvironmentKey { static let defaultValue = DeskPresentation.sheet }

extension EnvironmentValues {
    /// True inside the iPad split layout: Home is the sidebar, the screens are the detail pane, so
    /// screens drop their own back buttons and Home does not own a navigation stack.
    var deskLayout: Bool {
        get { self[DeskLayoutKey.self] }
        set { self[DeskLayoutKey.self] = newValue }
    }
    var deskPresentation: DeskPresentation {
        get { self[DeskPresentationKey.self] }
        set { self[DeskPresentationKey.self] = newValue }
    }
}

extension Notification.Name {
    /// Keyboard shortcuts the focused screen handles (DESK_EVENTS in deskUi.tsx).
    static let deskTagSession = Notification.Name("skjald.desk.tag")
    static let deskExportSession = Notification.Name("skjald.desk.export")
    static let deskSendDefault = Notification.Name("skjald.desk.sendDefault")
    static let deskPlayPause = Notification.Name("skjald.desk.playPause")
    static let deskMark = Notification.Name("skjald.desk.mark")
}
