import SwiftUI

// The pieces the first-run screens are drawn from, translated from
// frontend/src/components/onboarding/shared (styles.ts, OnboardingProgress.tsx) and the global
// utility classes they use (glass, press, bg-sunset, font-mono text-eyebrow).
//
// Token notes, since Theme.swift is owned by the home workstream: `track` and `ruleLine` are
// defined here with the web's values (--track, border-t 1 px of --rule).

extension Color {
    /// `--track`: the empty part of a progress bar.
    static let onboardingTrack = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.12, lightAlpha: 0.10)
}

/// `font-mono text-eyebrow uppercase`: 12 px, letter-spacing 0.14em.
struct EyebrowStyle: ViewModifier {
    var color: Color = Theme.dim

    func body(content: Content) -> some View {
        content
            .font(Theme.mono(12))
            .tracking(12 * 0.14)
            .textCase(.uppercase)
            .foregroundStyle(color)
    }
}

extension View {
    func eyebrow(_ color: Color = Theme.dim) -> some View { modifier(EyebrowStyle(color: color)) }

    /// CSS `line-height: <multiple>` on text of `size`: SwiftUI's `lineSpacing` is the extra space
    /// between lines, so subtract the face's natural 1.2 em. (A guess until the real fonts are
    /// measured on device.)
    func lineHeight(_ multiple: CGFloat, size: CGFloat) -> some View {
        lineSpacing(size * (multiple - 1.2))
    }
}

// MARK: - Glass

/// `.glass`: the 8% fill over a blur, a 0.5 pt edge and the inset highlight, as a pill (or `radius`).
struct OnboardingGlass: ViewModifier {
    var radius: CGFloat? = nil

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius ?? 999, style: .continuous)
        content
            .background(.ultraThinMaterial, in: shape)
            .background(shape.fill(Theme.glass))
            .overlay(shape.strokeBorder(Theme.border, lineWidth: 0.5))
    }
}

extension View {
    func onboardingGlass(radius: CGFloat? = nil) -> some View { modifier(OnboardingGlass(radius: radius)) }
}

// MARK: - Buttons

/// PRIMARY_BUTTON: the sunset pill, 56 pt, white 16/600, pink glow; 50% when disabled; presses to 0.97.
struct OnboardingPrimaryButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Theme.body(16, weight: .semibold))
            .foregroundStyle(Color.white)
            .padding(.horizontal, 24)
            .frame(height: 56)
            .background(Capsule().fill(Theme.sunset))
            .overlay(
                Capsule().strokeBorder(
                    LinearGradient(colors: [Color.white.opacity(0.24), .clear], startPoint: .top, endPoint: .center),
                    lineWidth: 1
                )
            )
            .shadow(color: Theme.pink.opacity(0.3), radius: 17, x: 0, y: 14)
            .opacity(isEnabled ? 1 : 0.5)
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// SECONDARY_BUTTON: the glass pill beside it ("Not now"), 56 pt, 15/600.
struct OnboardingSecondaryButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Theme.body(15, weight: .semibold))
            .foregroundStyle(Theme.foreground)
            .padding(.horizontal, 20)
            .frame(height: 56)
            .onboardingGlass()
            .opacity(isEnabled ? 1 : 0.5)
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// The glass pill with cyan text for a row's action (RowButton in components/settings/rows.tsx).
struct OnboardingRowButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Theme.body(13, weight: .semibold))
            .foregroundStyle(Theme.cyan)
            .padding(.horizontal, 15)
            .padding(.vertical, 8)
            .onboardingGlass()
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// The 14 px ring that spins inside a busy primary button (`animate-spinner`, border 2.4, right edge clear).
struct OnboardingSpinner: View {
    @State private var spinning = false

    var body: some View {
        Circle()
            .trim(from: 0, to: 0.75)
            .stroke(Color.white, style: StrokeStyle(lineWidth: 2.4, lineCap: .butt))
            .frame(width: 14, height: 14)
            .rotationEffect(.degrees(spinning ? 360 : 0))
            .animation(.linear(duration: 0.8).repeatForever(autoreverses: false), value: spinning)
            .onAppear { spinning = true }
            .accessibilityHidden(true)
    }
}

// MARK: - Mark

/// The Skjald mark at 56 pt (components/brand/Logo.tsx, the Brand sheet's geometry for 56):
/// three white bars on the sunset disc.
struct OnboardingLogo: View {
    var size: CGFloat = 56

    var body: some View {
        HStack(spacing: 4.5) {
            Capsule().fill(Color.white).frame(width: 5, height: 17.4)
            Capsule().fill(Color.white).frame(width: 5, height: 29.4)
            Capsule().fill(Color.white).frame(width: 5, height: 17.4)
        }
        .frame(width: size, height: size)
        .background(
            Circle().fill(
                LinearGradient(
                    stops: [
                        .init(color: Color(hex: 0xFF8A5B), location: 0),
                        .init(color: Color(hex: 0xFF4FA3), location: 0.6),
                        .init(color: Color(hex: 0x7A4BFF), location: 1),
                    ],
                    startPoint: .topLeading, endPoint: .bottomTrailing
                )
            )
        )
        .accessibilityHidden(true)
    }
}

// MARK: - Points

/// The three numbered lines: a cyan mono number, then the text between hairline rules
/// (FIRST_RUN_POINT: `border-t border-rule py-[13px] text-[15px] text-ink-muted`, gap 14).
struct OnboardingPoints: View {
    let points: [FirstRun.WelcomePoint]

    var body: some View {
        VStack(spacing: 0) {
            ForEach(points, id: \.n) { point in
                VStack(spacing: 0) {
                    Rectangle().fill(Theme.rule).frame(height: 1)
                    HStack(alignment: .firstTextBaseline, spacing: 14) {
                        Text(point.n).eyebrow(Theme.cyan)
                        Text(point.text)
                            .font(Theme.body(15))
                            .foregroundStyle(Theme.muted)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .padding(.vertical, 13)
                }
            }
        }
    }
}

// MARK: - Progress bar on top

/// OnboardingProgress: `step` of `of`, a 4 pt track with the sunset fill and a mono count.
struct OnboardingProgressBar: View {
    let progress: FirstRun.OnboardingProgressLabel

    var body: some View {
        HStack(spacing: 12) {
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.onboardingTrack)
                    Capsule().fill(Theme.sunset)
                        .frame(width: geo.size.width * CGFloat(progress.step) / CGFloat(progress.of))
                }
            }
            .frame(height: 4)
            Text(progress.label).eyebrow()
        }
        .frame(maxWidth: 520)
        .animation(.easeInOut(duration: 0.3), value: progress.step)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Setup progress")
        .accessibilityValue(progress.label)
    }
}

// MARK: - Toast

/// The error card (sonner, `glass-sheet` rounded-2xl, pink hairline for an error).
struct OnboardingToastView: View {
    let toast: OnboardingToast

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: "xmark.circle")
                .font(.system(size: 16, weight: .regular))
                .foregroundStyle(Theme.pink)
                .padding(.top, 2)
            VStack(alignment: .leading, spacing: 2) {
                Text(toast.title)
                    .font(Theme.body(15, weight: .semibold))
                    .foregroundStyle(Theme.foreground)
                if let description = toast.description {
                    Text(description)
                        .font(Theme.body(13.5))
                        .foregroundStyle(Theme.muted)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(Theme.surface.opacity(0.8)))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Theme.pink.opacity(0.6), lineWidth: 0.5))
        .shadow(color: Color.black.opacity(0.25), radius: 12, x: 0, y: 8)
        .accessibilityElement(children: .combine)
    }
}
