import SwiftUI
import UIKit

/// The theme setting: System / Dark / Light (components/ThemeProvider.tsx). Dark is the default look
/// and System follows the phone. The web keeps the choice in the core (`get/set_theme_preference`) and
/// caches it for first paint; natively it lives in UserDefaults under the same cache key until the
/// settings workstream moves it into the core. Settings > General > Theme sets `ThemeSettings.shared.preference`.
enum ThemePreference: String, CaseIterable, Identifiable {
    case system, dark, light
    var id: String { rawValue }

    var title: String {
        switch self {
        case .system: return "System"
        case .dark: return "Dark"
        case .light: return "Light"
        }
    }

    /// nil follows the system; the tokens (`Color.dynamic`) treat "unspecified" as dark.
    var colorScheme: ColorScheme? {
        switch self {
        case .system: return nil
        case .dark: return .dark
        case .light: return .light
        }
    }
}

@MainActor
final class ThemeSettings: ObservableObject {
    static let shared = ThemeSettings()
    private static let key = "skjald.theme"

    @Published var preference: ThemePreference {
        didSet { UserDefaults.standard.set(preference.rawValue, forKey: Self.key) }
    }

    init() {
        preference = UserDefaults.standard.string(forKey: Self.key).flatMap(ThemePreference.init(rawValue:)) ?? .system
    }
}

/// The app shell: the ground colour, the theme, and the one navigation stack Home owns.
/// (components/ios/IosShell.tsx). The iPhone has no sidebar; Record lives in Home's floating pill.
struct AppShell: View {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var theme = ThemeSettings.shared
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        // iPad (regular width): the split shell (Features/Desk). iPhone: Home with its own stack, unchanged.
        Group {
            if sizeClass == .regular { DeskShell() } else { HomeScreen() }
        }
            .background(Theme.background.ignoresSafeArea())
            .preferredColorScheme(theme.preference.colorScheme)
            // The dark ground shows behind the launch transition and any overscroll.
            .tint(Theme.cyan)
            .task { await store.load() }
    }
}

/// Keeps the interactive swipe-back working on screens that hide the system navigation bar (every
/// screen draws its own header, as on the web): UIKit disables the edge-swipe when the bar is hidden
/// unless the pop gesture's delegate lets it begin.
extension UINavigationController: @retroactive UIGestureRecognizerDelegate {
    open override func viewDidLoad() {
        super.viewDidLoad()
        interactivePopGestureRecognizer?.delegate = self
    }

    public func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        viewControllers.count > 1
    }
}
