import SwiftUI

/// Settings > Models (design handoff v2, 4b): what the models take on this phone and how much room is left, a
/// "Download on Wi-Fi only" switch, and the Transcriber and Writer lists. Each row has a radio, a name, a RECOMMENDED tag
/// (the core's pick for this device's RAM), a size and where it stands, and one action pill: In use, Use, Get, Pause or
/// Resume. A model this device's RAM is below the recommendation tier for is dimmed and says why. A download that was
/// stopped keeps what it had and continues from there; off Wi-Fi it waits, and "Download now" lets it use mobile data.
/// People whose write-ups are Cloud only are told no model is needed, and nothing downloads until they press
/// "Download for offline use". The rules are `ModelDownloadRules`; the transfers are `BackgroundModelDownloader`.
struct ModelsPage: View {
    /// One model in either list.
    struct Item: Identifiable {
        enum Kind { case writer, speech, hviske }
        enum State { case available, missing, downloading(Int), unfinished, failed(String) }
        let kind: Kind
        let provider: String
        let name: String
        let title: String
        let blurb: String?
        let sizeMb: Int
        var state: State
        var inUse: Bool
        var recommended: Bool
        /// The least RAM (MiB) the recommendation offers it on; nil: any device.
        var minRamMib: UInt64?
        var id: String { "\(provider):\(name)" }
    }

    @ObservedObject private var model = SettingsModel.shared
    @StateObject private var hviskeDownload = HviskeDownloadModel()
    @State private var writers: [Item] = []
    @State private var speech: [Item] = []
    @State private var working: Set<String> = []
    @State private var failure: String?
    @State private var wifiOnly = true
    @State private var cloudOnly = false
    @State private var used: (transcriber: UInt64, writer: UInt64) = (0, 0)
    @State private var free: UInt64 = 0
    /// Bumped when the downloader's transfers change, so the rows read them again.
    @State private var transfersTick = 0
    private let downloader = BackgroundModelDownloader.shared

    private var deviceMib: UInt64 { OnboardingModel.deviceRamMib }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            storageHeader
            if cloudOnly { cloudOnlyLead }
            SettingsCard(bottom: 8) {
                SwitchRow(title: "Download on Wi-Fi only",
                          description: "Off, only a file under \(ModelDownloadRules.formatBytes(ModelDownloadRules.cellularMaxBytesWithoutAsk)) may use mobile data. A larger one waits until you tap Download now.",
                          isOn: Binding(get: { wifiOnly }, set: { setWifiOnly($0) }))
            }
            if let message = noSpaceMessage { noSpaceCard(message) }
            SettingsIntro(text: "A download goes on if you lock the phone or leave the app. Larger models read better and need more memory.")
            SettingsCard(title: "Transcriber", description: "Turns speech into text. Danish meetings use hviske when it is on this \(SettingsCopy.deviceWord); other languages use Whisper.") {
                ForEach(speech) { row($0) }
            }
            SettingsCard(title: "Writer", description: "Writes the outcome and answers Ask. On this \(SettingsCopy.deviceWord), the smaller ones are the safe choice.") {
                ForEach(writers) { row($0) }
            }
            if let failure, noSpaceMessage == nil {
                Text(failure).font(Theme.body(14)).foregroundStyle(Theme.pink).padding(.top, 4)
            }
            if let message = hviskeDownload.message {
                Text(message).font(Theme.body(14)).foregroundStyle(Theme.pink).padding(.top, 4)
            }
        }
        .task { await refresh() }
        .task { await poll() }
        .task { await hviskeDownload.listen() }
        .onReceive(NotificationCenter.default.publisher(for: BackgroundModelDownloader.transfersChanged)) { _ in
            transfersTick += 1
        }
    }

    // MARK: Top of the page

    /// "On this iPhone" and "1.8 GB · 38 GB FREE", the bar between them: the transcriber in cyan, the Writer in pink.
    private var storageHeader: some View {
        let shares = ModelDownloadRules.storageShares(transcriber: used.transcriber, writer: used.writer, free: free)
        let usedTotal = used.transcriber + used.writer
        let line = "\(SettingsValues.storageValue(bytes: usedTotal)) \u{00B7} \(ModelDownloadRules.formatBytes(free)) free"
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text("On this \(SettingsCopy.deviceName)").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.foreground)
                Spacer(minLength: 8)
                Text(line.uppercased()).font(Theme.mono(12)).foregroundStyle(Theme.dim)
            }
            GeometryReader { proxy in
                HStack(spacing: 2) {
                    if shares.transcriber > 0 { Capsule().fill(Theme.cyan).frame(width: proxy.size.width * shares.transcriber) }
                    if shares.writer > 0 { Capsule().fill(Theme.pink).frame(width: proxy.size.width * shares.writer) }
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Capsule().fill(Theme.track))
                .clipShape(Capsule())
            }
            .frame(height: 8)
            .accessibilityElement()
            .accessibilityLabel("Storage used by models")
            .accessibilityValue("Transcriber \(SettingsValues.storageValue(bytes: used.transcriber)), Writer \(SettingsValues.storageValue(bytes: used.writer)), \(ModelDownloadRules.formatBytes(free)) free")
            HStack(spacing: 16) {
                legend("Transcriber", Theme.cyan)
                legend("Writer", Theme.pink)
            }
            .accessibilityHidden(true)
        }
        .padding(.bottom, 16)
    }

    private func legend(_ title: String, _ color: Color) -> some View {
        HStack(spacing: 5) {
            Circle().fill(color).frame(width: 7, height: 7)
            Text(title.uppercased()).font(Theme.mono(12)).foregroundStyle(Theme.dim)
        }
    }

    /// Cloud only: no model is needed. Pressing the button is the only thing that downloads.
    private var cloudOnlyLead: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("No models needed \u{00B7} written up in Skjald Cloud")
                .font(Theme.body(17, weight: .bold)).foregroundStyle(Theme.foreground)
            Text("Download them for offline use and this \(SettingsCopy.deviceWord) can also write up meetings with no connection. Nothing downloads until you press the button.")
                .font(Theme.body(14)).lineSpacing(3).foregroundStyle(Theme.lede).padding(.top, 6)
                .fixedSize(horizontal: false, vertical: true)
            RowButton(title: "Download for offline use", disabled: !working.isEmpty) { downloadForOfflineUse() }
                .padding(.top, 12)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(16)
        .settingsGlass(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .padding(.bottom, 16)
        .accessibilityElement(children: .contain)
    }

    /// The failure of a download that did not start because the disk is too full, in one line with the way out.
    private var noSpaceMessage: String? {
        guard let failure, let range = failure.range(of: ModelDownloadRules.noSpacePrefix) else { return nil }
        return String(failure[range.upperBound...]).trimmingCharacters(in: .whitespaces)
    }

    private func noSpaceCard(_ message: String) -> some View {
        HStack(spacing: 12) {
            Text("Not enough room. \(message).").font(Theme.body(14)).foregroundStyle(Theme.pink)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            RowButton(title: "Open Settings") {
                if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
            }
        }
        .padding(.bottom, 16)
        .accessibilityElement(children: .contain)
    }

    // MARK: Rows

    @ViewBuilder
    private func row(_ m: Item) -> some View {
        let _ = transfersTick
        let transfer = downloader.transfer(matching: m.name)
        let reason = ModelDownloadRules.wontRunReason(minMib: m.minRamMib, deviceMib: deviceMib, deviceName: SettingsCopy.deviceName)
        let busy = working.contains(m.id) || (m.kind == .hviske && hviskeDownload.downloading)
        let dimmed = reason != nil && !m.inUse && !isOnPhone(m)
        HStack(alignment: .center, spacing: 12) {
            Button { if canUse(m) && !m.inUse { act(m.id) { try await use(m) } } } label: {
                RadioDot(on: m.inUse)
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(!canUse(m) || busy)
            .accessibilityLabel("Use \(m.title)")
            .accessibilityAddTraits(m.inUse ? .isSelected : [])
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(m.title).font(Theme.body(15.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                    if m.recommended { Text("RECOMMENDED").font(Theme.mono(11)).tracking(0.7).foregroundStyle(Theme.cyan) }
                    if m.kind == .hviske { Text("DANSK").font(Theme.mono(11)).tracking(0.7).foregroundStyle(Theme.cyan) }
                }
                Text(detail(m, transfer: transfer, reason: reason)).font(Theme.body(13)).foregroundStyle(Theme.dim)
                    .fixedSize(horizontal: false, vertical: true)
                if case .downloading(let percent) = m.state, transfer?.state != .waitingForWiFi {
                    progressBar(percent)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            actions(m, transfer: transfer, reason: reason, busy: busy)
        }
        .padding(.vertical, 8)
        .frame(minHeight: 44)
        .opacity(dimmed ? 0.45 : 1)
        .accessibilityElement(children: .contain)
    }

    private func progressBar(_ percent: Int) -> some View {
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(Theme.track)
                Capsule().fill(Theme.foreground).frame(width: proxy.size.width * CGFloat(max(0, min(100, percent))) / 100)
            }
        }
        .frame(height: 4)
        .padding(.top, 4)
        .accessibilityElement()
        .accessibilityLabel("Download progress")
        .accessibilityValue("\(percent) percent")
    }

    private func isOnPhone(_ m: Item) -> Bool {
        if case .available = m.state { return true }
        return false
    }

    private func canUse(_ m: Item) -> Bool { isOnPhone(m) }

    /// The line under the name: size and state, the reason it will not run, or how far a download has come.
    private func detail(_ m: Item, transfer: BackgroundModelDownloader.Transfer?, reason: String?) -> String {
        let size = size(m.sizeMb)
        switch m.state {
        case .available:
            return [size, m.inUse ? "in use" : "on this \(SettingsCopy.deviceWord)", m.blurb].compactMap { $0 }.joined(separator: " \u{00B7} ")
        case .downloading(let percent):
            if transfer?.state == .waitingForWiFi { return "\(size) \u{00B7} Waiting for Wi-Fi" }
            let total = UInt64(m.sizeMb) << 20
            return "\(size) \u{00B7} \(ModelDownloadRules.progressLabel(done: total * UInt64(percent) / 100, total: total))"
        case .unfinished:
            return "\(size) \u{00B7} unfinished download"
        case .failed(let message):
            return message
        case .missing:
            if let reason { return reason }
            if let transfer, transfer.state == .paused {
                return "\(size) \u{00B7} paused \u{00B7} \(ModelDownloadRules.progressLabel(done: transfer.received, total: UInt64(m.sizeMb) << 20))"
            }
            return [size, m.blurb].compactMap { $0 }.joined(separator: " \u{00B7} ")
        }
    }

    @ViewBuilder
    private func actions(_ m: Item, transfer: BackgroundModelDownloader.Transfer?, reason: String?, busy: Bool) -> some View {
        switch m.state {
        case .available:
            if m.inUse {
                Text("In use").font(Theme.body(13, weight: .semibold)).foregroundStyle(Theme.dim)
                    .padding(.horizontal, 15).padding(.vertical, 8)
            } else {
                HStack(spacing: 8) {
                    RowButton(title: "Use", disabled: busy) { act(m.id) { try await use(m) } }
                        .accessibilityLabel("Use \(m.title)")
                    RowButton(title: "Remove", destructive: true, disabled: busy) { act(m.id) { try await remove(m) } }
                        .accessibilityLabel("Remove \(m.title)")
                }
            }
        case .downloading:
            if transfer?.state == .waitingForWiFi {
                RowButton(title: "Download now \u{00B7} \(size(m.sizeMb))") { downloader.allowCellular() }
                    .accessibilityLabel("Download \(m.title) now, \(size(m.sizeMb)), using mobile data")
            }
            RowButton(title: "Pause") { Task { await pause(m) } }
                .accessibilityLabel("Pause download of \(m.title)")
        case .unfinished:
            RowButton(title: "Resume", disabled: busy) { act(m.id) { try await resume(m) } }
                .accessibilityLabel("Resume download of \(m.title)")
        case .failed:
            RowButton(title: "Try again", disabled: busy) { act(m.id) { try await resume(m) } }
                .accessibilityLabel("Try downloading \(m.title) again")
        case .missing:
            if let transfer, transfer.state == .paused {
                HStack(spacing: 8) {
                    RowButton(title: "Resume", disabled: busy) { act(m.id) { try await resume(m) } }
                        .accessibilityLabel("Resume download of \(m.title)")
                    RowButton(title: "Remove", destructive: true, disabled: busy) { downloader.discardPaused(key: transfer.key); Task { await refresh() } }
                        .accessibilityLabel("Remove the partial download of \(m.title)")
                }
            } else {
                RowButton(title: "Get", disabled: busy || reason != nil) { act(m.id) { try await download(m) } }
                    .accessibilityLabel(reason.map { "Get \(m.title), unavailable. \($0)" } ?? "Get \(m.title)")
            }
        }
    }

    private func size(_ mb: Int) -> String { mb >= 1000 ? String(format: "%.1f GB", Double(mb) / 1000) : "\(mb) MB" }

    // MARK: Actions

    private func setWifiOnly(_ on: Bool) {
        wifiOnly = on
        downloader.wifiOnly = on
        Task {
            do { try await model.core().setModelsWifiOnly(on: on) }
            catch {
                wifiOnly = !on
                downloader.wifiOnly = !on
                model.show("Could not change the setting: \(model.message(error))")
            }
        }
    }

    private func use(_ m: Item) async throws {
        let core = try await model.core()
        switch m.kind {
        case .writer: try await core.builtinChooseModel(name: m.name)
        case .speech, .hviske: try await core.enginesChoose(provider: m.provider, model: m.name)
        }
    }

    /// Stops a running download. What had arrived is kept, and the row offers Resume.
    private func pause(_ m: Item) async {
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
        if let transfer = downloader.transfer(matching: m.name) { downloader.discardPaused(key: transfer.key) }
    }

    private func download(_ m: Item) async throws {
        let core = try await model.core()
        switch m.kind {
        case .writer: try await core.downloadBuiltinModel(name: m.name)
        case .speech: try await core.downloadSpeechModel(provider: m.provider, name: m.name)
        case .hviske: await hviskeDownload.start(core: core) { await refresh() }
        }
    }

    /// Continues a download that stopped: the core deletes a corrupt copy and the downloader continues from the data it
    /// kept, or starts over if the server will not continue. Never "remove, then download again".
    private func resume(_ m: Item) async throws {
        let core = try await model.core()
        switch m.kind {
        case .speech: try await core.retrySpeechModelDownload(provider: m.provider, name: m.name)
        case .writer, .hviske: try await download(m)
        }
    }

    /// "Download for offline use": the speech model and the Writer this device is recommended, one after the other.
    private func downloadForOfflineUse() {
        let recommendation = recommendedModelsForLanguage(ramMib: deviceMib, language: OnboardingModel.phoneLanguage)
        let speechPick = speech.first { $0.name == recommendation.transcriptModel }
        let writerPick = writers.first { $0.name == recommendation.summaryModel }
        act("offline") {
            for pick in [speechPick, writerPick].compactMap({ $0 }) {
                if case .available = pick.state { continue }
                try await resume(pick)
            }
        }
    }

    /// Runs an action without blocking the page. The phone may lock meanwhile: the download is the system's.
    private func act(_ key: String, _ work: @escaping () async throws -> Void) {
        working.insert(key); failure = nil
        Task {
            do { try await work() } catch {
                // A download the person stopped is not a failure.
                let text = String(describing: error)
                if !text.contains("CANCELLED") { failure = text }
            }
            working.remove(key)
            await refresh()
        }
    }

    // MARK: Loading

    /// The speech models offered for download on a phone.
    private static let offered: Set<String> = ["small-q5_1", "large-v3-turbo-q5_0", "parakeet-tdt-0.6b-v3-int8"]

    private static func title(provider: String, name: String, fallback: String) -> String {
        switch name {
        case "small-q5_1": return "Whisper, small"
        case "large-v3-turbo-q5_0": return "Whisper, large"
        default: return provider == "parakeet" ? "Parakeet" : "Whisper \(fallback)"
        }
    }

    private static func blurb(provider: String, name: String, deviceMib: UInt64) -> String? {
        switch name {
        case "small-q5_1": return "faster, less accurate"
        case "large-v3-turbo-q5_0":
            // Not the default below a "6 GB" phone: it is a person's own call there, so say what it costs.
            return largeSpeechNeedsWarning(ramMib: deviceMib)
                ? "many languages \u{00B7} uses a lot of memory, the app may stop during a long meeting"
                : "many languages"
        default: return provider == "parakeet" ? "fast, English and European languages" : nil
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
        let hviskeOn = await core.enginesHviskeForDanish()
        let hviskeInstalled = core.enginesCapabilities().hviske && core.enginesHviskeStatus().installed
        // With hviske on the phone, Whisper reads everything that is not Danish: recommend the model for that too, sized for this
        // phone's memory (the same rule as for an English phone).
        let otherLanguages = recommendedModelsForLanguage(ramMib: deviceMib, language: "en")
        let recommendation = recommendedModelsForLanguage(ramMib: deviceMib, language: OnboardingModel.phoneLanguage)
        wifiOnly = core.modelsWifiOnly()
        downloader.wifiOnly = wifiOnly
        cloudOnly = await core.cloudProcessOn().chosen == "cloud_only"

        let writerRecords = (try? await core.builtinModels()) ?? []
        writers = writerRecords.map {
            Item(kind: .writer, provider: $0.provider, name: $0.name, title: SettingsValues.writerName(displayName: $0.displayName) ?? $0.displayName,
                 blurb: nil, sizeMb: Int($0.sizeMb), state: Self.state($0.state), inUse: $0.name == chosenWriter,
                 recommended: $0.name == recommendation.summaryModel,
                 minRamMib: modelMinRamMib(provider: "builtin-ai", name: $0.name))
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
            let forOthers = hviskeInstalled && r.provider == otherLanguages.transcriptProvider && r.name == otherLanguages.transcriptModel
            out.append(Item(kind: .speech, provider: r.provider, name: r.name,
                            title: Self.title(provider: r.provider, name: r.name, fallback: r.displayName),
                            blurb: forOthers ? "for the other languages" : Self.blurb(provider: r.provider, name: r.name, deviceMib: deviceMib), sizeMb: Int(r.sizeMb), state: state, inUse: inUse,
                            recommended: forOthers || (r.provider == recommendation.transcriptProvider && r.name == recommendation.transcriptModel),
                            minRamMib: modelMinRamMib(provider: r.provider, name: r.name)))
        }
        if core.enginesCapabilities().hviske {
            let h = core.enginesHviskeStatus()
            let state: Item.State = hviskeDownload.downloading ? .downloading(hviskeDownload.percent) : (h.installed ? .available : .missing)
            out.append(Item(kind: .hviske, provider: "hviske", name: h.model, title: "Hviske", blurb: "reads Danish meetings, and better", sizeMb: 740,
                            state: state, inUse: hviskeOn && h.installed, recommended: false, minRamMib: nil))
        }
        // The one in use first, then what is on the phone, then the rest.
        func rank(_ i: Item) -> Int {
            if i.inUse { return 0 }
            switch i.state { case .available: return 1; case .downloading, .unfinished, .failed: return 2; case .missing: return 3 }
        }
        speech = out.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }.map(\.element)

        let root = URL(fileURLWithPath: core.modelsDirectory())
        used = await Task.detached { ModelsDisk.split(modelsDirectory: root) }.value
        free = ModelsDisk.freeBytes(near: root.deletingLastPathComponent())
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
