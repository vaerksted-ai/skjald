import SwiftUI

/// The first-launch gate: knows whether onboarding is still to do and presents it.
///
/// It is a singleton (`OnboardingGate.shared`) because the downloads onboarding starts must outlive
/// the sheet, and because `SheetContent` builds `OnboardingScreen()` with no arguments.
///
/// How the shell wires it (Home's shell owns the router and the core handle, so it does this):
///
///     @ObservedObject private var gate = OnboardingGate.shared
///
///     // once the core is open (TimelineStore.openCoreIfNeeded):
///     gate.coreProvider = { try await store.core() }
///     gate.checkAtLaunch(core: core, router: router)      // presents router.presentedSheet = .onboarding
///
/// `checkAtLaunch` is also safe to call on every foreground; it only presents while onboarding is
/// incomplete and nothing else is on screen. To present it full screen instead of as a sheet, attach
/// `.onboardingFullScreen()` to the shell's root view and call `gate.refresh(core:)` instead.
@MainActor
final class OnboardingGate: ObservableObject {
    static let shared = OnboardingGate()

    enum State: Equatable {
        /// Not asked the core yet.
        case unknown
        case needed
        case done
    }

    @Published private(set) var state: State = .unknown
    /// True while the full-screen presentation (`.onboardingFullScreen()`) is up.
    @Published var isPresentingFullScreen = false

    /// The one onboarding model; its downloads keep running after the screen closes.
    let model = OnboardingModel()

    var needsOnboarding: Bool { state == .needed }

    /// Replace to share the shell's core handle; the default opens its own on the same database file.
    var coreProvider: () async throws -> SkjaldCore {
        get { model.coreProvider }
        set { model.coreProvider = newValue }
    }

    /// Where Google and Outlook Calendar sign-in is wired (settings workstream); see `OnboardingModel.connectCalendar`.
    var connectCalendar: (OnboardingCalendarProvider) async throws -> Void {
        get { model.connectCalendar }
        set { model.connectCalendar = newValue }
    }

    private init() {
        model.onFinished = { [weak self] in self?.finished() }
    }

    /// Asks the core whether onboarding has been completed.
    func refresh(core: SkjaldCore) {
        state = core.onboardingNeeded() ? .needed : .done
        if state == .needed { isPresentingFullScreen = true }
    }

    /// Refreshes, and if onboarding is incomplete and no other sheet is up, presents it as the
    /// router's `.onboarding` sheet.
    func checkAtLaunch(core: SkjaldCore, router: AppRouter) {
        state = core.onboardingNeeded() ? .needed : .done
        presentIfNeeded(router: router)
    }

    func presentIfNeeded(router: AppRouter) {
        guard needsOnboarding, router.presentedSheet == nil else { return }
        router.presentedSheet = .onboarding
    }

    /// Onboarding saved itself as complete.
    private func finished() {
        state = .done
        isPresentingFullScreen = false
    }

    /// For tests and the Debug menu: forgets completion in the core and shows onboarding again.
    func restart(core: SkjaldCore, router: AppRouter) {
        try? core.resetOnboarding()
        checkAtLaunch(core: core, router: router)
    }
}

extension View {
    /// Presents onboarding full screen over this view while it is incomplete (the web draws it as a
    /// full-bleed canvas). Use instead of the router's sheet.
    func onboardingFullScreen() -> some View {
        modifier(OnboardingFullScreenModifier())
    }
}

private struct OnboardingFullScreenModifier: ViewModifier {
    @ObservedObject private var gate = OnboardingGate.shared

    func body(content: Content) -> some View {
        content.fullScreenCover(isPresented: $gate.isPresentingFullScreen) {
            OnboardingScreen()
        }
    }
}
