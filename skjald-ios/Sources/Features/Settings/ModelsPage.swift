import SwiftUI

/// Settings > Models: the language (Writer) models and the speech (Transcriber) models, where each stands, which one is
/// in use, and a way to choose, download, cancel or remove one. A download that stopped half way (the phone went to
/// sleep) shows as unfinished and is removed and fetched again here.
struct ModelsPage: View {
    /// One model in either list.
    struct Item: Identifiable {
        enum Kind { case writer, speech, hviske }
        enum State { case available, missing, downloading(Int), unfinished, failed(String) }
        let kind: Kind
        let provider: String
        let name: String
        let title: String
        let sizeMb: Int
        var state: State
        var inUse: Bool
        var id: String { "\(provider):\(name)" }
    }

    @ObservedObject private var model = SettingsModel.shared
    @StateObject private var hviskeDownload = HviskeDownloadModel()
    @State private var writers: [Item] = []
    @State private var speech: [Item] = []
    @State private var working: Set<String> = []
    @State private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: "The models Skjald runs on this phone, and which one is used. A download goes on if you lock the phone or leave the app. Larger models read better and need more memory.")
            SettingsCard(title: "Transcriber", description: "Turns speech into text. Whisper reads many languages; hviske reads Danish only, and better.") {
                ForEach(speech) { row($0) }
            }
            SettingsCard(title: "Writer", description: "Writes the outcome and answers Ask. On this phone, the smaller ones are the safe choice.") {
                ForEach(writers) { row($0) }
            }
            if let failure {
                Text(failure).font(Theme.body(14)).foregroundStyle(Theme.pink).padding(.top, 4)
            }
            if let message = hviskeDownload.message {
                Text(message).font(Theme.body(14)).foregroundStyle(Theme.pink).padding(.top, 4)
            }
        }
        .task { await refresh() }
        .task { await poll() }
        .task { await hviskeDownload.listen() }
    }

    // MARK: Rows

    @ViewBuilder
    private func row(_ m: Item) -> some View {
        let busy = working.contains(m.id) || (m.kind == .hviske && hviskeDownload.downloading)
        switch m.state {
        case .available:
            SettingsRow(title: m.title, description: "\(size(m.sizeMb)) \u{00B7} on this phone") {
                if m.inUse {
                    RowValue(text: "In use")
                } else {
                    HStack(spacing: 8) {
                        RowButton(title: "Use", disabled: busy) { act(m.id) { try await use(m) } }
                        RowButton(title: "Remove", destructive: true, disabled: busy) { act(m.id) { try await remove(m) } }
                    }
                }
            }
        case .downloading(let percent):
            ButtonRow(title: m.title, description: "\(size(m.sizeMb)) \u{00B7} downloading, \(percent)%", actionLabel: "Cancel") {
                Task { await cancel(m) }
            }
        case .unfinished:
            ButtonRow(title: m.title, description: "\(size(m.sizeMb)) \u{00B7} unfinished download: remove it, then download again", actionLabel: "Remove", destructive: true, disabled: busy) {
                act(m.id) { try await remove(m) }
            }
        case .missing:
            ButtonRow(title: m.title, description: "\(size(m.sizeMb)) \u{00B7} not on this phone", actionLabel: "Download", disabled: busy) {
                act(m.id) { try await download(m) }
            }
        case .failed(let message):
            ButtonRow(title: m.title, description: message, actionLabel: "Try again", disabled: busy) {
                act(m.id) { try await download(m) }
            }
        }
    }

    private func size(_ mb: Int) -> String { mb >= 1000 ? String(format: "%.1f GB", Double(mb) / 1000) : "\(mb) MB" }

    // MARK: Actions

    private func use(_ m: Item) async throws {
        let core = try await model.core()
        switch m.kind {
        case .writer: try await core.builtinChooseModel(name: m.name)
        case .speech, .hviske: try await core.enginesChoose(provider: m.provider, model: m.name)
        }
    }

    /// Stops a running download (the partly downloaded file is kept, and shows as unfinished).
    private func cancel(_ m: Item) async {
        guard let core = try? await model.core() else { return }
        switch m.kind {
        case .writer: try? await core.cancelBuiltinDownload(name: m.name)
        case .hviske: hviskeDownload.cancel(core: core)
        case .speech: _ = core.cancelSpeechDownload(provider: m.provider, name: m.name)
        }
        try? await Task.sleep(nanoseconds: 500_000_000)
        await refresh()
    }

    private func remove(_ m: Item) async throws {
        let core = try await model.core()
        switch m.kind {
        case .writer: try await core.deleteBuiltinModel(name: m.name)
        case .speech: try await core.deleteSpeechModel(provider: m.provider, name: m.name)
        case .hviske: break
        }
    }

    private func download(_ m: Item) async throws {
        let core = try await model.core()
        switch m.kind {
        case .writer: try await core.downloadBuiltinModel(name: m.name)
        case .speech: try await core.downloadSpeechModel(provider: m.provider, name: m.name)
        case .hviske: await hviskeDownload.start(core: core) { await refresh() }
        }
    }

    /// Runs an action without blocking the page; the screen stays awake until it ends.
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

    // MARK: Loading

    /// The speech models offered for download on a phone.
    private static let offered: Set<String> = ["small-q5_1", "large-v3-turbo-q5_0", "parakeet-tdt-0.6b-v3-int8"]

    private static func title(provider: String, name: String, fallback: String) -> String {
        switch name {
        case "small-q5_1": return "Whisper, small (fast)"
        case "large-v3-turbo-q5_0": return "Whisper, large (better)"
        default: return provider == "parakeet" ? "Parakeet" : "Whisper \(fallback)"
        }
    }

    private static func state(_ s: ModelState) -> Item.State {
        switch s {
        case .available: return .available
        case .missing: return .missing
        case .downloading(let percent): return .downloading(Int(percent))
        case .corrupted: return .unfinished
        case .error(let message): return .failed(message)
        }
    }

    private func refresh() async {
        guard let core = try? await model.core() else { return }
        let chosenWriter = await core.builtinChosenModel()
        let saved = await core.enginesSavedChoice()

        let writerRecords = (try? await core.builtinModels()) ?? []
        writers = writerRecords.map {
            Item(kind: .writer, provider: $0.provider, name: $0.name, title: $0.displayName, sizeMb: Int($0.sizeMb),
                 state: Self.state($0.state), inUse: $0.name == chosenWriter)
        }

        var out: [Item] = []
        let whisper = (try? core.speechModels(provider: "localWhisper")) ?? []
        let parakeet = (try? core.speechModels(provider: "parakeet")) ?? []
        for r in whisper + parakeet {
            let inUse = saved?.provider == r.provider && saved?.model == r.name
            let state = Self.state(r.state)
            // A short list: one small and one better Whisper, and Parakeet. The other sizes are not offered on a phone,
            // but one that is already here (or in use, or downloading) stays so it can be used or removed.
            var present = inUse
            if case .missing = state {} else { present = true }
            guard Self.offered.contains(r.name) || present else { continue }
            out.append(Item(kind: .speech, provider: r.provider, name: r.name, title: Self.title(provider: r.provider, name: r.name, fallback: r.displayName),
                            sizeMb: Int(r.sizeMb), state: state, inUse: inUse))
        }
        if core.enginesCapabilities().hviske {
            let h = core.enginesHviskeStatus()
            let state: Item.State = hviskeDownload.downloading ? .downloading(hviskeDownload.percent) : (h.installed ? .available : .missing)
            out.append(Item(kind: .hviske, provider: "hviske", name: h.model, title: "Hviske (Danish)", sizeMb: 740,
                            state: state, inUse: saved?.provider == "hviske"))
        }
        // The one in use first, then what is on the phone, then the rest.
        func rank(_ i: Item) -> Int {
            if i.inUse { return 0 }
            switch i.state { case .available: return 1; case .downloading, .unfinished, .failed: return 2; case .missing: return 3 }
        }
        speech = out.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }.map(\.element)
    }

    /// Progress of a running download, also one that onboarding started.
    private func poll() async {
        while !Task.isCancelled {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            let running = (writers + speech).contains { if case .downloading = $0.state { return true } else { return false } }
            if !working.isEmpty || running || hviskeDownload.downloading { await refresh() }
        }
    }
}
