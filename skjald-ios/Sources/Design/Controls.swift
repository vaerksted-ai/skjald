import SwiftUI

// Shared v5 building blocks the other screens reuse. Everything is a literal translation of the
// web classes named in each doc comment.

// MARK: Text styles

extension View {
    /// tailwind `text-<preset>`: size, tracking and weight from `Theme.TextStyle`, with the preset's
    /// line height when it has one.
    func text(_ style: Theme.TextStyle, color: Color? = nil) -> some View {
        let s = style.spec
        return self
            .font(style.font)
            .tracking(s.em * s.size)
            .lineSpacing(s.lineHeight.map { max(0, ($0 - 1.2) * s.size) } ?? 0)
            .foregroundStyle(color ?? Theme.foreground)
    }
}

/// `Eyebrow` (iosUi.tsx): mono, uppercase, 12 pt, tracking .14em, `ink-muted`.
struct Eyebrow: View {
    let text: String
    var color: Color = Theme.muted

    init(_ text: String, color: Color = Theme.muted) { self.text = text; self.color = color }

    var body: some View {
        Text(text.uppercased())
            .font(Theme.mono(12))
            .tracking(0.14 * 12)
            .foregroundStyle(color)
    }
}

/// `border-t border-rule`: a 1 pt hairline in `--rule`.
struct Rule: View {
    var body: some View { Rectangle().fill(Theme.rule).frame(height: Theme.hairline) }
}

// MARK: Buttons

/// The sunset primary button (`bg-sunset text-on-sunset shadow-button-primary`): 14 / 34 pink
/// shadow at .3 and an inset 1 pt white highlight at .24. Radius 999 unless given.
struct SunsetButtonStyle: ButtonStyle {
    var height: CGFloat = 52
    var radius: CGFloat? = nil
    var fontSize: CGFloat = 17

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Theme.body(fontSize, weight: .semibold))
            .foregroundStyle(Theme.onSunset)
            .frame(minHeight: height)
            .padding(.horizontal, 24)
            .background(Theme.sunsetDeep, in: GlassShape(radius: radius))
            .overlay {
                GlassShape(radius: radius)
                    .strokeBorder(LinearGradient(stops: [.init(color: .white.opacity(0.24), location: 0), .init(color: .clear, location: 0.3)],
                                                 startPoint: .top, endPoint: .bottom), lineWidth: 1)
            }
            .shadow(color: Color(hex: 0xFF4FA3, alpha: 0.3), radius: 17, x: 0, y: 14)
            .modifier(PressScale(isPressed: configuration.isPressed))
    }
}

extension View {
    /// The 1 pt edge rim for a deep sunset pill (`Theme.sunsetRim`): apply right after the pill's
    /// background. Not for pills that already carry a glow or shadow.
    func sunsetRim() -> some View {
        overlay { Capsule().strokeBorder(Theme.sunsetRim, lineWidth: 1) }
    }
}

/// A glass pill button (secondary action).
struct GlassButtonStyle: ButtonStyle {
    var height: CGFloat = 52
    var fontSize: CGFloat = 16
    var tint: Color = Theme.foreground

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Theme.body(fontSize, weight: .semibold))
            .foregroundStyle(tint)
            .frame(minHeight: height)
            .padding(.horizontal, 24)
            .glass()
            .modifier(PressScale(isPressed: configuration.isPressed))
    }
}

private struct PressScale: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let isPressed: Bool
    func body(content: Content) -> some View {
        content
            .scaleEffect(isPressed && !reduceMotion ? 0.96 : 1)
            .animation(Motion.press, value: isPressed)
    }
}

/// A round glass icon button (`glass press flex h-11 w-11 ...`): 44 pt, glass disc.
struct GlassIconButton<Label: View>: View {
    let accessibilityLabel: String
    var size: CGFloat = 44
    let action: () -> Void
    @ViewBuilder var label: () -> Label

    var body: some View {
        Button(action: action) {
            label().frame(width: size, height: size).glass()
        }
        .buttonStyle(PressStyle())
        .accessibilityLabel(accessibilityLabel)
    }
}

// MARK: Status pills

/// A small status pill: mono 12 pt, uppercase, tracking .08em, a 0.5 pt border at 35 % of the tint
/// and an optional leading dot. This is the web's "WATCH" tag (`border-cyan/35`, px 7, py 2,
/// rounded-full) and the pattern its other pills follow.
struct StatusPill: View {
    let text: String
    var tint: Color = Theme.cyan
    var dot = false

    var body: some View {
        HStack(spacing: 5) {
            if dot { Circle().fill(tint).frame(width: 6, height: 6) }
            Text(text.uppercased())
                .font(Theme.mono(12))
                .tracking(0.08 * 12)
        }
        .foregroundStyle(tint)
        .padding(.horizontal, 7).padding(.vertical, 2)
        .overlay { Capsule().strokeBorder(tint.opacity(0.35), lineWidth: Theme.halfHairline) }
    }
}

/// The pink "Record" chip next to the meeting that starts within 15 minutes
/// (`rounded-full border-[0.5px] border-pink/55 bg-pink/10 px-3 text-[13px] font-semibold text-pink`),
/// 32 pt tall as drawn, with the hit area lifted to 44.
struct PinkRecordChip: View {
    var title = "Record"
    var height: CGFloat = 32
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                Circle().fill(Theme.pink).frame(width: 7, height: 7).blipping()
                Text(title).font(Theme.body(13, weight: .semibold))
            }
            .foregroundStyle(Theme.pink)
            .padding(.horizontal, 12)
            .frame(height: height)
            .background(Theme.pinkFill, in: Capsule())
            .overlay { Capsule().strokeBorder(Theme.pinkBorder, lineWidth: Theme.halfHairline) }
            .padding(.vertical, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle(scale: 0.96))
        .padding(.vertical, -6)
    }
}

// MARK: Segmented glass tabs

struct GlassTabItem<Key: Hashable>: Identifiable {
    let key: Key
    let label: String
    var id: Key { key }
}

/// `GlassTabs` (session/GlassTabs.tsx): a glass pill with 3 pt padding and 2 pt gaps; each segment
/// 34 pt high, 13 / 600; the selected one is `seg-on` and `ink`, the rest `ink-muted`. `phone` fills
/// its width and shares it equally; desk is as wide as its labels (px 18). The thumb slides.
struct GlassTabs<Key: Hashable>: View {
    let items: [GlassTabItem<Key>]
    @Binding var selection: Key
    var fillsWidth = true
    var label = ""

    @Namespace private var thumb
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 2) {
            ForEach(items) { item in
                let on = item.key == selection
                Button {
                    withAnimation(reduceMotion ? Motion.reduced : .easeInOut(duration: 0.2)) { selection = item.key }
                } label: {
                    Text(item.label)
                        .font(Theme.body(13, weight: .semibold))
                        .foregroundStyle(on ? Theme.foreground : Theme.muted)
                        .frame(maxWidth: fillsWidth ? .infinity : nil)
                        .padding(.horizontal, fillsWidth ? 0 : 18)
                        .frame(minHeight: 34)
                        .background {
                            if on { Capsule().fill(Theme.segOn).matchedGeometryEffect(id: "thumb", in: thumb) }
                        }
                        .padding(.vertical, 5)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressStyle())
                .padding(.vertical, -5)
                .accessibilityAddTraits(on ? [.isSelected, .isButton] : .isButton)
            }
        }
        .padding(3)
        .glass()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(label)
    }
}

// MARK: Haptics

/// A light tap on selection-like actions (native feel; the web had none).
enum Haptics {
    static func tap() { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
    static func select() { UISelectionFeedbackGenerator().selectionChanged() }
    static func success() { UINotificationFeedbackGenerator().notificationOccurred(.success) }
}
