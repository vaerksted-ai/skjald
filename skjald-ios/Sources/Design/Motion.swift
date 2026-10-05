import SwiftUI

/// The v5 motion vocabulary (tailwind.config.js `animation`, globals.css keyframes). Each is under
/// 900 ms except the loops. Reduce Motion swaps every one of them for a 200 ms fade (README);
/// looping ones (blip, spin, glow) stop instead.
enum Motion {
    /// `cubic-bezier(.2,.8,.2,1)`: sheets and CRT-on.
    static let sheetCurve = Animation.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.3)
    static let fade = Animation.easeInOut(duration: 0.25)
    static let rise = Animation.easeInOut(duration: 0.25)
    static let slideIn = Animation.easeInOut(duration: 0.22)
    static let crt = Animation.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.55)
    static let scan = Animation.easeOut(duration: 0.8).delay(0.25)
    static let ripple = Animation.easeOut(duration: 0.9)
    /// `tracking 2.4s linear infinite`.
    static let tracking = Animation.linear(duration: 2.4).repeatForever(autoreverses: false)
    /// `spin-reel 2.6s linear infinite`; `spinner .8s linear infinite`.
    static let spinReel = Animation.linear(duration: 2.6).repeatForever(autoreverses: false)
    static let spinner = Animation.linear(duration: 0.8).repeatForever(autoreverses: false)
    /// `blip 1.6s ease-in-out infinite` (1 -> .25 -> 1).
    static let blip = Animation.easeInOut(duration: 0.8).repeatForever(autoreverses: true)
    /// `glow 3.2s ease-in-out infinite` (the Record key breathes).
    static let glow = Animation.easeInOut(duration: 1.6).repeatForever(autoreverses: true)
    /// The 200 ms fade that stands in for every motion under Reduce Motion.
    static let reduced = Animation.easeInOut(duration: 0.2)
    /// Press feedback: `.press` is `transition: transform .12s ease`, scale .97.
    static let press = Animation.easeInOut(duration: 0.12)
}

/// `animate-blip`: opacity 1 <-> .25. Static under Reduce Motion.
private struct Blip: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var on = false
    func body(content: Content) -> some View {
        content
            .opacity(reduceMotion || !on ? 1 : 0.25)
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(Motion.blip) { on = true }
            }
    }
}

/// `animate-spinner` / `animate-spin-reel`. Static under Reduce Motion.
private struct Spin: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let animation: Animation
    @State private var angle = 0.0
    func body(content: Content) -> some View {
        content
            .rotationEffect(.degrees(angle))
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(animation) { angle = 360 }
            }
    }
}

/// `animate-glow`: the pink glow shadow of the Record key, 0 10 30 .35 <-> 0 10 40 .6. Static
/// under Reduce Motion.
private struct Glow: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var on = false
    func body(content: Content) -> some View {
        content
            .shadow(color: Color(hex: 0xFF4FA3, alpha: reduceMotion || !on ? 0.35 : 0.6), radius: reduceMotion || !on ? 15 : 20, x: 0, y: 10)
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(Motion.glow) { on = true }
            }
    }
}

/// `animate-fade`, `animate-rise`, `animate-slidein`: entrance. Under Reduce Motion: 200 ms fade only.
private struct Entrance: ViewModifier {
    enum Kind { case fade, rise, slideIn }
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let kind: Kind
    @State private var shown = false

    func body(content: Content) -> some View {
        content
            .opacity(shown ? 1 : 0)
            .offset(x: reduceMotion || shown || kind != .slideIn ? 0 : 24, y: reduceMotion || shown || kind != .rise ? 0 : 14)
            .onAppear {
                withAnimation(reduceMotion ? Motion.reduced : (kind == .slideIn ? Motion.slideIn : Motion.fade)) { shown = true }
                // Safety net: whatever happens to the animation (a transaction cancelled by a
                // re-render, a view re-used mid-fade), the content must never stay invisible.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { if !shown { shown = true } }
            }
    }
}

/// `animate-crt`: scaleY .006 / scaleX 1.08 at .7 opacity -> 1.02 / 1.01 at 45 % -> none, .55 s.
/// Two chained animations (SwiftUI 16 has no keyframes). Under Reduce Motion: 200 ms fade.
private struct CRTOn: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var phase = 0
    func body(content: Content) -> some View {
        content
            .scaleEffect(x: reduceMotion ? 1 : (phase == 0 ? 1.08 : (phase == 1 ? 1.01 : 1)),
                         y: reduceMotion ? 1 : (phase == 0 ? 0.006 : (phase == 1 ? 1.02 : 1)))
            .opacity(phase == 0 ? 0.7 : 1)
            .onAppear {
                if reduceMotion { withAnimation(Motion.reduced) { phase = 2 }; return }
                withAnimation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.25)) { phase = 1 }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                    withAnimation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.3)) { phase = 2 }
                }
            }
    }
}

/// `ripple`: scale .3 -> 3, opacity .95 -> 0 in .9 s (the marker ring). Under Reduce Motion the
/// ring just fades in over 200 ms and stays, as on the web.
struct RippleRing: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var color: Color = Theme.pink
    var size: CGFloat = 28
    @State private var go = false

    var body: some View {
        Circle()
            .strokeBorder(color, lineWidth: 1.5)
            .frame(width: size, height: size)
            .scaleEffect(reduceMotion ? 1 : (go ? 3 : 0.3))
            .opacity(reduceMotion ? (go ? 1 : 0) : (go ? 0 : 0.95))
            .onAppear { withAnimation(reduceMotion ? Motion.reduced : Motion.ripple) { go = true } }
    }
}

/// Press feedback (README "Motion": scale .96-.99): `.press` = scale .97 over .12 s; none under
/// Reduce Motion. Use on any tappable that is not a plain row.
struct PressStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var scale: CGFloat = 0.97
    var dimsTo: Double? = nil

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? scale : 1)
            .opacity(configuration.isPressed ? (dimsTo ?? 1) : 1)
            .animation(Motion.press, value: configuration.isPressed)
    }
}

/// A row tap (`active:opacity-55`).
struct RowPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.55 : 1)
            .animation(.easeOut(duration: 0.1), value: configuration.isPressed)
            .contentShape(Rectangle())
    }
}

extension View {
    func blipping() -> some View { modifier(Blip()) }
    func spinning(reel: Bool = false) -> some View { modifier(Spin(animation: reel ? Motion.spinReel : Motion.spinner)) }
    func glowing() -> some View { modifier(Glow()) }
    func fadeInOnAppear() -> some View { modifier(Entrance(kind: .fade)) }
    func riseOnAppear() -> some View { modifier(Entrance(kind: .rise)) }
    func slideInOnAppear() -> some View { modifier(Entrance(kind: .slideIn)) }
    func crtOn() -> some View { modifier(CRTOn()) }
}
