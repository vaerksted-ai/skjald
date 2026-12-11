import SwiftUI

/// The announcement (design handoff v5, "Consent / announce"; iOS review T-02, 1b): a full screen,
/// not a modal. The serif announcement in the meeting's language, one line of the rule, and
/// Cancel / "Record". Where everyone must agree (`strict`) it also asks who is in the
/// room and keeps Record disabled ("2 of 4 agreed") until each of them has agreed. The region is a
/// glass chip at the top right (Danmark, Deutschland, France) that opens a picker. The line under
/// the buttons says what Cancel costs: nothing while the take is held in memory (strict), else the
/// seconds already on disk, and then Cancel asks first. Ported from `IosConsentView`
/// (components/ios/recording/IosRecordingOverlays.tsx).
struct ConsentView: View {
    @ObservedObject var model: RecordingModel
    @State private var draft = ""
    @State private var confirmCancel = false
    /// How much was on disk when Cancel was tapped: what the confirmation names.
    @State private var cancelSeconds = 0.0
    /// The first time the announcement is shown on this install, one line says the app hears only the microphone.
    @State private var showMicLine = false
    private static let micLineSeenKey = "skjald.recording.micLineSeen"

    var body: some View {
        if let wording = model.consentWording, let settings = model.consentSettings {
            content(wording: wording, region: settings.region, strict: settings.strict)
        } else {
            Theme.background.ignoresSafeArea()
        }
    }

    private func content(wording: RecordingConsentWording, region: String, strict: Bool) -> some View {
        let confirm = RecordingConsentRules.confirm(strict: strict, participants: model.participants)
        // Whether the audio is held in memory is known once the take is live; until then, what the rule implies.
        let held = model.held ?? strict
        let warning = RecordingConsentRules.holdWarning(strict: strict, held: held)
        let ready = model.consentReady
        let cancel = RecordingConsentRules.cancelConfirmation(seconds: cancelSeconds)
        return VStack(alignment: .leading, spacing: 20) {
                HStack(alignment: .center, spacing: 12) {
                    EyebrowText(text: "Say it out loud, then press record")
                        .accessibilityAddTraits(.isHeader)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                if !wording.text.isEmpty {
                    Text(wording.text)
                        .font(Theme.serif(28))
                        // leading-[1.3]; Source Serif 4's own line is ~1.38 em.
                        .lineSpacing(28 * (1.3 - 1.38))
                        .foregroundStyle(Theme.foreground)
                        .environment(\.locale, Locale(identifier: wording.language))
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let cloudLine = wording.cloudLine {
                    Text(cloudLine)
                        .font(Theme.serif(20))
                        .lineSpacing(20 * (1.3 - 1.38))
                        .foregroundStyle(Theme.foreground)
                        .environment(\.locale, Locale(identifier: "en"))
                        .fixedSize(horizontal: false, vertical: true)
                }
                Text(RecordingConsentRules.ruleLine(region: region, strict: strict))
                    .font(Theme.body(14))
                    .lineSpacing(14 * 0.24)
                    .foregroundStyle(Theme.muted)
                    .fixedSize(horizontal: false, vertical: true)
                if let who = eventLine {
                    Text(who)
                        .font(Theme.body(13))
                        .foregroundStyle(Theme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let warning {
                    Text(warning)
                        .font(Theme.body(13))
                        .lineSpacing(13 * 0.25)
                        .foregroundStyle(Theme.pink)
                        .fixedSize(horizontal: false, vertical: true)
                }

                // T-02's "Don't ask again for {series title}" check row would sit here, between the rule
                // and the buttons. Not built: the calendar data carries no series id (a recurring event's
                // occurrences share one eventIdentifier and are told apart only by their start), and skipping
                // this screen while still writing a consent record that says the announcement was made
                // (announcedAt, the wording) would make the record claim something that did not happen.
                // Strict regions could never offer it either way.

                if strict {
                    if !model.participants.isEmpty {
                        ParticipantFlow(spacing: 8) {
                            ForEach(model.participants) { p in participantChip(p) }
                        }
                        .accessibilityLabel("Who is in the room")
                    }
                    HStack(spacing: 8) {
                        TextField("", text: $draft, prompt: Text("Add someone").foregroundColor(Theme.dim))
                            .font(Theme.body(16))
                            .foregroundStyle(Theme.foreground)
                            .submitLabel(.done)
                            .onSubmit(add)
                            .accessibilityLabel("Add someone")
                            .padding(.horizontal, 16)
                            .frame(minHeight: 44)
                            .recordingGlass(Capsule())
                        Button(action: add) {
                            Image(systemName: "plus")
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(Theme.foreground)
                                .frame(width: 44, height: 44)
                                .recordingGlass(Circle())
                        }
                        .accessibilityLabel("Add to the list")
                    }
                }

                HStack(spacing: 10) {
                    GlassTextButton(label: "Not now", dimmed: !ready) {
                        guard ready else { return }
                        if RecordingConsentRules.cancelNeedsConfirmation(held: held) {
                            cancelSeconds = model.seconds(at: Date())
                            confirmCancel = true
                        } else {
                            Task { await model.discard() }
                        }
                    }
                    .accessibilityHint(RecordingConsentRules.cancelLine(held: held, seconds: model.seconds(at: Date())))
                    SunsetTextButton(label: ready ? confirm.label : "Starting…", enabled: ready && confirm.enabled) {
                        Task { await model.confirmConsent() }
                    }
                }
                .padding(.top, 8)

                if showMicLine {
                    Text("Skjald hears what the \(deviceWordNow())'s microphone hears. For calls, use speaker. [How calls work](https://skjald.app/support)")
                        .font(Theme.body(13))
                        .lineSpacing(13 * 0.25)
                        .foregroundStyle(Theme.dim)
                        .tint(Theme.cyan)
                        .fixedSize(horizontal: false, vertical: true)
                }

                // The count ticks with the take while the screen is up (static while held).
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    Text(RecordingConsentRules.cancelLine(held: held, seconds: model.seconds(at: context.date)))
                        .font(Theme.body(13))
                        .lineSpacing(13 * 0.25)
                        .foregroundStyle(Theme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }

                regionLink(label: wording.label, region: region)
            }
            .padding(.horizontal, 32)
            .padding(.top, 60)
            .padding(.bottom, 48)
            .frame(maxWidth: .infinity, alignment: .leading)
            // `flex min-h-full flex-col justify-center`: centred when it is shorter than the screen.
            .containerRelativeCenter()
        .background(Theme.background.ignoresSafeArea())
        .foregroundStyle(Theme.foreground)
        .transition(.opacity)
        .onAppear {
            guard !UserDefaults.standard.bool(forKey: Self.micLineSeenKey) else { return }
            showMicLine = true
            UserDefaults.standard.set(true, forKey: Self.micLineSeenKey)
        }
        .alert(cancel.title, isPresented: $confirmCancel) {
            Button(cancel.delete, role: .destructive) { Task { await model.discard() } }
            Button(cancel.keep, role: .cancel) {}
        } message: {
            Text(cancel.message)
        }
    }

    /// "With Ana and Ben, from "Standup"." when a calendar event with attendees is linked.
    private var eventLine: String? {
        let names = model.attendees.filter { !$0.isEmpty }
        guard !names.isEmpty, let title = model.eventTitle else { return nil }
        let joined: String
        switch names.count {
        case 1: joined = names[0]
        case 2: joined = "\(names[0]) and \(names[1])"
        default: joined = names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1]
        }
        return "With \(joined), from \"\(title)\"."
    }

    /// The region as a dim text link at the foot ("Rules for Danmark. Tap to change."); it opens the picker:
    /// the three regions by their own name, the current one marked.
    private func regionLink(label: String, region: String) -> some View {
        Menu {
            Picker("Rules for", selection: Binding(get: { region }, set: { pick($0) })) {
                ForEach(RecordingConsentRules.regionOptions(current: region), id: \.self) { code in
                    Text(RecordingConsentWording.for(region: code).label).tag(code)
                }
            }
        } label: {
            Text("Rules for \(label). Tap to change.")
                .font(Theme.body(13))
                .foregroundStyle(Theme.dim)
                .multilineTextAlignment(.leading)
                .frame(minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
        }
        .accessibilityLabel("Rules for \(label)")
        .accessibilityHint("Tap to change")
    }

    private func pick(_ region: String) {
        Haptics.select()
        Task { await model.setRegion(region) }
    }

    private func add() {
        model.addParticipant(draft)
        draft = ""
    }

    private func participantChip(_ p: ConsentParticipantState) -> some View {
        HStack(spacing: 0) {
            Button {
                model.toggleParticipant(p.name)
            } label: {
                HStack(spacing: 8) {
                    ZStack {
                        Circle().strokeBorder(p.agreed ? Theme.pink : Theme.dim, lineWidth: 1.5)
                        if p.agreed {
                            Circle().fill(Theme.pink)
                            Image(systemName: "checkmark")
                                .font(.system(size: 9, weight: .heavy))
                                .foregroundStyle(RecordingTokens.onSunset)
                        }
                    }
                    .frame(width: 16, height: 16)
                    Text(p.name)
                        .font(Theme.body(14, weight: .semibold))
                        .foregroundStyle(Theme.foreground)
                }
                .padding(.vertical, 9)
                .padding(.leading, 10)
                .padding(.trailing, 8)
                .contentShape(Rectangle())
            }
            .accessibilityValue(p.agreed ? "Agreed" : "Not yet")
            Button {
                model.removeParticipant(p.name)
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.dim)
                    .padding(.leading, 4)
                    .padding(.trailing, 12)
                    .frame(maxHeight: .infinity)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Remove \(p.name)")
        }
        .background(Capsule().fill(p.agreed ? Theme.pink.opacity(0.18) : Theme.foreground.opacity(0.05)))
        .overlay(Capsule().strokeBorder(p.agreed ? Theme.pink : Theme.foreground.opacity(0.2), lineWidth: 0.5))
    }
}

/// A row that wraps (`flex flex-wrap gap-2`).
struct ParticipantFlow: Layout {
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
            if x > 0 && x + size.width > width {
                x = 0
                y += rowHeight + spacing
                rowHeight = 0
            }
            origins.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            maxX = max(maxX, x - spacing)
        }
        return (CGSize(width: maxX, height: y + rowHeight), origins)
    }
}

private extension View {
    /// Vertically centres in the scroll view when the content is short; scrolls when it is tall.
    func containerRelativeCenter() -> some View {
        modifier(CenteredInScroll())
    }
}

private struct CenteredInScroll: ViewModifier {
    func body(content: Content) -> some View {
        GeometryReader { geo in
            ScrollView(.vertical, showsIndicators: false) {
                content.frame(minHeight: geo.size.height, alignment: .center)
            }
        }
    }
}

/// The sheet the router can present (`AppRouter.Sheet.consent`): the announcement over the take in
/// progress. The recording screen shows the same card itself at the start of a take (on iPad, in
/// the detail pane); the content is one left-aligned column, so it lays out the same at a sheet's
/// or a dialog's width.
struct ConsentScreen: View {
    @ObservedObject private var model = RecordingModel.shared
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ConsentView(model: model)
            .onChange(of: model.consentPending) { pending in
                if !pending { dismiss() }
            }
    }
}
