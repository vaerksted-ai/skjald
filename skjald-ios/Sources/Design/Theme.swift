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

    // MARK: More README tokens (both themes; globals.css `:root` / `:root.light`)
    static let segOn = Color.dynamic(dark: 0xF3EEF6, light: 0xFFFFFF, alpha: 0.16, lightAlpha: 0.95)
    static let track = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.12, lightAlpha: 0.10)
    static let sheet = Color.dynamic(dark: 0x1E1B34, light: 0xF7F5FB, alpha: 0.80, lightAlpha: 0.82)
    static let scrim = Color.dynamic(dark: 0x0E0D1C, light: 0x1B1730, alpha: 0.50, lightAlpha: 0.25)
    static let sheen = Color.dynamic(dark: 0xFFFFFF, light: 0xFFFFFF, alpha: 0.18, lightAlpha: 0.95)
    static let hover = Color.dynamic(dark: 0xFFFFFF, light: 0x1B1730, alpha: 0.08, lightAlpha: 0.06)
    /// Scroll-edge fade ends: `--bg-a` (96 %) and `--bg-0` (clear), over the app background.
    static let bgA = Color.dynamic(dark: 0x151328, light: 0xF7F5FB, alpha: 0.96)
    static let bg0 = Color.dynamic(dark: 0x151328, light: 0xF7F5FB, alpha: 0)
    static let grab = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.25, lightAlpha: 0.20)
    static let shadow = Color.dynamic(dark: 0x0E0D1C, light: 0x1B1730, alpha: 0.50, lightAlpha: 0.18)
    static let pinkBorder = Color.dynamic(dark: 0xFF4FA3, light: 0xE0348A, alpha: 0.55, lightAlpha: 0.50)
    static let pinkFill = Color.dynamic(dark: 0xFF4FA3, light: 0xE0348A, alpha: 0.10, lightAlpha: 0.08)
    static let pinkFill2 = Color.dynamic(dark: 0xFF4FA3, light: 0xE0348A, alpha: 0.20, lightAlpha: 0.16)
    static let cyanBorder = Color.dynamic(dark: 0x5CE6FF, light: 0x0B93B5, alpha: 0.50)
    static let cyanFill = Color.dynamic(dark: 0x5CE6FF, light: 0x0B93B5, alpha: 0.06)
    /// `--glass-border` / `--glass-edge`: the 0.5 pt edge of every glass surface.
    static let glassBorder = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.20, lightAlpha: 0.14)
    /// Opaque fills used when Reduce Transparency is on (alpha .92, README).
    static let glassOpaque = Color.dynamic(dark: 0x1E1B34, light: 0xFFFFFF, alpha: 0.92)
    static let sheetOpaque = Color.dynamic(dark: 0x1E1B34, light: 0xF7F5FB, alpha: 0.92)
    /// v4 aliases the web still uses.
    static let surface2 = Color.dynamic(dark: 0x26224A, light: 0xE4E0EE)
    static let lift = Color.dynamic(dark: 0x2C284A, light: 0xFFFFFF)
    static let inkFaint = Color.dynamic(dark: 0x6F6890, light: 0x8A84A3)
    /// `text-on-sunset`: white on the sunset gradient.
    static let onSunset = Color.white
    /// shadcn success (142 76% 36%) and warning (32 95% 44%), the same in both themes.
    static let success = Color(hex: 0x16A34A)
    static let warning = Color(hex: 0xDB7706)
    /// `--lift` at .8 (a raised field's fill; `lift` above is the opaque one).
    static let liftField = Color.dynamic(dark: 0x2C284A, light: 0xFFFFFF, alpha: 0.8)
    /// `--hairline`, opaque rule over the page, as the Session sheets draw it.
    static let hairlineSolid = Color.dynamic(dark: 0x2B293D, light: 0xD9D5E6)
    /// `--hairline` as the recording and processing screens draw it (light differs from `hairlineSolid`; kept as shipped).
    static let hairlineSolidRecording = Color.dynamic(dark: 0x2B293D, light: 0xE1DFE7)
    /// `bg-[#7A4BFF]`, the second dot colour on "Who spoke".
    static let violet = Color(hex: 0x7A4BFF)
    /// `bg-signal/5`, `border-signal/[0.28]` (uncertain-word box) and `bg-pink/[0.06]` (a flagged row).
    static let pinkWash = pink.opacity(0.05)
    static let pinkEdge = pink.opacity(0.28)
    static let pinkRow = pink.opacity(0.06)
    /// `shadow-pill`: 0 10px 30px rgba(255,79,163,.35).
    static let pillShadow = Color(hex: 0xFF4FA3, alpha: 0.35)
    /// `tracking-[0.14em]` of the 12 px eyebrow.
    static let eyebrowTracking: CGFloat = 12 * 0.14
    /// Destructive is pink.
    static var destructive: Color { pink }

    // MARK: Gradients
    /// Primary action and recording: 135deg, #FF8A5B 0%, pink 60%, #7A4BFF 100%.
    static let sunset = LinearGradient(
        stops: [
            .init(color: Color(hex: 0xFF8A5B), location: 0),
            .init(color: Color(hex: 0xFF4FA3), location: 0.6),
            .init(color: Color(hex: 0x7A4BFF), location: 1),
        ],
        startPoint: .topLeading, endPoint: .bottomTrailing
    )
    /// 160deg, #B8336E 0%, #7A2E8F 55%, #3D2A8F 100%.
    static let sunsetDeep = LinearGradient(
        stops: [
            .init(color: Color(hex: 0xB8336E), location: 0),
            .init(color: Color(hex: 0x7A2E8F), location: 0.55),
            .init(color: Color(hex: 0x3D2A8F), location: 1),
        ],
        startPoint: UnitPoint(x: 0.34, y: 0), endPoint: UnitPoint(x: 0.66, y: 1)
    )

    // MARK: Type
    // Schibsted Grotesk (UI), Source Serif 4 (italic lines, outcome prose) and JetBrains Mono
    // (labels), converted from the web app's woff2 into Resources/Fonts (scripts/convert-fonts.py)
    // and registered at launch by `FontRegistry`. Sizes are design points that scale with Dynamic
    // Type (T-04): `TypeScale.style(forSize:)` picks the text style each size is relative to.
    // `scales: false` is for graphics (the recording timer). If a font file is missing the system
    // face is used instead, as the matching text style (so it scales too, at the style's size).
    static func body(_ size: CGFloat = 17, weight: Font.Weight = .regular, scales: Bool = true) -> Font {
        let name: String
        switch weight {
        case .bold, .heavy, .black: name = "SchibstedGrotesk-Bold"
        case .semibold: name = "SchibstedGrotesk-SemiBold"
        case .medium: name = "SchibstedGrotesk-Medium"
        default: name = "SchibstedGrotesk-Regular"
        }
        return scaled(name, size, scales, weight, .default)
    }
    static func serif(_ size: CGFloat = 17, weight: Font.Weight = .regular, scales: Bool = true) -> Font {
        let name: String
        switch weight {
        case .semibold, .bold, .heavy, .black: name = "SourceSerif4-SemiBold"
        case .medium: name = "SourceSerif4-Medium"
        default: name = "SourceSerif4-Regular"
        }
        return scaled(name, size, scales, weight, .serif)
    }
    /// Source Serif 4 Italic (the italic lines: Processing's line, quotes).
    static func serifItalic(_ size: CGFloat = 17, scales: Bool = true) -> Font {
        scaled("SourceSerif4-Italic", size, scales, .regular, .serif, italic: true)
    }

    private static func scaled(_ name: String, _ size: CGFloat, _ scales: Bool, _ weight: Font.Weight,
                               _ design: Font.Design, italic: Bool = false) -> Font {
        let font: Font
        if FontRegistry.has(name) {
            font = scales ? .custom(name, size: size, relativeTo: TypeScale.style(forSize: size))
                          : .custom(name, fixedSize: size)
        } else if scales {
            font = .system(TypeScale.style(forSize: size), design: design).weight(weight)
        } else {
            font = .system(size: size, weight: weight, design: design)
        }
        return italic ? font.italic() : font
    }
    static func mono(_ size: CGFloat = 12, weight: Font.Weight = .regular, scales: Bool = true) -> Font {
        let name: String
        switch weight {
        case .medium, .semibold, .bold, .heavy, .black: name = "JetBrainsMono-Medium"
        default: name = "JetBrainsMono-Regular"
        }
        return scaled(name, size, scales, weight, .monospaced)
    }

    /// Tailwind `tracking-*` is in em; SwiftUI wants points.
    static func tracking(_ em: CGFloat, size: CGFloat) -> CGFloat { em * size }

    /// tailwind.config.js `fontSize` presets. Apply with `.text(.rowTitle)`.
    enum TextStyle {
        case eyebrow, meta, rowTitle, rowTitleSm, pageTitle, sessionTitle, sessionTitlePhone
        case dialogTitle, dialogTitleLg, onboarding, onboardingPhone, outcome, announcement, timer, timerPhone

        /// size, tracking (em), weight, line-height multiple (nil = font default), mono label?
        var spec: (size: CGFloat, em: CGFloat, weight: Font.Weight, lineHeight: CGFloat?, mono: Bool) {
            switch self {
            case .eyebrow: return (12, 0.14, .regular, nil, true)
            case .meta: return (12, 0.06, .regular, nil, true)
            case .rowTitle: return (16, -0.01, .semibold, nil, false)
            case .rowTitleSm: return (14.5, -0.01, .semibold, nil, false)
            case .pageTitle: return (30, -0.025, .bold, nil, false)
            case .sessionTitle: return (34, -0.032, .bold, 1.1, false)
            case .sessionTitlePhone: return (28, -0.032, .bold, 1.1, false)
            case .dialogTitle: return (23, -0.03, .bold, nil, false)
            case .dialogTitleLg: return (28, -0.03, .bold, nil, false)
            case .onboarding: return (52, -0.04, .bold, nil, false)
            case .onboardingPhone: return (36, -0.04, .bold, nil, false)
            case .outcome: return (21, 0, .regular, 1.5, false)
            case .announcement: return (22, 0, .regular, 1.4, false)
            case .timer: return (80, 0, .semibold, nil, true)
            case .timerPhone: return (60, 0, .semibold, nil, true)
            }
        }

        var font: Font {
            let s = spec
            let scales = !(self == .timer || self == .timerPhone)
            return s.mono ? Theme.mono(s.size, weight: s.weight, scales: scales) : Theme.body(s.size, weight: s.weight, scales: scales)
        }
    }

    // MARK: Metrics
    /// tailwind.config.js `borderRadius` plus the README radii.
    enum Radius {
        static let badge: CGFloat = 5
        static let icon: CGFloat = 10
        static let button: CGFloat = 12
        static let field: CGFloat = 14
        /// README: 16 for cards and settings groups (kept from the scaffold).
        static let card: CGFloat = 16
        /// Tailwind's `rounded-card` is 18, `rounded-card-lg`/`dialog`/`panel` 22, `rounded-sheet` 30.
        static let cardTailwind: CGFloat = 18
        static let cardLg: CGFloat = 22
        static let dialog: CGFloat = 22
        static let panel: CGFloat = 22
        static let sheet: CGFloat = 28
        static let sheetTailwind: CGFloat = 30
        static let pill: CGFloat = 999
    }

    /// Tailwind `border` is 1 px = 1 pt; `border-[0.5px]` is half a point.
    static let hairline: CGFloat = 1
    static let halfHairline: CGFloat = 0.5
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

/// Registers the bundled TTFs with Core Text once (the generated Info.plist has no UIAppFonts, so
/// this does what that key would). Called from `SkjaldApp.init` and lazily by `has(_:)`.
enum FontRegistry {
    private static var registered = false
    private static let lock = NSLock()

    static func ensure() {
        lock.lock(); defer { lock.unlock() }
        guard !registered else { return }
        registered = true
        var urls = Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: nil) ?? []
        urls += Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: "Fonts") ?? []
        guard !urls.isEmpty else { return }
        CTFontManagerRegisterFontURLs(urls as CFArray, .process, true, nil)
    }

    /// Whether a face with this PostScript name is available.
    static func has(_ postScriptName: String) -> Bool {
        ensure()
        return UIFont(name: postScriptName, size: 12) != nil
    }
}
