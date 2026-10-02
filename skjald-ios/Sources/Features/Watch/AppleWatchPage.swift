import SwiftUI

/// Settings > Devices > Apple Watch (components/settings/pages/AppleWatchPage.tsx): Status, Meeting
/// reminders, Upload from the watch, Action button. Listed only while a watch is paired
/// (`WatchRules.Status.visible`).
///
/// - Status: paired / installed / in range, and how many recordings wait (the watch records and
///   queues; it never transcribes).
/// - Meeting reminders: "Show on Apple Watch". The phone still decides whether a reminder exists.
/// - Upload from the watch: with Process on Cloud, a watch with Wi-Fi or cellular uploads without the
///   phone. Saved now, takes effect once cloud processing exists (it does not here).
/// - Action button: Apple Watch Ultra. Assigned on the watch, so this row only says what to pick.
struct AppleWatchPage: View {
    @ObservedObject private var model = SettingsModel.shared
    @ObservedObject private var watch = WatchState.shared
    @State private var settings: WatchSettingsRecord?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsCard(title: "Apple Watch") {
                ValueRow(title: "Status", description: WatchRules.statusDetail(watch.status), value: WatchRules.statusValue(watch.status))
                SwitchRow(
                    title: "Meeting reminders",
                    description: "Shows the Calendar reminder on the watch. Timing is set in Notifications.",
                    isOn: binding(\.showReminders, fallback: true), disabled: settings == nil)
                SwitchRow(
                    title: "Upload from the watch",
                    description: "With cloud processing on, Wi-Fi or cellular uploads without the phone.",
                    isOn: binding(\.uploadFromWatch, fallback: false), disabled: settings == nil)
                ValueRow(title: "Action button", description: "Starts recording from any screen.", value: "Skjald")
            }
            if settings?.uploadFromWatch == true {
                // The native app has no cloud client: processing is always on this phone.
                SettingsNote(text: "Process on is Device, so recordings go to this phone. Upload from the watch applies once Process on is Cloud.")
            }
            SettingsNote(text: "The watch only records. Transcription and the write-up happen on this phone, or in the cloud when Process on is Cloud. For the Action button, choose Skjald under Action Button in the Watch app on this phone (Apple Watch Ultra).")
        }
        .task {
            watch.status = WatchConnection.shared.status()
            if let core = try? await model.core() { settings = await core.watchSettings() }
            // In range and the queue change while the page is open.
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 5_000_000_000)
                watch.status = WatchConnection.shared.status()
            }
        }
    }

    private func binding(_ keyPath: WritableKeyPath<WatchSettingsRecord, Bool>, fallback: Bool) -> Binding<Bool> {
        Binding(get: { settings?[keyPath: keyPath] ?? fallback }, set: { value in change { $0[keyPath: keyPath] = value } })
    }

    /// Applies a change, saves it and sends it to the watch; a failure puts the page back and says so.
    private func change(_ edit: (inout WatchSettingsRecord) -> Void) {
        guard var next = settings else { return }
        let previous = next
        edit(&next)
        settings = next
        Task {
            do {
                settings = try await model.core().watchSetSettings(settings: next)
                await WatchConnection.shared.pushContext()
            } catch {
                settings = previous
                model.show("Could not change the Apple Watch setting: \(model.message(error))")
            }
        }
    }
}
