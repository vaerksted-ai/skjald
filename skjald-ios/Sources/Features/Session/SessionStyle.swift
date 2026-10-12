import SwiftUI

/// View recipes for the Session screen. The colour tokens live in `Design/Theme.swift` (T-08), the glass in `Design/Glass.swift`.
extension View {
    /// Line height as a multiple of the font size (`leading-[1.45]`). SwiftUI adds spacing to the
    /// font's natural line height, which is about 1.2 x the size for these faces.
    func leading(_ size: CGFloat, _ lineHeight: CGFloat) -> some View {
        modifier(ScaledLeading(size: size, lineHeight: lineHeight))
    }

    /// `press`: scale .97 while held.
    func sessionPress() -> some View { buttonStyle(SessionPressStyle()) }
}

struct SessionPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// A 0.5 pt-high rule, `border-t border-rule` (the web draws 1 CSS px; 1 px is 1 pt on iOS).
struct SessionRule: View {
    var body: some View {
        Rectangle().fill(Theme.rule).frame(height: 1)
    }
}

/// Mono, uppercase, tracked label: `font-mono text-[12px] uppercase tracking-[0.12em]`.
struct SessionEyebrow: View {
    let text: String
    var color: Color = Theme.dim
    var tracking: CGFloat = 0.12

    var body: some View {
        Text(text.uppercased())
            .font(Theme.mono(12))
            .tracking(Theme.tracking(tracking, size: 12))
            .foregroundStyle(color)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// Pink section label: `sectionLabel` in OutcomeTab.tsx.
struct SessionSectionLabel: View {
    let text: String
    var body: some View { SessionEyebrow(text: text, color: Theme.pink) }
}

/// The primary pill: `bg-sunset text-on-sunset min-h-11 rounded-full px-[22px] text-[14px] font-semibold`.
struct SessionSunsetButton: View {
    let title: String
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(14, weight: .semibold))
                .foregroundStyle(Theme.onSunset)
                .padding(.horizontal, 22)
                .frame(minHeight: 44)
                .background(Theme.sunset, in: Capsule())
        }
        .sessionPress()
        .disabled(disabled)
        .opacity(disabled ? 0.4 : 1)
    }
}

/// The secondary pill: `border-[0.5px] border-fg/20 min-h-11 rounded-full px-[18px] text-[14px] font-semibold`.
struct SessionOutlineButton: View {
    let title: String
    var horizontal: CGFloat = 18
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(14, weight: .semibold))
                .foregroundStyle(Theme.foreground)
                .padding(.horizontal, horizontal)
                .frame(minHeight: 44)
                .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                .contentShape(Capsule())
        }
        .sessionPress()
        .disabled(disabled)
        .opacity(disabled ? 0.5 : 1)
    }
}

/// A flowing row of views that wraps (`flex flex-wrap`).
struct SessionFlow: Layout {
    var spacing: CGFloat = 8
    var lineSpacing: CGFloat? = nil

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(width: proposal.width ?? .infinity, subviews: subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrange(width: bounds.width, subviews: subviews)
        for (i, frame) in result.frames.enumerated() {
            subviews[i].place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY), proposal: ProposedViewSize(frame.size))
        }
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> (frames: [CGRect], size: CGSize) {
        var frames: [CGRect] = []
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0, maxX: CGFloat = 0
        let vertical = lineSpacing ?? spacing
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                x = 0; y += rowHeight + vertical; rowHeight = 0
            }
            frames.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            maxX = max(maxX, x - spacing)
        }
        return (frames, CGSize(width: maxX, height: y + rowHeight))
    }
}

/// The web's `flex-1` + `flex-[1.4]` button pair: two children share the width 1 : 1.4 (a sheet's Cancel and its
/// action). `layoutPriority` does not do this: the higher priority child takes everything and the other collapses.
struct SessionFlexPair: Layout {
    var spacing: CGFloat = 10
    var weights: (CGFloat, CGFloat) = (1, 1.4)

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 300
        let heights = subviews.map { $0.sizeThatFits(.init(width: width / 2, height: nil)).height }
        return CGSize(width: width, height: heights.max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        let available = bounds.width - spacing
        let first = available * weights.0 / (weights.0 + weights.1)
        let second = available - first
        subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.minY), anchor: .topLeading,
                          proposal: .init(width: first, height: bounds.height))
        subviews[1].place(at: CGPoint(x: bounds.minX + first + spacing, y: bounds.minY), anchor: .topLeading,
                          proposal: .init(width: second, height: bounds.height))
    }
}


/// `leading(_:_:)` with the extra line spacing scaled by Dynamic Type, like the font it goes with.
private struct ScaledLeading: ViewModifier {
    @ScaledMetric private var size: CGFloat
    private let lineHeight: CGFloat

    init(size: CGFloat, lineHeight: CGFloat) {
        _size = ScaledMetric(wrappedValue: size, relativeTo: TypeScale.style(forSize: size))
        self.lineHeight = lineHeight
    }

    func body(content: Content) -> some View {
        content.lineSpacing(max(0, size * (lineHeight - 1.2)))
    }
}
