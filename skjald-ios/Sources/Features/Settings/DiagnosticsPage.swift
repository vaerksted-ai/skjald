import SwiftUI

/// Settings > Diagnostics: the app's own short log (`skjald_core::diag`). Engines loaded and freed, errors, the app's memory
/// around a heavy step. It never holds meeting text, names or audio, it stays on this phone, and it is sent only if the
/// person shares it. Made so that "it failed" can be looked into afterwards.
struct DiagnosticsPage: View {
    @State private var entries = 0
    @State private var file: URL?
    @State private var confirmingClear = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: "A short log of what the app did: engines loaded, errors and how much memory it used. It holds no meeting text, names or audio, and it stays on this phone unless you share it.")

            SettingsCard(title: "Log") {
                ValueRow(title: "Entries", value: "\(entries)")
                if let file {
                    ShareLink(item: file) {
                        SettingsRow(title: "Share the log", description: "Opens the share sheet with the log as a text file. Send it to whoever is helping you.") {
                            Image(systemName: "square.and.arrow.up")
                                .font(.system(size: 16, weight: .semibold))
                                .foregroundStyle(Theme.cyan)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                ButtonRow(title: "Clear the log", actionLabel: "Clear", destructive: true, disabled: entries == 0) {
                    confirmingClear = true
                }
            }
        }
        .task { refresh() }
        .onAppear { refresh() }
        .settingsDialog(isPresented: confirmingClear) {
            SettingsConfirmDialog(
                title: "Clear the log?",
                body_: "The entries are deleted from this phone. New ones are added from now on.",
                confirmLabel: "Clear",
                onKeep: { confirmingClear = false },
                onConfirm: {
                    diagClear()
                    confirmingClear = false
                    refresh()
                }
            )
        }
    }

    private func refresh() {
        entries = Int(diagLineCount())
        file = diagExport().map { URL(fileURLWithPath: $0) }
    }
}

/// Settings > Speakers: a voice named once is named in every meeting. It used to sit at the bottom of the Language page.
struct SpeakersPage: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: "Name a voice once and it is named in every meeting. Voice prints stay on this phone.")
            SpeakersCard()
        }
    }
}
