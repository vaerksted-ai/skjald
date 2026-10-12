import SwiftUI

// The Ask bar, translated from frontend/src/components/session/AskBar.tsx (phone, `desk = false`).
// A glass bar at the foot of the screen; above it the answer as a glass card that types itself
// out, with a timestamp chip per cited line. A chip opens the transcript at that line.
// Class -> points: px-5 = 20, pt-10 = 40, rounded-[22px], px-5 py-[18px] = 20 / 18, mb-2.5 = 10,
// h-[54px], pl-[18px] pr-2 = 18 / 8, gap-2.5 = 10, h-10 w-10 = 40.

struct AskBar: View {
    @Environment(\.askService) private var service
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @StateObject private var model = AskViewModel()

    /// nil asks every kept session.
    let meetingId: String?
    /// Overrides the language the answer is written in; left out, the core chooses it.
    var language: String? = nil
    /// A question to put in the field, not to ask (see `AskViewModel.prefill`).
    var prefill: String? = nil
    let onOpenCitation: (AskCitationTarget) -> Void

    @FocusState private var fieldFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            if model.status != .idle {
                card
                    .padding(.bottom, 10)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 14)))
            }
            if model.showsSuggestions {
                suggestions
                    .padding(.bottom, 8)
                    .transition(.opacity)
            }
            if let disclosure = model.disclosure {
                // Pink only when something leaves the device; the on-device line is dim.
                Text(disclosure.text)
                    .font(Theme.body(12.5))
                    .lineSpacing(12.5 * 1.4 - 12.5 * 1.2)
                    .foregroundStyle(disclosure.leavesDevice ? Theme.pink : Theme.dim)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 8)
            }
            inputBar
        }
        .animation(.easeOut(duration: 0.25), value: model.status)
        .padding(.horizontal, 20)
        .padding(.top, 40)
        .padding(.bottom, 14)  // plus the safe area, which the container adds
        .background(alignment: .bottom) { AskScrollEdge().allowsHitTesting(false) }
        .task(id: meetingId) {
            model.configure(service: service, meetingId: meetingId, language: language)
            applyPrefill()
            await model.loadProvider()
        }
        .onChange(of: prefill) { _ in applyPrefill() }
        .onChange(of: language) { newValue in
            model.configure(service: service, meetingId: meetingId, language: newValue)
        }
    }

    private func applyPrefill() {
        guard let prefill, !prefill.isEmpty else { return }
        model.prefill(prefill)
        fieldFocused = true
    }

    // MARK: Suggestions

    /// The starting questions: one tap asks it. Scrolls sideways when they do not fit.
    private var suggestions: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(AskRules.suggestions, id: \.self) { question in
                    AskChip(label: question, font: Theme.body(13, weight: .semibold)) { model.submit(question) }
                        .accessibilityLabel("Ask: \(question)")
                }
            }
            .padding(.horizontal, 1)
        }
    }

    // MARK: Card

    private var card: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(model.question.uppercased())
                .font(Theme.mono(12))
                .tracking(1.2)  // tracking-[0.1em]
                .foregroundStyle(Theme.cyan)
                .frame(maxWidth: .infinity, alignment: .leading)

            switch model.status {
            case .loading:
                Text("Reading the transcript…")
                    .font(Theme.serif(17).italic())
                    .lineSpacing(17 * 1.5 - 17 * 1.2)
                    .foregroundStyle(Theme.muted)
                    .frame(maxWidth: .infinity, minHeight: 52, alignment: .topLeading)
                    .padding(.top, 8)
                    .accessibilityAddTraits(.updatesFrequently)
            case .error:
                VStack(alignment: .leading, spacing: 0) {
                    Text(model.errorMessage ?? "")
                        .font(Theme.body(14.5))
                        .lineSpacing(14.5 * 1.5 - 14.5 * 1.2)
                        .foregroundStyle(Theme.lede)
                    AskChip(label: "Retry", font: Theme.body(13, weight: .semibold), action: model.retry)
                        .padding(.top, 12)
                }
                .padding(.top, 8)
            case .answered:
                if let answer = model.answer {
                    AskTypedAnswer(text: answer.answer, reduceMotion: reduceMotion)
                }
            case .idle:
                EmptyView()
            }

            if !model.citations.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(model.citations, id: \.lineId) { c in
                        AskCitationChip(moment: AskCopy.moment(c.t), quote: AskRules.quote(c.text)) {
                            onOpenCitation(AskCitationTarget(meetingId: c.meetingId, lineId: c.lineId, t: c.t))
                        }
                    }
                }
                .padding(.top, 12)
            }
            HStack {
                Spacer(minLength: 0)
                Button(action: model.close) {
                    Text("Close")
                        .font(Theme.body(13))
                        .foregroundStyle(Theme.dim)
                        .padding(.horizontal, 4)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 18)
        .glassSheet(radius: 22)
    }

    // MARK: Input

    private var inputBar: some View {
        HStack(spacing: 10) {
            TextField("", text: $model.draft, prompt: Text(AskCopy.placeholder(hasAnswer: model.status == .answered, allMeetings: meetingId == nil)).foregroundColor(Theme.dim))
                .font(Theme.body(15.5))
                .foregroundStyle(Theme.foreground)
                .submitLabel(.send)
                .focused($fieldFocused)
                .onSubmit { model.submit(model.draft) }
                .accessibilityLabel(meetingId == nil ? "Ask all meetings" : "Ask this meeting")
            Button {
                model.submit(model.draft)
            } label: {
                Image(systemName: "arrow.up")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(Color.white)  // text-on-sunset
                    .frame(width: 40, height: 40)
                    .background(Theme.sunset, in: Circle())
            }
            .buttonStyle(AskPressStyle())
            .disabled(model.status == .loading || model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            .opacity(model.status == .loading || model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? 0.4 : 1)
            .accessibilityLabel("Ask")
        }
        .padding(.leading, 18)
        .padding(.trailing, 8)
        .frame(minHeight: 54)
        .glass()
    }
}

// MARK: - Typed answer

private struct AskTypedAnswer: View {
    let text: String
    let reduceMotion: Bool
    @State private var ticks = 0

    var body: some View {
        let steps = AskCopy.typewriterSteps(text)
        // The full answer is what VoiceOver gets; the typing is only for the eyes.
        Text(reduceMotion ? text : AskCopy.typewriterSlice(text, ticks: ticks))
            .font(Theme.serif(17))
            .lineSpacing(17 * 1.5 - 17 * 1.2)
            .foregroundStyle(Theme.foreground)
            .frame(maxWidth: .infinity, minHeight: 52, alignment: .topLeading)
            .padding(.top, 8)
            .accessibilityLabel(text)
            .task(id: text) {
                if reduceMotion { ticks = steps; return }
                ticks = 0
                while ticks < steps {
                    try? await Task.sleep(nanoseconds: AskCopy.typeInterval)
                    if Task.isCancelled { return }
                    ticks += 1
                }
            }
    }
}

// MARK: - Pieces

/// `chip` in AskBar.tsx: rounded-full, 0.5 px border at fg/20, px-[11px] py-1.5, mono 12, fg.
private struct AskChip: View {
    let label: String
    var font: Font = Theme.mono(12)
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(font)
                .foregroundStyle(Theme.foreground)
                .padding(.horizontal, 11)
                .padding(.vertical, 6)
                .overlay(Capsule().strokeBorder(Theme.foreground.opacity(0.2), lineWidth: 0.5))
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(AskPressStyle())
    }
}

/// A citation: the moment in mono, then the cited line in serif italic cut to one line. Opens the
/// transcript at that line.
private struct AskCitationChip: View {
    let moment: String
    let quote: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Text(moment)
                    .font(Theme.mono(12))
                    .foregroundStyle(Theme.foreground)
                if !quote.isEmpty {
                    Text(quote)
                        .font(Theme.serifItalic(14))
                        .foregroundStyle(Theme.muted)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 11)
            .padding(.vertical, 6)
            .overlay(Capsule().strokeBorder(Theme.foreground.opacity(0.2), lineWidth: 0.5))
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(AskPressStyle())
        .accessibilityLabel("Open the transcript at \(moment)")
        .accessibilityValue(quote)
    }
}

/// `.press`: scale 0.97 while pressed, 0.12 s.
private struct AskPressStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// `scroll-edge-bottom`: bg-a (page background at .96) from the bottom, fading to clear by the top.
private struct AskScrollEdge: View {
    var body: some View {
        LinearGradient(
            stops: [
                .init(color: Theme.background.opacity(0.96), location: 0.4),
                .init(color: Theme.background.opacity(0), location: 1),
            ],
            startPoint: .bottom, endPoint: .top
        )
        .ignoresSafeArea(edges: .bottom)
    }
}

/// `.glass`: the glass fill, a 0.5 px border and a 1 px inner highlight, as a capsule. The web's
/// 24 px blur at 160% saturation becomes the system's ultra-thin material (a guess at the match).
private struct AskGlass: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    func body(content: Content) -> some View {
        content
            .background {
                Capsule()
                    .fill(reduceTransparency ? AnyShapeStyle(Theme.surface.opacity(0.92)) : AnyShapeStyle(.ultraThinMaterial))
                    .overlay(Capsule().fill(reduceTransparency ? Color.clear : Theme.glass))
            }
            .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
    }
}

/// `.glass-sheet`: the sheet fill (surface at .8) and a heavier blur.
private struct AskGlassSheet: ViewModifier {
    let cornerRadius: CGFloat
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        content
            .background {
                shape
                    .fill(reduceTransparency ? AnyShapeStyle(Theme.surface.opacity(0.92)) : AnyShapeStyle(.regularMaterial))
                    .overlay(shape.fill(Theme.surface.opacity(reduceTransparency ? 0 : 0.8)))
            }
            .overlay(shape.strokeBorder(Theme.border, lineWidth: 0.5))
    }
}
