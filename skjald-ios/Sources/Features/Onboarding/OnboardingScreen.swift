import SwiftUI
import UIKit

/// First launch: say what Skjald is and ask for the microphone, the calendar and reminders, then
/// fetch the models. Translated from frontend/src/components/onboarding (OnboardingFlow,
/// OnboardingContainer, steps/WelcomeStep, steps/InstallStep). Owned by the onboarding workstream.
///
/// Reached through `AppRouter.Sheet.onboarding` (or `.onboardingFullScreen()`); all state lives in
/// `OnboardingGate.shared.model`.
struct OnboardingScreen: View {
    @ObservedObject private var gate = OnboardingGate.shared
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        OnboardingScreenBody(model: gate.model, dismiss: { dismiss() })
            .interactiveDismissDisabled()
    }
}

private struct OnboardingScreenBody: View {
    /// The watch screen, and the count of steps, depend on whether an Apple Watch is paired.
    @ObservedObject private var watch = WatchState.shared
    @ObservedObject var model: OnboardingModel
    let dismiss: () -> Void

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width >= 768
            let sideInset: CGFloat = wide ? 64 : 32
            let safe = OnboardingScreenInsets.current

            ZStack(alignment: .top) {
                // OnboardingContainer: the page ground with the violet and pink glow at the top.
                Theme.page.ignoresSafeArea()
                OnboardingGlow().ignoresSafeArea()

                ScrollView {
                    content(wide: wide)
                        .padding(.horizontal, sideInset)
                        .padding(.top, max(48, safe.top))
                        .padding(.bottom, max(48, safe.bottom))
                        .frame(minHeight: geo.size.height, alignment: .center)
                        .frame(maxWidth: .infinity)
                }
                .scrollBounceBehavior(.basedOnSize)

                // The progress bar sits on top of the first step's screens.
                if model.step == .welcome {
                    OnboardingProgressBar(progress: FirstRun.welcomeProgress(progressStage, watchPaired: watch.status.visible))
                        .padding(.horizontal, sideInset)
                        .padding(.top, max(18, safe.top + 8))
                        .frame(maxWidth: .infinity)
                        .allowsHitTesting(false)
                }

                if let toast = model.toast {
                    OnboardingToastView(toast: toast)
                        .padding(.horizontal, 16)
                        .padding(.top, 120)
                        .frame(maxWidth: 560)
                        .transition(.move(edge: .top).combined(with: .opacity))
                        .zIndex(2)
                        .onTapGesture { model.toast = nil }
                }
            }
            .frame(width: geo.size.width, height: geo.size.height)
            .animation(.easeOut(duration: 0.25), value: model.toast)
        }
        // Measure from the screen's edges: the insets below are the real safe area, and the canvas
        // is full bleed (`fixed inset-0`). Without this the insets were counted twice.
        .ignoresSafeArea()
        .task { await model.load() }
        .onAppear {
            model.onFinishedDismiss = dismiss
        }
    }

    /// The denied view is a state of the microphone screen, so the bar shows step 2 there.
    private var progressStage: FirstRun.WelcomeStage {
        FirstRun.welcomeView(microphone: model.microphone) == .denied ? .microphone : model.stage
    }

    @ViewBuilder
    private func content(wide: Bool) -> some View {
        Group {
            switch model.step {
            case .welcome:
                WelcomeStepView(model: model, wide: wide)
            case .install:
                InstallStepView(model: model)
            }
        }
        .transition(.opacity)
        .animation(.easeInOut(duration: 0.25), value: model.step)
    }
}

/// The device's real safe area. Read from the window because the canvas ignores the safe area
/// (full bleed), which makes `GeometryProxy.safeAreaInsets` report zero.
private enum OnboardingScreenInsets {
    static var current: EdgeInsets {
        let window = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first { $0.isKeyWindow }
        let i = window?.safeAreaInsets ?? .zero
        return EdgeInsets(top: i.top, leading: i.left, bottom: i.bottom, trailing: i.right)
    }
}

/// The glow behind the first-run content: `radial-gradient(ellipse at 50% 0%, #7A4BFF4D 0%,
/// #FF4FA31F 45%, transparent 75%)` on a 420 pt box that starts 160 pt above the top. The ellipse
/// is CSS's farthest-corner one: radii (width / 2) x sqrt 2 by 420 x sqrt 2.
private struct OnboardingGlow: View {
    var body: some View {
        GeometryReader { geo in
            Canvas { context, size in
                let rx = (size.width / 2) * 2.0.squareRoot()
                let ry = 420 * 2.0.squareRoot()
                var c = context
                c.translateBy(x: size.width / 2, y: 0)
                c.scaleBy(x: rx, y: ry)
                let gradient = Gradient(stops: [
                    .init(color: Color(hex: 0x7A4BFF, alpha: 0.30), location: 0),
                    .init(color: Color(hex: 0xFF4FA3, alpha: 0.12), location: 0.45),
                    .init(color: Color(hex: 0xFF4FA3, alpha: 0), location: 0.75),
                ])
                c.fill(
                    Path(CGRect(x: -2, y: -2, width: 4, height: 4)),
                    with: .radialGradient(gradient, center: .zero, startRadius: 0, endRadius: 1)
                )
            }
            .frame(width: geo.size.width, height: 420)
            .offset(y: -160)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

// MARK: - Step 1

/// The first step, in four screens (README v5.1): what Skjald is (Continue), the microphone (Allow
/// microphone), the calendar, then a reminder before each meeting (Turn on reminders). "Not now" on
/// the first two goes on to the model download without recording. A refusal shows the plain
/// explanation instead, with a way on without recording.
private struct WelcomeStepView: View {
    @ObservedObject var model: OnboardingModel
    let wide: Bool

    var body: some View {
        Group {
            if FirstRun.welcomeView(microphone: model.microphone) == .denied {
                DeniedView(model: model)
            } else {
                screen
            }
        }
        .id(viewKey)
        .transition(.opacity)
        .animation(.easeInOut(duration: 0.25), value: viewKey)
        // Coming back from System Settings: look again. Only after a real refusal.
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
            Task { await model.recheckMicrophoneAfterSettings() }
        }
    }

    private var viewKey: String {
        FirstRun.welcomeView(microphone: model.microphone) == .denied ? "denied" : "stage-\(model.stage.rawValue)"
    }

    private var copy: FirstRun.WelcomeCopy { FirstRun.welcomeCopy(model.device) }

    @ViewBuilder
    private var screen: some View {
        switch model.stage {
        case .intro:
            standard(title: copy.title, body: copy.body, points: copy.points) {
                Button { model.goToMicrophone() } label: {
                    Text(copy.next).frame(maxWidth: .infinity)
                }
                .buttonStyle(OnboardingPrimaryButtonStyle())
                Button(copy.notNow) { model.skipToInstall() }
                    .buttonStyle(OnboardingSecondaryButtonStyle())
            }
        case .microphone:
            standard(title: copy.microphone.title, body: copy.microphone.body, points: copy.microphone.points) {
                Button { Task { await model.allowMicrophone() } } label: {
                    Text(copy.allowMicrophone).frame(maxWidth: .infinity)
                }
                .buttonStyle(OnboardingPrimaryButtonStyle())
                .disabled(model.busy)
                .accessibilityAddTraits(model.busy ? .updatesFrequently : [])
                Button(copy.notNow) { model.skipToInstall() }
                    .buttonStyle(OnboardingSecondaryButtonStyle())
            }
        case .calendar:
            calendar
        case .notifications:
            column {
                OnboardingLogo(size: 56)
                title(copy.notificationsTitle)
                bodyText(copy.notificationsBody)
                HStack(spacing: 10) {
                    Button { Task { await model.turnOnReminders() } } label: {
                        Text(copy.turnOnReminders).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(OnboardingPrimaryButtonStyle())
                    .disabled(model.busy)
                    Button(copy.notNow) { model.skipReminders() }
                        .buttonStyle(OnboardingSecondaryButtonStyle())
                }
                .padding(.top, 6)
            }
        case .watch:
            standard(title: copy.watch.title, body: copy.watch.body, points: copy.watch.points) {
                Button { model.finishWatch() } label: {
                    Text(copy.installOnWatch).frame(maxWidth: .infinity)
                }
                .buttonStyle(OnboardingPrimaryButtonStyle())
                Button(copy.noWatch) { model.finishWatch() }
                    .buttonStyle(OnboardingSecondaryButtonStyle())
            }
        }
    }

    /// Logo, title, body, three points, two buttons in a row.
    private func standard<Buttons: View>(
        title text: String, body: String, points: [FirstRun.WelcomePoint], @ViewBuilder buttons: () -> Buttons
    ) -> some View {
        column {
            OnboardingLogo(size: 56)
            title(text)
            bodyText(body)
            OnboardingPoints(points: points).padding(.top, 6)
            HStack(spacing: 10) { buttons() }.padding(.top, 6)
        }
    }

    /// The calendar screen: Apple Calendar first (primary), then Google, then Outlook and Not now.
    private var calendar: some View {
        column {
            OnboardingLogo(size: 56)
            title(copy.calendar.title)
            bodyText(copy.calendar.body)
            OnboardingPoints(points: copy.calendar.points).padding(.top, 6)
            VStack(spacing: 10) {
                Button { Task { await model.connectAppleCalendar() } } label: {
                    Text(copy.apple).frame(maxWidth: .infinity)
                }
                .buttonStyle(OnboardingPrimaryButtonStyle())
                .disabled(model.busy)
                Button { Task { await model.connect(.google) } } label: {
                    Text(copy.google).frame(maxWidth: .infinity)
                }
                .buttonStyle(OnboardingSecondaryButtonStyle())
                .disabled(model.busy)
                HStack(spacing: 10) {
                    Button { Task { await model.connect(.outlook) } } label: {
                        Text(copy.outlook).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(OnboardingSecondaryButtonStyle())
                    .disabled(model.busy)
                    Button(copy.notNow) { model.skipCalendar() }
                        .buttonStyle(OnboardingSecondaryButtonStyle())
                        .disabled(model.busy)
                }
            }
            .padding(.top, 6)
        }
    }

    private func column<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 22) { content() }
            .frame(maxWidth: 520, alignment: .leading)
            .frame(maxWidth: .infinity)
    }

    private func title(_ text: String) -> some View {
        Text(text)
            .font(Theme.body(wide ? 52 : 36, weight: .bold))
            .tracking((wide ? 52 : 36) * -0.04)
            .lineHeight(1.02, size: wide ? 52 : 36)
            .foregroundStyle(Theme.foreground)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityAddTraits(.isHeader)
    }

    private func bodyText(_ text: String) -> some View {
        let size: CGFloat = wide ? 21 : 19
        return Text(text)
            .font(Theme.serif(size))
            .lineHeight(1.5, size: size)
            .foregroundStyle(Theme.muted)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The plain explanation after the microphone was refused.
private struct DeniedView: View {
    @ObservedObject var model: OnboardingModel

    private var copy: FirstRun.DeniedCopy {
        // After a refusal the system has been asked, so this is always the "asked" wording.
        FirstRun.deniedCopy(model.device, asked: true)
    }

    var body: some View {
        VStack(spacing: 0) {
            Image(systemName: "mic.slash")
                .font(.system(size: 24, weight: .regular))
                .foregroundStyle(Theme.pink)
                .frame(width: 58, height: 58)
                .onboardingGlass()
                .accessibilityHidden(true)

            Text(copy.title)
                .font(Theme.body(30, weight: .bold))
                .tracking(30 * -0.03)
                .lineHeight(1.15, size: 30)
                .foregroundStyle(Theme.foreground)
                .multilineTextAlignment(.center)
                .padding(.top, 24)
                .accessibilityAddTraits(.isHeader)

            Text(copy.body)
                .font(Theme.serif(19))
                .lineHeight(1.5, size: 19)
                .foregroundStyle(Theme.muted)
                .multilineTextAlignment(.center)
                .padding(.top, 12)

            VStack(alignment: .leading, spacing: 8) {
                Text(copy.pathLabel).eyebrow(Theme.pink)
                Text(copy.path)
                    .font(Theme.body(15))
                    .lineHeight(1.5, size: 15)
                    .foregroundStyle(Theme.foreground)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 15)
            .onboardingGlass(radius: 18)
            .padding(.top, 26)
            .accessibilityElement(children: .combine)

            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { buttons }
                VStack(spacing: 10) { buttons }
            }
            .padding(.top, 24)
        }
        .frame(maxWidth: 500)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder
    private var buttons: some View {
        Button(copy.skip) { model.skipToInstall() }
            .buttonStyle(OnboardingSecondaryButtonStyle())
        Button { Task { await model.allowMicrophone() } } label: {
            Text(copy.actionLabel)
        }
        .buttonStyle(OnboardingPrimaryButtonStyle())
        .disabled(model.busy)
    }
}

// MARK: - Step 2

/// Step 2 of 2: fetch the speech model and the language model that writes outcomes. The
/// recommendation (by the device's RAM) is already chosen and a phone takes it as it is. Skjald
/// opens once the speech model is in place; the language model may still be arriving, and carries
/// on in the background.
private struct InstallStepView: View {
    @ObservedObject var model: OnboardingModel

    var body: some View {
        let phase = model.phase
        let parts = model.parts
        let percent = model.percent
        let button = FirstRun.installButton(phase, percent: percent)
        let busy = button.action == .wait || model.opening
        let failure = model.speechFailure ?? model.outcomeFailure

        VStack(alignment: .leading, spacing: 0) {
            Text("Step 2 of 2").eyebrow()

            Text(FirstRun.installTitle(phase, model.device))
                .font(Theme.body(32, weight: .bold))
                .tracking(32 * -0.035)
                .lineHeight(1.05, size: 32)
                .foregroundStyle(Theme.foreground)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 18)
                .accessibilityAddTraits(.isHeader)

            Text(FirstRun.installBody(phase, model.device, outcome: model.outcomeStatus))
                .font(Theme.serif(18))
                .lineHeight(1.5, size: 18)
                .foregroundStyle(Theme.muted)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 18)

            // The bar and the two numbers under it.
            VStack(spacing: 10) {
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Color.onboardingTrack)
                        Capsule()
                            .fill(phase == .failed ? AnyShapeStyle(Theme.pink) : AnyShapeStyle(Theme.sunset))
                            .frame(width: geo.size.width * CGFloat(percent) / 100)
                            .animation(.easeOut(duration: 0.6), value: percent)
                    }
                }
                .frame(height: 3)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Model download")
                .accessibilityValue("\(percent) percent")

                HStack(spacing: 16) {
                    Text(FirstRun.installStage(phase)).eyebrow().monospacedDigit()
                    Spacer(minLength: 0)
                    Text(FirstRun.installSize(phase, parts)).eyebrow().monospacedDigit()
                }
            }
            .padding(.top, 26)

            VStack(spacing: 0) {
                PartRow(kind: .speech, part: parts[0], action: nil)
                PartRow(
                    kind: .outcome, part: parts[1],
                    action: model.outcomeStatus == .failed
                        ? AnyView(Button("Try again") { model.retryOutcome() }.buttonStyle(OnboardingRowButtonStyle()))
                        : nil
                )
            }
            .padding(.top, 10)

            if let failure {
                Text(failure)
                    .font(Theme.body(14))
                    .lineHeight(1.45, size: 14)
                    .foregroundStyle(Theme.pink)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 16)
                    .accessibilityAddTraits(.isStaticText)
            }

            Text(FirstRun.recordMeanwhile)
                .font(Theme.body(13))
                .lineHeight(1.5, size: 13)
                .foregroundStyle(Theme.dim)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 16)

            Button {
                switch button.action {
                case .start: model.start()
                case .retry: model.retrySpeech()
                case .open: Task { await model.open() }
                case .wait: break
                }
            } label: {
                HStack(spacing: 10) {
                    if busy { OnboardingSpinner() }
                    Text(model.opening ? "Opening\u{2026}" : button.label)
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(OnboardingPrimaryButtonStyle())
            .disabled(busy || (button.action == .start && !model.canStart))
            .padding(.top, 24)
        }
        .frame(maxWidth: 520, alignment: .leading)
        .frame(maxWidth: .infinity)
        // The phone going to sleep stops the download (the screen locks, the network is cut), so keep it awake while it runs.
        .onAppear { UIApplication.shared.isIdleTimerDisabled = model.started }
        .onChange(of: model.started) { UIApplication.shared.isIdleTimerDisabled = $0 }
        .onDisappear { UIApplication.shared.isIdleTimerDisabled = false }
        .overlay(alignment: .center) {
            if let error = model.loadError {
                Text(error).font(Theme.body(13)).foregroundStyle(Theme.pink).padding()
            }
        }
    }
}

/// One model's row: a dot (cyan once installed, pink while it comes), its name, its state.
private struct PartRow: View {
    let kind: FirstRun.PartKind
    let part: FirstRun.InstallPart
    let action: AnyView?

    private var ready: Bool { part.status == .ready || part.status == .skipped }
    private var coming: Bool { part.status == .failed || part.status == .downloading }

    var body: some View {
        VStack(spacing: 0) {
            Rectangle().fill(Theme.rule).frame(height: 1)
            HStack(spacing: 12) {
                Circle()
                    .fill(ready ? Theme.cyan : (coming ? Theme.pink : Theme.dimmer))
                    .frame(width: 8, height: 8)
                    .shadow(color: ready ? Theme.cyan : (coming ? Theme.pink : .clear), radius: 4)
                    .accessibilityHidden(true)
                Text(kind.name)
                    .font(Theme.body(16, weight: .semibold))
                    .tracking(16 * -0.01)
                    .foregroundStyle(Theme.foreground)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(FirstRun.partLabel(part))
                    .eyebrow(part.status == .failed ? Theme.pink : Theme.dim)
                    .monospacedDigit()
                if let action { action }
            }
            .frame(minHeight: 44)
            .padding(.vertical, 14)
        }
        .accessibilityElement(children: .combine)
    }
}
