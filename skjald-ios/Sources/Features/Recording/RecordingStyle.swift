import SwiftUI

/// Tokens and small building blocks the recording and processing screens use that `Theme` does not
/// carry yet. Defined locally (and under their own names) so they cannot collide with the home
/// workstream's Design files; values are `frontend/src/app/globals.css`.
enum RecordingTokens {
    /// `--hairline`: rule over the background, opaque.
    static let hairline = Color.dynamic(dark: 0x2B293D, light: 0xE1DFE7)
    /// `--seg-on`.
    static let segOn = Color.dynamic(dark: 0xF3EEF6, light: 0xFFFFFF, alpha: 0.16, lightAlpha: 0.95)
    /// `--sheet`: the glass sheet's fill.
    static let sheetFill = Color.dynamic(dark: 0x1E1B34, light: 0xF7F5FB, alpha: 0.80, lightAlpha: 0.82)
    /// Pure white on the sunset gradients (`on-sunset`).
    static let onSunset = Color.white
    /// `shadow-pill`: 0 10px 30px rgba(255,79,163,.35).
    static let pillShadow = Color(hex: 0xFF4FA3, alpha: 0.35)
    /// `tracking-[0.14em]` of the 12 px eyebrow.
    static let eyebrowTracking: CGFloat = 12 * 0.14
}

extension View {
    /// `.glass` (pill by default): the 8 % fill, a 0.5 px edge. The backdrop blur is left out: the
    /// screens that use it sit on flat grounds, where it changes nothing visible.
    func recordingGlass<S: Shape>(_ shape: S) -> some View {
        background(shape.fill(Theme.glass))
            .overlay(shape.stroke(Theme.border, lineWidth: 0.5))
    }

    /// `.glass-sheet`: the sheet fill, the glass edge.
    func recordingGlassSheet<S: Shape>(_ shape: S) -> some View {
        background(shape.fill(RecordingTokens.sheetFill))
            .overlay(shape.stroke(Theme.border, lineWidth: 0.5))
    }
}

/// `font-mono text-eyebrow uppercase`: 12 px mono, 0.14em, upper case.
struct EyebrowText: View {
    let text: String
    var color: Color = Theme.pink
    var tracking: CGFloat = RecordingTokens.eyebrowTracking

    var body: some View {
        Text(text.uppercased())
            .font(Theme.mono(12))
            .tracking(tracking)
            .foregroundStyle(color)
    }
}

/// A pulsing dot for recording states (`animate-blip`: 1.6 s, opacity 1 to .25).
struct BlipDot: View {
    var color: Color = RecordingTokens.onSunset
    var pulsing = true
    @State private var dim = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: 8, height: 8)
            .opacity(pulsing && !reduceMotion && dim ? 0.25 : 1)
            .onAppear { restart() }
            .onChange(of: pulsing) { _ in restart() }
            .accessibilityHidden(true)
    }

    private func restart() {
        dim = false
        guard pulsing, !reduceMotion else { return }
        withAnimation(.easeInOut(duration: 0.8).repeatForever(autoreverses: true)) { dim = true }
    }
}

/// The glass button beside the sunset one: "Read 31 min", "Not now".
struct GlassTextButton: View {
    let label: String
    var dimmed = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(Theme.body(15, weight: .semibold))
                .foregroundStyle(Theme.foreground)
                .padding(.horizontal, 22)
                .frame(height: 56)
                .recordingGlass(Capsule())
                .opacity(dimmed ? 0.5 : 1)
        }
        .buttonStyle(PressScaleStyle(scale: 0.98))
    }
}

/// `active:scale-[0.98]`.
struct PressScaleStyle: ButtonStyle {
    var scale: CGFloat = 0.98

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? scale : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// The sunset button: the one primary action (`h-14 rounded-full bg-sunset text-[16px] font-semibold`).
struct SunsetTextButton: View {
    let label: String
    var enabled = true
    var fillsWidth = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(Theme.body(16, weight: .semibold))
                .foregroundStyle(enabled ? RecordingTokens.onSunset : Theme.dim)
                .padding(.horizontal, fillsWidth ? 0 : 36)
                .frame(maxWidth: fillsWidth ? .infinity : nil)
                .frame(height: 56)
                .background(
                    Capsule().fill(enabled ? AnyShapeStyle(Theme.sunsetDeep) : AnyShapeStyle(Theme.foreground.opacity(0.08)))
                )
                .shadow(color: enabled ? RecordingTokens.pillShadow : .clear, radius: 15, y: 10)
        }
        .buttonStyle(PressScaleStyle(scale: 0.98))
        .disabled(!enabled)
    }
}
