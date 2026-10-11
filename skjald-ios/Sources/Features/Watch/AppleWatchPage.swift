import SwiftUI

/// Settings > Devices > Apple Watch (components/settings/pages/AppleWatchPage.tsx): Status, Meeting
/// reminders, Upload from the watch, Action button. Listed only while a watch is paired
/// (`WatchRules.Status.visible`).
///
/// - Status: paired / installed / in range, and how many recordings wait (the watch records and
///   queues; it never transcribes).
/// - Meeting reminders: "Show on Apple Watch". The phone still decides whether a reminder exists.
/// - Upload from the watch: with write-ups in Skjald Cloud, a watch with Wi-Fi or cellular uploads without
///   the phone. While write-ups are on this phone, a note says the switch waits for that.
/// - Action button: Apple Watch Ultra. Assigned on the watch, so this row only says what to pick.
struct AppleWatchPage: View {
    @ObservedObject private var model = SettingsModel.shared
    @ObservedObject private var watch = WatchState.shared
    @State private var settings: WatchSettingsRecord?
    /// Where write-ups happen (Settings > Skjald Cloud); the note under "Upload from the watch" follows it.
    @State private var processOn: CloudProcessOn?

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
                    description: "With write-ups in Skjald Cloud, Wi-Fi or cellular uploads without the phone.",
                    isOn: binding(\.uploadFromWatch, fallback: false), disabled: settings == nil)
                ValueRow(title: "Action button", description: "Starts recording from any screen.", value: "Skjald")
            }
            if let note = WatchRules.uploadNote(uploadFromWatch: settings?.uploadFromWatch == true, processOn: processOn?.effective) {
                SettingsNote(text: note)
            }
            SettingsNote(text: WatchRules.footer)
        }
        .task {
            watch.status = WatchConnection.shared.status()
            if let core = try? await model.core() {
                settings = await core.watchSettings()
                processOn = await core.cloudProcessOn()
            }
            // In range, the queue and the Cloud setting (changed on another page, or on the iPad beside this one)
            // change while the page is open.
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 5_000_000_000)
                watch.status = WatchConnection.shared.status()
                if let core = try? await model.core() { processOn = await core.cloudProcessOn() }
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
