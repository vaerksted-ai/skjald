import SwiftUI

/// Every screen the app can push. Cases are fixed here so workstreams add *content*, not routes:
/// a feature fills in its screen view (Sources/Features/<Feature>/) and nothing else.
enum Route: Hashable {
    case session(id: String)
    case processing(id: String)
    case recording
    case settings
    case settingsPage(String)
    case importAudio
    case ask(sessionId: String?)
}

/// The navigation stack's path and the sheets the app can present.
@MainActor
final class AppRouter: ObservableObject {
    @Published var path: [Route] = []
    @Published var presentedSheet: Sheet?

    enum Sheet: Identifiable, Hashable {
        case share(sessionId: String)
        case importAudio
        case onboarding
        case consent
        case paywall
        /// Turning sync on (Features/Sync). Only presented while `SettingsFlags.sync` is on.
        case syncSetup

        var id: Self { self }
    }

    func push(_ route: Route) { path.append(route) }
    func popToRoot() { path.removeAll() }
}

/// Maps a route to its screen. One switch, every case delegating to the feature's own view.
struct RouteDestination: View {
    let route: Route

    var body: some View {
        switch route {
        case .session(let id): SessionScreen(sessionId: id)
        case .processing(let id): ProcessingScreen(sessionId: id)
        case .recording: RecordingScreen()
        case .settings: SettingsScreen()
        case .settingsPage(let page): SettingsPageScreen(page: page)
        case .importAudio: ImportScreen()
        case .ask(let sessionId): AskScreen(sessionId: sessionId)
        }
    }
}

/// Maps a sheet to its content.
struct SheetContent: View {
    let sheet: AppRouter.Sheet

    var body: some View {
        switch sheet {
        case .share(let id): ShareSheetScreen(sessionId: id)
        case .importAudio: ImportScreen()
        case .onboarding: OnboardingScreen()
        case .consent: ConsentScreen()
        case .paywall: PlanSheet()
        case .syncSetup: SyncSetupSheet()
        }
    }
}
