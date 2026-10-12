import SwiftUI

/// Small building blocks the recording and processing screens use. Tokens: `Design/Theme.swift`; glass: `Design/Glass.swift` (T-08).

/// `font-mono text-eyebrow uppercase`: 12 px mono, 0.14em, upper case.
struct EyebrowText: View {
    let text: String
    var color: Color = Theme.pink
    var tracking: CGFloat = Theme.eyebrowTracking

    var body: some View {
        Text(text.uppercased())
            .font(Theme.mono(12))
            .tracking(tracking)
            .foregroundStyle(color)
    }
}

/// A pulsing dot for recording states (`animate-blip`: 1.6 s, opacity 1 to .25).
struct BlipDot: View {
    var color: Color = Theme.onSunset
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
                .glass(Capsule())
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
                .foregroundStyle(enabled ? Theme.onSunset : Theme.dim)
                .padding(.horizontal, fillsWidth ? 0 : 36)
                .frame(maxWidth: fillsWidth ? .infinity : nil)
                .frame(height: 56)
                .background(
                    Capsule().fill(enabled ? AnyShapeStyle(Theme.sunset) : AnyShapeStyle(Theme.foreground.opacity(0.08)))
                )
                .shadow(color: enabled ? Theme.pillShadow : .clear, radius: 15, y: 10)
        }
        .buttonStyle(PressScaleStyle(scale: 0.98))
        .disabled(!enabled)
    }
}
