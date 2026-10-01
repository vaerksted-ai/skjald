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
    let onOpenCitation: (AskCitationTarget) -> Void

    var body: some View {
        VStack(spacing: 0) {
            if model.status != .idle {
                card
                    .padding(.bottom, 10)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 14)))
            }
            if let disclosure = model.disclosure {
                Text(disclosure)
                    .font(Theme.body(12.5))
                    .lineSpacing(12.5 * 1.4 - 12.5 * 1.2)
                    .foregroundStyle(Theme.pink)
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
            await model.loadProvider()
        }
        .onChange(of: language) { newValue in
            model.configure(service: service, meetingId: meetingId, language: newValue)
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

            AskFlowLayout(spacing: 6, rowSpacing: 6) {
                ForEach(model.citations, id: \.lineId) { c in
                    AskChip(label: AskCopy.moment(c.t)) {
                        onOpenCitation(AskCitationTarget(meetingId: c.meetingId, lineId: c.lineId, t: c.t))
                    }
                    .accessibilityLabel("Open the transcript at \(AskCopy.moment(c.t))")
                }
                Button(action: model.close) {
                    Text("Close")
                        .font(Theme.body(13))
                        .foregroundStyle(Theme.dim)
                        .padding(.horizontal, 4)
                        .frame(minHeight: 28)
                }
                .buttonStyle(.plain)
            }
            .padding(.top, 12)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 18)
        .modifier(AskGlassSheet(cornerRadius: 22))
    }

    // MARK: Input

    private var inputBar: some View {
        HStack(spacing: 10) {
            TextField("", text: $model.draft, prompt: Text(AskCopy.placeholder(hasAnswer: model.status == .answered)).foregroundColor(Theme.dim))
                .font(Theme.body(15.5))
                .foregroundStyle(Theme.foreground)
                .submitLabel(.send)
                .onSubmit { model.submit(model.draft) }
                .accessibilityLabel("Ask this meeting")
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
        .frame(height: 54)
        .modifier(AskGlass())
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
                .contentShape(Capsule())
        }
        .buttonStyle(AskPressStyle())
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

/// A left-aligned, wrapping row: `flex flex-wrap items-center gap-1.5`.
private struct AskFlowLayout: Layout {
    var spacing: CGFloat
    var rowSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(width: proposal.width ?? .infinity, subviews: subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrange(width: bounds.width, subviews: subviews)
        for (index, frame) in result.frames.enumerated() {
            subviews[index].place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY), proposal: .unspecified)
        }
    }

    /// The last subview (Close) goes to the end of the last line, like `ml-auto`.
    private func arrange(width: CGFloat, subviews: Subviews) -> (frames: [CGRect], size: CGSize) {
        var frames: [CGRect] = []
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0, maxX: CGFloat = 0
        var lastRowStart = 0
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                x = 0; y += rowHeight + rowSpacing; rowHeight = 0; lastRowStart = index
            }
            frames.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            maxX = max(maxX, x - spacing)
        }
        // Centre each row vertically (items-center) and push the final item to the trailing edge.
        var rowStart = 0
        while rowStart < frames.count {
            let rowY = frames[rowStart].minY
            var end = rowStart
            while end < frames.count, frames[end].minY == rowY { end += 1 }
            let height = frames[rowStart..<end].map(\.height).max() ?? 0
            for i in rowStart..<end { frames[i].origin.y = rowY + (height - frames[i].height) / 2 }
            rowStart = end
        }
        if let last = frames.indices.last, width.isFinite, last >= lastRowStart {
            frames[last].origin.x = max(frames[last].minX, width - frames[last].width)
        }
        return (frames, CGSize(width: width.isFinite ? width : maxX, height: y + rowHeight))
    }
}
