import SwiftUI

/// `components/brand/Logo.tsx`: three white bars on a disc. Geometry is the Brand sheet's at
/// 120 / 56 / 32 / 16 pt and interpolated linearly by size in between, exactly as `logoGeometry`.
struct LogoGeometry {
    var bar: CGFloat, gap: CGFloat, side: CGFloat, centre: CGFloat

    private static let reference: [(size: CGFloat, g: LogoGeometry)] = [
        (16, LogoGeometry(bar: 1.5, gap: 1.5, side: 5, centre: 8.4)),
        (32, LogoGeometry(bar: 3, gap: 2.7, side: 9.9, centre: 16.8)),
        (56, LogoGeometry(bar: 5, gap: 4.5, side: 17.4, centre: 29.4)),
        (120, LogoGeometry(bar: 10, gap: 9, side: 37.2, centre: 63)),
    ]

    static func forSize(_ size: CGFloat) -> LogoGeometry {
        if let exact = reference.first(where: { $0.size == size }) { return exact.g }
        let lo = reference.last(where: { $0.size < size }) ?? reference[0]
        let hi = reference.first(where: { $0.size > size }) ?? reference[reference.count - 1]
        let t: CGFloat = lo.size == hi.size ? 0 : min(1, max(0, (size - lo.size) / (hi.size - lo.size)))
        func at(_ k: KeyPath<LogoGeometry, CGFloat>) -> CGFloat {
            let a = lo.g[keyPath: k] / lo.size, b = hi.g[keyPath: k] / hi.size
            return (a + (b - a) * t) * size
        }
        return LogoGeometry(bar: at(\.bar), gap: at(\.gap), side: at(\.side), centre: at(\.centre))
    }
}

struct Logo: View {
    enum Variant { case sunset, ink, outline, onSunset }
    var size: CGFloat = 32
    var variant: Variant = .sunset
    /// Drop the glow the large sunset disc carries.
    var flat = false

    var body: some View {
        let g = LogoGeometry.forSize(size)
        let barColor: Color = {
            switch variant {
            case .sunset, .ink: return .white
            case .outline: return Color(hex: 0xF3EEF6)
            case .onSunset: return Color(hex: 0xB8336E)
            }
        }()
        let centreColor: Color = variant == .ink ? Color(hex: 0xFF4FA3) : barColor

        HStack(spacing: g.gap) {
            Capsule().fill(barColor).frame(width: g.bar, height: g.side)
            Capsule().fill(centreColor).frame(width: g.bar, height: g.centre)
            Capsule().fill(barColor).frame(width: g.bar, height: g.side)
        }
        .frame(width: size, height: size)
        .background {
            switch variant {
            case .sunset: Circle().fill(Theme.sunset)
            case .ink: Circle().fill(Color(hex: 0x1B1730))
            case .outline: Circle().strokeBorder(Color(hex: 0xF3EEF6), lineWidth: max(1, size * 0.05))
            case .onSunset: Circle().fill(Color.white)
            }
        }
        .shadow(color: variant == .sunset && !flat && size >= 96 ? Color(hex: 0xFF4FA3, alpha: 0.35) : .clear, radius: 25, x: 0, y: 20)
        .accessibilityHidden(true)
    }
}

/// Mark plus the wordmark: Schibsted Grotesk 700, lowercase after the S. Tracking is -0.045em from
/// 56 pt up, -0.04em from 32, else -0.035em (`wordmarkTracking`). Gap between mark and word is size * .375.
struct Wordmark: View {
    var size: CGFloat = 32
    var variant: Logo.Variant = .sunset

    static func tracking(for size: CGFloat) -> CGFloat {
        if size >= 56 { return -0.045 }
        if size >= 32 { return -0.04 }
        return -0.035
    }

    var body: some View {
        HStack(spacing: size * 0.375) {
            Logo(size: size, variant: variant, flat: true)
            Text("Skjald")
                .font(Theme.body(size, weight: .bold))
                .tracking(Wordmark.tracking(for: size) * size)
                .foregroundStyle(Theme.foreground)
                .lineLimit(1)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Skjald")
    }
}
