import SwiftUI
import UniformTypeIdentifiers

/// "Bring a recording." (frontend/src/components/ImportAudio/ImportAudioDialog.tsx, design handoff v5
/// and v5.1): sources, then the picked file with a title, then "Write it up". Start closes the
/// sheet; the progress row on Home carries on.
struct ImportScreen: View {
    @Environment(\.dismiss) private var systemDismiss
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var store = ImportJobStore.shared

    private enum Status { case idle, validating }

    @State private var info: ImportFileInfo?
    @State private var status: Status = .idle
    @State private var error: String?
    @State private var title = ""
    @State private var date = Date()
    @State private var tags: [String] = []
    @State private var tag: String?
    @State private var language = "auto"
    /// nil is the engine's default (the model chosen in Settings).
    @State private var model: String?
    @State private var modelOptions: [ImportModelOption] = []
    @State private var parakeet = false
    @State private var showAdvanced = false
    @State private var showPicker = false
    /// Voice Memos: the same document picker, audio only (iOS has no Voice Memos API).
    @State private var audioOnly = false
    @State private var linking = false
    @State private var linkText = ""
    @State private var started = false
    /// The meeting gate refused the import: its dialog is showing.
    @State private var blockedGate: MeetingGate?
    @State private var appeared = false
    /// Cloud is chosen and connected: the picked audio is uploaded, so the lede says so.
    @State private var sendsToCloud = false

    /// A system sheet dismisses itself; on iPad the dialog is an overlay (`deskDialog`) and only the router closes it.
    private func dismiss() {
        systemDismiss()
        if router.presentedSheet == .importAudio { router.presentedSheet = nil }
    }

    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }
    private var deviceWord: String { isPad ? "iPad" : "phone" }
    private var isText: Bool { info?.isTranscript ?? false }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if store.isRunning && started {
                    running
                } else if store.isRunning {
                    busy
                } else if let info {
                    picked(info)
                } else {
                    sources
                }
            }
            .padding(.horizontal, 28)
            .padding(.top, 14)
            .padding(.bottom, 24)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Theme.background.ignoresSafeArea())
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(Theme.Radius.sheet)
        .presentationBackground {
            ZStack {
                Rectangle().fill(.ultraThinMaterial)
                Color.dynamic(dark: 0x1E1B34, light: 0xF7F5FB, alpha: 0.8, lightAlpha: 0.82)
            }
        }
        .fileImporter(isPresented: $showPicker, allowedContentTypes: audioOnly ? [.audio] : Self.pickableTypes, allowsMultipleSelection: false) { result in
            handlePicked(result)
        }
        .onChange(of: store.isRunning) { running in
            // The import this sheet started has finished (or failed): nothing left to show.
            if !running && started { dismiss() }
        }
        .meetingGateDialog(gate: blockedGate, onViewPlans: { reason in
            MeetingAllowance.shared.openPlans(for: reason)
            router.presentedSheet = .paywall
        }, onDismiss: { blockedGate = nil })
        .task { await onOpen() }
        .onDisappear {
            // Closed without importing: the inbox copy is not needed any more.
            if !started, let path = info?.path { store.discardInboxFile(path) }
        }
    }

    // MARK: States

    /// An import is still running.
    private var busy: some View {
        VStack(alignment: .leading, spacing: 0) {
            heading("One at a time.")
            lede("An import is still running. Its progress is at the top of Home.")
            Button { dismiss() } label: {
                Text("Close")
                    .font(Theme.body(15, weight: .medium))
                    .foregroundStyle(Theme.foreground)
                    .frame(maxWidth: .infinity)
                    .frame(height: 48)
                    .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
            }
            .buttonStyle(.plain)
            .padding(.top, 24)
        }
    }

    /// The import this sheet started: the sheet stays open until it is done or sent to the background.
    private var running: some View {
        let job = store.job
        let percent = job?.percent ?? 0
        let line = percent < 34 ? "Reading the file where it sits."
            : percent < 80 ? "Danish and English, both. Writing it up."
            : "Almost there."
        return VStack(alignment: .leading, spacing: 0) {
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.12, lightAlpha: 0.10))
                    Capsule()
                        .fill(LinearGradient(
                            colors: [Color(hex: 0xFF8A5B), Color(hex: 0xFF4FA3), Color(hex: 0x7A4BFF)],
                            startPoint: .leading, endPoint: .trailing))
                        .frame(width: geo.size.width * CGFloat(percent) / 100)
                        .animation(.linear(duration: 0.6), value: percent)
                }
            }
            .frame(height: 3)
            .accessibilityElement()
            .accessibilityLabel("Import progress")
            .accessibilityValue("\(percent) percent")
            .padding(.top, 20)
            Text(line)
                .font(Theme.serif(24).italic())
                .foregroundStyle(Theme.foreground)
                .padding(.top, 24)
                .animation(.easeOut(duration: 0.3), value: line)
            Text(job?.name ?? "")
                .font(Theme.mono(12))
                .foregroundStyle(Theme.dim)
                .lineLimit(1)
                .padding(.top, 10)
            Button { dismiss() } label: {
                Text("Keep going in the background")
                    .font(Theme.body(15, weight: .medium))
                    .foregroundStyle(Theme.foreground)
                    .frame(maxWidth: .infinity)
                    .frame(height: 48)
                    .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
            }
            .buttonStyle(.plain)
            .padding(.top, 28)
        }
    }

    private var sources: some View {
        VStack(alignment: .leading, spacing: 0) {
            heading("Bring a recording.")
            lede(sendsToCloud
                 ? "It is sent to Skjald Cloud to be written up, and deleted from there once it is transcribed."
                 : "It is read here on the \(deviceWord) and never uploaded.")
            if let error {
                Text(error)
                    .font(Theme.body(14.5))
                    .foregroundStyle(Theme.pink)
                    .padding(.top, 12)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            VStack(spacing: 0) {
                sourceRow("Files", "iCloud Drive, Downloads, other apps") { audioOnly = false; showPicker = true }
                // iOS has no Voice Memos API: this is the document picker, audio files only.
                sourceRow("Voice Memos", "Recordings on this phone") { audioOnly = true; showPicker = true }
                sourceRow("Paste a link", "Dropbox, Drive, a shared file") { withAnimation(.easeOut(duration: 0.2)) { linking.toggle() } }
                if linking { linkField }
            }
            .disabled(status == .validating)
            .opacity(status == .validating ? 0.6 : 1)
            .padding(.top, 24)
            // "Or share any audio file..." shows where the OS has document types for us.
            Text("Or share any audio file to Skjald from another app.")
                .font(Theme.body(13))
                .foregroundStyle(Theme.muted)
                .padding(.top, 16)
                .padding(.top, 1)
                .overlay(alignment: .top) { Rectangle().fill(Theme.rule).frame(height: 1) }
                .padding(.top, 4)
        }
    }

    private func sourceRow(_ title: String, _ lede: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 14) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(Theme.body(16, weight: .semibold)).foregroundStyle(Theme.foreground)
                    Text(lede).font(Theme.serif(17)).foregroundStyle(Theme.muted)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Theme.dim)
                    .accessibilityHidden(true)
            }
            .padding(.vertical, 16)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
            .overlay(alignment: .top) { Rectangle().fill(Theme.rule).frame(height: 1) }
        }
        .buttonStyle(.plain)
    }

    private var linkField: some View {
        HStack(spacing: 10) {
            TextField("", text: $linkText, prompt: Text("https://...").foregroundColor(Theme.dim))
                .font(Theme.body(16))
                .foregroundStyle(Theme.foreground)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .onSubmit(fetchLink)
                .accessibilityLabel("Link to an audio file")
            Button(action: fetchLink) {
                Text("Get")
                    .font(Theme.body(15, weight: .semibold))
                    .foregroundStyle(Theme.cyan)
                    .frame(minWidth: 44, minHeight: 44)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 16)
        .frame(height: 50)
        .glass(radius: 14)
        .padding(.bottom, 12)
    }

    private func picked(_ info: ImportFileInfo) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Files")
                .font(Theme.mono(12)).textCase(.uppercase).tracking(12 * 0.12)
                .foregroundStyle(Theme.cyan)
            Text(info.filename)
                .font(Theme.body(28, weight: .bold)).tracking(-28 * 0.03)
                .foregroundStyle(Theme.foreground)
                .lineLimit(1).truncationMode(.tail)
                .padding(.top, 10)
            Text(ImportCopy.meta(seconds: info.durationSeconds, bytes: info.sizeBytes, isTranscript: info.isTranscript))
                .font(Theme.mono(12))
                .foregroundStyle(Theme.dim)
                .padding(.top, 6)

            TextField("", text: $title, prompt: Text("What was this meeting?").foregroundColor(Theme.dim))
                .font(Theme.body(16))
                .foregroundStyle(Theme.foreground)
                .accessibilityLabel("Title")
                .padding(.horizontal, 16)
                .frame(height: 50)
                .glass(radius: 14)
                .padding(.top, 26)

            HStack(spacing: 12) {
                Text("Date")
                    .font(Theme.mono(12)).textCase(.uppercase).tracking(12 * 0.12)
                    .foregroundStyle(Theme.dim)
                HStack {
                    DatePicker("Date of the meeting", selection: $date, in: ...Date(), displayedComponents: .date)
                        .labelsHidden()
                        .tint(Theme.cyan)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 44)
                .glass(radius: 14)
            }
            .padding(.top, 12)

            if !tags.isEmpty {
                ImportFlowLayout(spacing: 8) {
                    ForEach(tags, id: \.self) { t in
                        let on = tag?.lowercased() == t.lowercased()
                        Button { tag = on ? nil : t } label: {
                            Text(t)
                                .font(Theme.body(14, weight: .semibold))
                                .foregroundStyle(on ? Theme.pink : Theme.lede)
                                .padding(.horizontal, 14).padding(.vertical, 8)
                                .frame(minHeight: 44)
                                .background(Capsule().fill(on ? Theme.pink.opacity(0.15) : .clear))
                                .overlay(Capsule().strokeBorder(on ? Theme.pink : Theme.border, lineWidth: 1.5))
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(on ? [.isSelected] : [])
                    }
                }
                .padding(.top, 12)
            }

            if isPad && !isText { advanced.padding(.top, 12) }

            Button(action: start) {
                Text(isText ? "Import transcript" : "Write it up")
                    .font(Theme.body(16, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(maxWidth: .infinity).frame(height: 56)
                    .background(Capsule().fill(Theme.sunsetDeep))
                    .shadow(color: Color(hex: 0xFF4FA3, alpha: 0.3), radius: 15, x: 0, y: 12)
            }
            .buttonStyle(PressScale())
            .padding(.top, 16)

            Button {
                if let old = self.info?.path { store.discardInboxFile(old) }
                showPicker = true
            } label: {
                Text("Pick another")
                    .font(Theme.body(15, weight: .medium))
                    .foregroundStyle(Theme.muted)
                    .frame(maxWidth: .infinity).frame(height: 44)
            }
            .buttonStyle(.plain)
            .padding(.top, 6)
        }
        .transition(.opacity)
    }

    /// Advanced options (iPad and Mac only on the web): the model, when there is a choice, and the language.
    private var advanced: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { withAnimation(.easeOut(duration: 0.2)) { showAdvanced.toggle() } } label: {
                HStack(spacing: 6) {
                    Text("Advanced options").font(Theme.body(14, weight: .semibold))
                    Image(systemName: "chevron.down")
                        .font(.system(size: 12, weight: .semibold))
                        .rotationEffect(.degrees(showAdvanced ? 180 : 0))
                }
                .foregroundStyle(Theme.muted)
                .frame(minHeight: 44)
            }
            .buttonStyle(.plain)
            .accessibilityValue(showAdvanced ? "expanded" : "collapsed")
            if showAdvanced {
                VStack(alignment: .leading, spacing: 14) {
                    if ImportModelChoice.showsModelPicker(parakeet: parakeet, options: modelOptions) {
                        VStack(alignment: .leading, spacing: 8) {
                            eyebrow("Model")
                            Menu {
                                Picker("Model", selection: $model) {
                                    Text("Default").tag(String?.none)
                                    ForEach(modelOptions) { Text($0.label).tag(Optional($0.name)) }
                                }
                            } label: {
                                menuLabel(modelOptions.first { $0.name == model }?.label ?? "Default")
                            }
                            .accessibilityLabel("Model")
                        }
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        eyebrow("Language")
                        if parakeet {
                            Text("Parakeet always detects the language automatically.")
                                .font(Theme.body(13)).lineSpacing(2)
                                .foregroundStyle(Theme.muted)
                        } else {
                            Menu {
                                Picker("Language", selection: $language) {
                                    ForEach(Self.languages, id: \.code) { Text($0.name).tag($0.code) }
                                }
                            } label: {
                                menuLabel(Self.languages.first { $0.code == language }?.name ?? "Select language")
                            }
                            .accessibilityLabel("Language")
                        }
                    }
                }
                .padding(.top, 6)
            }
        }
    }

    private func eyebrow(_ text: String) -> some View {
        Text(text)
            .font(Theme.mono(12)).textCase(.uppercase).tracking(12 * 0.12)
            .foregroundStyle(Theme.dim)
    }

    private func menuLabel(_ text: String) -> some View {
        HStack {
            Text(text).font(Theme.body(15)).foregroundStyle(Theme.foreground)
            Spacer()
            Image(systemName: "chevron.up.chevron.down").font(.system(size: 12)).foregroundStyle(Theme.dim)
        }
        .padding(.horizontal, 14)
        .frame(height: 44)
        .background(RoundedRectangle(cornerRadius: 11).strokeBorder(Theme.border, lineWidth: 1))
    }

    // MARK: Pieces

    private func heading(_ text: String) -> some View {
        Text(text)
            .font(Theme.body(28, weight: .bold)).tracking(-28 * 0.03)
            .foregroundStyle(Theme.foreground)
    }

    private func lede(_ text: String) -> some View {
        Text(text)
            .font(Theme.serif(17))
            .lineSpacing(3.5)
            .foregroundStyle(Theme.muted)
            .padding(.top, 10)
    }

    private struct PressScale: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View {
            configuration.label.scaleEffect(configuration.isPressed ? 0.98 : 1)
        }
    }

    // MARK: Behaviour

    /// Everything the importer reads: audio, video and text transcripts (.srt and .vtt have no system type).
    private static let pickableTypes: [UTType] =
        [.audio, .movie, .plainText] + ["srt", "vtt"].compactMap { UTType(filenameExtension: $0) }

    private func onOpen() async {
        guard !appeared else { return }
        appeared = true
        store.clearDone()
        if store.isRunning { return }
        tags = await store.tagNames()
        sendsToCloud = await store.sendsToCloud()
        let choices = await store.speechChoices()
        parakeet = choices.parakeet
        modelOptions = choices.options
        model = ImportModelChoice.valid(model, in: choices.options)
        if let path = store.takeFileForSheet() {
            await validate(path)
        }
    }

    private func handlePicked(_ result: Result<[URL], Error>) {
        switch result {
        case .failure:
            return // a cancel; onChange(of: showPicker) decides whether to close
        case .success(let urls):
            guard let url = urls.first else { return }
            status = .validating
            error = nil
            Task {
                do {
                    let path = try await store.bringIn(url: url)
                    await validate(path)
                } catch {
                    self.status = .idle
                    self.error = Self.message(error)
                }
            }
        }
    }

    /// Downloads a link to a temporary file, then takes it into the import inbox like a picked file.
    private func fetchLink() {
        let text = linkText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: text), let scheme = url.scheme?.lowercased(),
              scheme == "http" || scheme == "https", url.host != nil else {
            error = "That does not look like a link to a file."
            return
        }
        status = .validating
        error = nil
        Task {
            do {
                let (tmp, response) = try await URLSession.shared.download(from: url)
                if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
                    throw LinkError.http(http.statusCode)
                }
                var name = response.suggestedFilename ?? url.lastPathComponent
                if name.isEmpty { name = "download" }
                let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
                try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                let target = dir.appendingPathComponent(name)
                try FileManager.default.moveItem(at: tmp, to: target)
                defer { try? FileManager.default.removeItem(at: dir) }
                let path = try await store.bringIn(url: target)
                await validate(path)
            } catch {
                self.status = .idle
                self.error = (error as? LinkError)?.text
                    ?? "The link could not be downloaded. A page that needs a sign-in will not work; download the file and use Files."
            }
        }
    }

    private enum LinkError: Error {
        case http(Int)
        var text: String {
            switch self { case .http(let code): return "The link answered \(code), not a file." }
        }
    }

    private func validate(_ path: String) async {
        status = .validating
        error = nil
        do {
            let result = try await store.validate(path: path)
            withAnimation(.easeOut(duration: 0.2)) { info = result }
            title = ImportCopy.stripExtension(result.filename)
        } catch {
            self.error = Self.message(error)
            store.discardInboxFile(path)
        }
        status = .idle
    }

    private func start() {
        guard let info else { return }
        let name = title.trimmingCharacters(in: .whitespaces).isEmpty
            ? ImportCopy.stripExtension(info.filename)
            : title.trimmingCharacters(in: .whitespaces)
        Task {
            // The meeting gate: an import asks like a take does. It is always open now (no meeting limit on this device).
            let gate = await MeetingAllowance.shared.check()
            guard gate.isOpen else {
                blockedGate = gate
                return
            }
            started = true
            // A model is only sent when one was picked from the list; nil is the engine's default.
            let choice = ImportModelChoice.request(model: model, parakeet: parakeet, language: language)
            let request = ImportStart(
                sourcePath: info.path,
                title: name,
                language: choice.language,
                model: choice.model,
                provider: choice.provider,
                tag: tag,
                date: ImportCopy.dateForCore(date)
            )
            // The sheet stays open on the progress view until the import is done or sent to the background.
            store.begin(request, name: name)
        }
    }

    private static func message(_ error: Error) -> String {
        if case SkjaldError.Failed(let message) = error { return message }
        return error.localizedDescription
    }

    /// constants/languages.ts
    private static let languages: [(code: String, name: String)] = [
        ("auto", "Auto Detect (Original Language)"), ("auto-translate", "Auto Detect (Translate to English)"),
        ("en", "English"), ("zh", "Chinese"), ("de", "German"), ("es", "Spanish"), ("ru", "Russian"),
        ("ko", "Korean"), ("fr", "French"), ("ja", "Japanese"), ("pt", "Portuguese"), ("tr", "Turkish"),
        ("pl", "Polish"), ("ca", "Catalan"), ("nl", "Dutch"), ("ar", "Arabic"), ("sv", "Swedish"),
        ("it", "Italian"), ("id", "Indonesian"), ("hi", "Hindi"), ("fi", "Finnish"), ("vi", "Vietnamese"),
        ("he", "Hebrew"), ("uk", "Ukrainian"), ("el", "Greek"), ("ms", "Malay"), ("cs", "Czech"),
        ("ro", "Romanian"), ("da", "Danish"), ("hu", "Hungarian"), ("ta", "Tamil"), ("no", "Norwegian"),
        ("th", "Thai"), ("ur", "Urdu"), ("hr", "Croatian"), ("bg", "Bulgarian"), ("lt", "Lithuanian"),
    ]
}

/// Wrapping row of views (flex-wrap).
private struct ImportFlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(width: proposal.width ?? .infinity, subviews: subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrange(width: bounds.width, subviews: subviews)
        for (index, origin) in result.origins.enumerated() {
            subviews[index].place(at: CGPoint(x: bounds.minX + origin.x, y: bounds.minY + origin.y), proposal: .unspecified)
        }
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> (size: CGSize, origins: [CGPoint]) {
        var origins: [CGPoint] = []
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0, maxX: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width { x = 0; y += rowHeight + spacing; rowHeight = 0 }
            origins.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            maxX = max(maxX, x - spacing)
        }
        return (CGSize(width: maxX, height: y + rowHeight), origins)
    }
}
