import SwiftUI

/// What Settings > Meetings needs to connect and disconnect Google and Outlook: which provider is
/// working, and which one is being asked "Disconnect?". Port of `CalendarRow` in
/// `frontend/src/components/CalendarSettings.tsx`.
@MainActor
final class CalendarProvidersModel: ObservableObject {
    @Published private(set) var working: CalendarProviderKind?
    /// The provider whose "Disconnect?" dialog is up.
    @Published var confirming: CalendarProviderKind?

    private let accounts = CalendarAccounts.shared
    private let settings = SettingsModel.shared

    func load() async { await accounts.reload() }

    func connect(_ provider: CalendarProviderKind) async {
        working = provider
        defer { working = nil }
        do {
            let email = try await accounts.connect(provider)
            settings.show("Connected as \(email)")
        } catch is CalendarWebAuth.Cancelled {
            // The person closed the sheet: nothing to report.
        } catch {
            // The core's own words are shown on purpose: on a device they are the only place to see why.
            settings.show("Failed to connect \(provider.label): \(settings.message(error))")
        }
    }

    func disconnect(_ provider: CalendarProviderKind) async {
        working = provider
        defer { working = nil }
        do {
            try await accounts.disconnect(provider)
            settings.show("\(provider.label) disconnected")
        } catch {
            settings.show("Failed to disconnect \(provider.label): \(settings.message(error))")
        }
    }
}

/// One of the Google / Outlook rows: "Connected as ..." with Disconnect, or "Not connected" with Connect.
struct CalendarProviderRow: View {
    let provider: CalendarProviderKind
    @ObservedObject var model: CalendarProvidersModel
    @ObservedObject private var accounts = CalendarAccounts.shared

    private var connection: CalendarConnection? { accounts.connection(provider) }
    private var working: Bool { model.working == provider }

    var body: some View {
        ButtonRow(
            title: provider.label,
            description: !accounts.loaded ? "Loading…" : connection.map { "Connected as \($0.email)" } ?? "Not connected",
            actionLabel: working ? "Working…" : connection != nil ? "Disconnect" : "Connect",
            disabled: !accounts.loaded || model.working != nil
        ) {
            if connection != nil { model.confirming = provider } else { Task { await model.connect(provider) } }
        }
    }
}

extension View {
    /// The "Disconnect {provider}?" question (web `ConfirmDialog`), over a view that fills the screen.
    func calendarDisconnectDialog(_ model: CalendarProvidersModel) -> some View {
        settingsDialog(isPresented: model.confirming != nil) {
            if let provider = model.confirming {
                SettingsConfirmDialog(
                    title: "Disconnect \(provider.label)?",
                    body_: "This removes the stored connection. Upcoming meetings from it stop appearing on Home.",
                    confirmLabel: "Disconnect",
                    onKeep: { model.confirming = nil }
                ) {
                    model.confirming = nil
                    Task { await model.disconnect(provider) }
                }
            }
        }
    }
}
