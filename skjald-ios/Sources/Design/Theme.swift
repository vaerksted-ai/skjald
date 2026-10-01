import SwiftUI
import UIKit

/// Skjald v5 "Night edition" tokens (frontend/src/app/globals.css is the source; the handoff in
/// design_handoff_skjald_v5/ wins on exact values). Dark is the default look, light is the override.
///
/// Colour has three jobs: the sunset gradient (primary action, recording), pink (live signal,
/// labels, warnings) and cyan (links, search). Everything else is the neutral ramp.
enum Theme {
    // MARK: Neutral ramp
    static let page = Color.dynamic(dark: 0x0E0D1C, light: 0xECE9F3)
    static let background = Color.dynamic(dark: 0x151328, light: 0xF7F5FB)
    static let foreground = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730)
    static let lede = Color.dynamic(dark: 0xD9D3E6, light: 0x2C2745)
    static let muted = Color.dynamic(dark: 0xA9A3BC, light: 0x5E5878)
    /// Secondary text at 5:1 contrast (v5.1). 12 pt minimum.
    static let dim = Color.dynamic(dark: 0x9189B0, light: 0x6A6484)
    static let dimmer = Color.dynamic(dark: 0x4A4466, light: 0xB9B4CC)
    /// Raised surface (sheets, cards), opaque.
    static let surface = Color.dynamic(dark: 0x1E1B34, light: 0xFFFFFF)

    // MARK: Accents
    static let pink = Color.dynamic(dark: 0xFF4FA3, light: 0xE0348A)
    static let cyan = Color.dynamic(dark: 0x5CE6FF, light: 0x0B93B5)

    // MARK: Hairlines and glass
    static let rule = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.10)
    static let border = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.20)
    static let glass = Color.dynamic(dark: 0xF3EEF6, light: 0xFFFFFF, alpha: 0.08, lightAlpha: 0.60)

    // MARK: Gradients
    /// Primary action and recording.
    static let sunset = LinearGradient(
        colors: [Color(hex: 0xFF8A5B), Color(hex: 0xFF4FA3), Color(hex: 0x7A4BFF)],
        startPoint: .topLeading, endPoint: .bottomTrailing
    )
    static let sunsetDeep = LinearGradient(
        colors: [Color(hex: 0xB8336E), Color(hex: 0x7A2E8F), Color(hex: 0x3D2A8F)],
        startPoint: .top, endPoint: .bottom
    )

    // MARK: Type
    // The handoff uses Schibsted Grotesk, Source Serif 4 and JetBrains Mono. They are not bundled
    // yet, so these fall back to the system faces; swap the bodies here when the fonts are added.
    static func body(_ size: CGFloat = 17, weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .default)
    }
    static func serif(_ size: CGFloat = 17, weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .serif)
    }
    static func mono(_ size: CGFloat = 12, weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }

    // MARK: Metrics
    enum Radius {
        static let card: CGFloat = 16
        static let sheet: CGFloat = 28
        static let pill: CGFloat = 999
    }
}

extension Color {
    init(hex: UInt32, alpha: Double = 1) {
        self.init(
            .sRGB,
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255,
            opacity: alpha
        )
    }

    /// A colour that follows the system appearance (and so the app's theme setting).
    static func dynamic(dark: UInt32, light: UInt32, alpha: Double = 1, lightAlpha: Double? = nil) -> Color {
        Color(UIColor { traits in
            let isDark = traits.userInterfaceStyle != .light
            let hex = isDark ? dark : light
            let a = isDark ? alpha : (lightAlpha ?? alpha)
            return UIColor(
                red: CGFloat((hex >> 16) & 0xFF) / 255,
                green: CGFloat((hex >> 8) & 0xFF) / 255,
                blue: CGFloat(hex & 0xFF) / 255,
                alpha: a
            )
        })
    }
}
