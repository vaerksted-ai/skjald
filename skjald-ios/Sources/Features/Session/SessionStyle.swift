import SwiftUI

/// Tokens and view recipes the Session screen needs that Theme.swift does not carry yet. Same names
/// and values as the web app's globals.css (v5 "Night edition", dark on top, light as the override):
/// when the home workstream's Design files gain them, delete the duplicates here.
enum SessionStyle {
    /// `--hover`: a pressed or focused row.
    static let hover = Color.dynamic(dark: 0xFFFFFF, light: 0x1B1730, alpha: 0.08, lightAlpha: 0.06)
    /// `--seg-on`: the selected segment.
    static let segOn = Color.dynamic(dark: 0xF3EEF6, light: 0xFFFFFF, alpha: 0.16, lightAlpha: 0.95)
    /// `--track`: an unfilled progress track.
    static let track = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.12, lightAlpha: 0.10)
    /// `--scrim`: behind a sheet.
    static let scrim = Color.dynamic(dark: 0x0E0D1C, light: 0x1B1730, alpha: 0.5, lightAlpha: 0.25)
    /// `--sheet`: the fill of sheets and popovers (a heavier blur sits under it).
    static let sheet = Color.dynamic(dark: 0x1E1B34, light: 0xF7F5FB, alpha: 0.8, lightAlpha: 0.82)
    /// `--glass-border`: 0.5 px, .20 in dark and .14 in light.
    static let glassBorder = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.20, lightAlpha: 0.14)
    /// `--bg-a` / `--bg-0`: the scroll-edge fade under a bar.
    static let edgeOpaque = Color.dynamic(dark: 0x151328, light: 0xF7F5FB, alpha: 0.96)
    static let edgeClear = Color.dynamic(dark: 0x151328, light: 0xF7F5FB, alpha: 0)
    /// `border-fg/20` (a chip's or button's 0.5 px outline).
    static let outline = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.20)
    /// `text-on-sunset`.
    static let onSunset = Color.white
    /// `bg-[#7A4BFF]`, the second dot colour on "Who spoke".
    static let violet = Color(hex: 0x7A4BFF)
    /// `bg-signal/5` and `border-signal/[0.28]` on the uncertain-word box; `bg-pink/[0.06]` on a flagged row.
    static let pinkWash = Theme.pink.opacity(0.05)
    static let pinkEdge = Theme.pink.opacity(0.28)
    static let pinkRow = Theme.pink.opacity(0.06)
    /// `--lift` (raised field fill, used at .8): #2C284A dark, white light.
    static let lift = Color.dynamic(dark: 0x2C284A, light: 0xFFFFFF, alpha: 0.8)
    /// `--hairline` (opaque rule over the page): #2B293D dark.
    static let hairline = Color.dynamic(dark: 0x2B293D, light: 0xD9D5E6)

    /// Tailwind `tracking-[X em]` at a given size.
    static func tracking(_ em: CGFloat, size: CGFloat) -> CGFloat { em * size }
}

extension View {
    /// Line height as a multiple of the font size (`leading-[1.45]`). SwiftUI adds spacing to the
    /// font's natural line height, which is about 1.2 x the size for these faces.
    func leading(_ size: CGFloat, _ lineHeight: CGFloat) -> some View {
        modifier(ScaledLeading(size: size, lineHeight: lineHeight))
    }

    /// `.glass`: the Liquid Glass recipe (fill + blur + 0.5 pt edge + a top highlight).
    func sessionGlass<S: InsettableShape>(_ shape: S) -> some View {
        background {
            shape.fill(.ultraThinMaterial)
            shape.fill(Theme.glass)
        }
        .overlay {
            shape.strokeBorder(SessionStyle.glassBorder, lineWidth: 0.5)
        }
        .overlay {
            shape.strokeBorder(
                LinearGradient(colors: [Color.white.opacity(0.18), .clear], startPoint: .top, endPoint: .center),
                lineWidth: 1
            )
            .allowsHitTesting(false)
        }
    }

    /// `.glass-sheet`: sheets and popovers.
    func sessionGlassSheet<S: InsettableShape>(_ shape: S) -> some View {
        background {
            shape.fill(.regularMaterial)
            shape.fill(SessionStyle.sheet)
        }
        .overlay {
            shape.strokeBorder(SessionStyle.glassBorder, lineWidth: 0.5)
        }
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
            .tracking(SessionStyle.tracking(tracking, size: 12))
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
                .foregroundStyle(SessionStyle.onSunset)
                .padding(.horizontal, 22)
                .frame(minHeight: 44)
                .background(Theme.sunsetDeep, in: Capsule())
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
                .overlay(Capsule().strokeBorder(SessionStyle.outline, lineWidth: 0.5))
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
