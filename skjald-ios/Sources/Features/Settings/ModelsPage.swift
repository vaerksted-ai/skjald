import SwiftUI

/// Settings > Models: the language (Writer) models and the speech (Transcriber) models on this phone, where each stands,
/// and a way to download, finish or remove one. A download that stopped half way (the phone went to sleep) shows as
/// "Unfinished" and is finished here.
struct ModelsPage: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var writers: [ModelRecord] = []
    @State private var speech: [ModelRecord] = []
    @State private var working: Set<String> = []
    @State private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: "The models Skjald runs on this phone. Keep the app open and the screen on while one downloads.")
            SettingsCard(title: "Writer", description: "Writes the outcome and answers Ask.") {
                ForEach(writers, id: \.name) { row($0) }
            }
            if !speech.isEmpty {
                SettingsCard(title: "Transcriber", description: "Turns speech into text. Only the ones on this phone are listed.") {
                    ForEach(speech, id: \.name) { row($0) }
                }
            }
            if let failure {
                Text(failure).font(Theme.body(14)).foregroundStyle(Theme.pink).padding(.top, 4)
            }
        }
        .task { await refresh() }
        .task { await poll() }
    }

    @ViewBuilder
    private func row(_ m: ModelRecord) -> some View {
        let key = "\(m.provider):\(m.name)"
        let busy = working.contains(key)
        switch m.state {
        case .available:
            ButtonRow(title: m.displayName, description: "\(m.sizeMb) MB \u{00B7} installed", actionLabel: "Remove", destructive: true, disabled: busy) {
                act(key) { try await remove(m) }
            }
        case .downloading(let percent):
            ButtonRow(title: m.displayName, description: "\(m.sizeMb) MB \u{00B7} downloading, \(percent)%", actionLabel: "Cancel") {
                Task { await cancel(m) }
            }
        case .corrupted:
            ButtonRow(title: m.displayName, description: "\(m.sizeMb) MB \u{00B7} unfinished download: remove it, then download again", actionLabel: "Remove", destructive: true, disabled: busy) {
                act(key) { try await remove(m) }
            }
        case .missing:
            ButtonRow(title: m.displayName, description: "\(m.sizeMb) MB \u{00B7} not on this phone", actionLabel: "Download", disabled: busy) {
                act(key) { try await download(m) }
            }
        case .error(let message):
            ButtonRow(title: m.displayName, description: message, actionLabel: "Try again", disabled: busy) {
                act(key) { try await download(m) }
            }
        }
    }

    /// Stops a running download (the partly downloaded file is kept, and shows as unfinished).
    private func cancel(_ m: ModelRecord) async {
        guard let core = try? await model.core() else { return }
        if m.provider == "builtin-ai" { try? await core.cancelBuiltinDownload(name: m.name) }
        else { _ = core.cancelSpeechDownload(provider: m.provider, name: m.name) }
        try? await Task.sleep(nanoseconds: 500_000_000)
        await refresh()
    }

    private func remove(_ m: ModelRecord) async throws {
        let core = try await model.core()
        if m.provider == "builtin-ai" { try await core.deleteBuiltinModel(name: m.name) }
        else { try await core.deleteSpeechModel(provider: m.provider, name: m.name) }
    }

    private func download(_ m: ModelRecord) async throws {
        let core = try await model.core()
        if m.provider == "builtin-ai" { try await core.downloadBuiltinModel(name: m.name) }
        else { try await core.downloadSpeechModel(provider: m.provider, name: m.name) }
    }

    /// Runs an action without blocking the page; a download keeps the screen awake until it ends.
    private func act(_ key: String, _ work: @escaping () async throws -> Void) {
        working.insert(key); failure = nil
        UIApplication.shared.isIdleTimerDisabled = true
        Task {
            do { try await work() } catch {
                // A download the person stopped is not a failure.
                let text = String(describing: error)
                if !text.contains("CANCELLED") { failure = text }
            }
            working.remove(key)
            if working.isEmpty { UIApplication.shared.isIdleTimerDisabled = false }
            await refresh()
        }
    }

    private func refresh() async {
        guard let core = try? await model.core() else { return }
        writers = (try? await core.builtinModels()) ?? []
        let whisper = (try? core.speechModels(provider: "localWhisper")) ?? []
        speech = whisper.filter { if case .missing = $0.state { return false } else { return true } }
    }

    /// Progress of a running download.
    private func poll() async {
        while !Task.isCancelled {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            // Also while a download that onboarding started is running: its progress is not ours to wait for.
            let downloading = (writers + speech).contains { if case .downloading = $0.state { return true } else { return false } }
            if !working.isEmpty || downloading { await refresh() }
        }
    }
}
