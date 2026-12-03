import SwiftUI
import UIKit

/// First launch, three screens (design handoff iOS review v2, 2a, 2d, 2b): what Skjald is, where the work
/// happens (on this phone or in Skjald Cloud, nothing chosen for the person), and the microphone. The model
/// download runs in the background from the choice on; no button waits for it. Owned by the onboarding workstream.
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
    @ObservedObject var model: OnboardingModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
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

    @ViewBuilder
    private func content(wide: Bool) -> some View {
        Group {
            switch model.screen {
            case .intro: IntroView(model: model, wide: wide)
            case .choose: ChooseView(model: model, wide: wide)
            case .microphone: MicrophoneStepView(model: model, wide: wide)
            case .voice: VoiceStepView(model: model, wide: wide)
            }
        }
        .transition(.opacity)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: model.screen)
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

// MARK: - Shared pieces

private func column<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
    VStack(alignment: .leading, spacing: 22) { content() }
        .frame(maxWidth: 520, alignment: .leading)
        .frame(maxWidth: .infinity)
}

private func screenTitle(_ text: String, size: CGFloat) -> some View {
    Text(text)
        .font(Theme.body(size, weight: .bold))
        .tracking(size * -0.04)
        .lineHeight(1.02, size: size)
        .foregroundStyle(Theme.foreground)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityAddTraits(.isHeader)
}

private func serifLine(_ text: String, size: CGFloat) -> some View {
    Text(text)
        .font(Theme.serif(size))
        .lineHeight(1.5, size: size)
        .foregroundStyle(Theme.muted)
        .frame(maxWidth: .infinity, alignment: .leading)
}

// MARK: - 2a Welcome

/// Logo, title, body, three points and one button. There is nothing to decline yet, so there is no
/// "Not now"; the promise is the mono line under the button.
private struct IntroView: View {
    @ObservedObject var model: OnboardingModel
    let wide: Bool

    private var copy: FirstRun.WelcomeCopy { FirstRun.welcomeCopy(model.device) }

    var body: some View {
        column {
            OnboardingLogo(size: 56)
            screenTitle(copy.title, size: wide ? 52 : 36)
            serifLine(copy.body, size: wide ? 21 : 19)
            OnboardingPoints(points: copy.points).padding(.top, 6)
            Button { model.getStarted() } label: {
                Text(copy.getStarted).frame(maxWidth: .infinity)
            }
            .buttonStyle(OnboardingPrimaryButtonStyle())
            .padding(.top, 6)
            Text(copy.promise)
                .eyebrow()
                .frame(maxWidth: .infinity, alignment: .center)
                .multilineTextAlignment(.center)
        }
    }
}

// MARK: - 2d Where should Skjald do the work?

/// Two radio cards with nothing selected. Continue is glass and dim until one is picked, then the sunset
/// button; it writes the choice (and starts the download for "On this phone").
private struct ChooseView: View {
    @ObservedObject var model: OnboardingModel
    @ObservedObject private var plans = PlanModel.shared
    let wide: Bool

    var body: some View {
        let copy = FirstRun.chooseCopy(model.device, downloadMb: model.downloadMb, cloudPrice: plans.prices[.personal])
        column {
            screenTitle(copy.title, size: wide ? 44 : 32)
            serifLine(copy.lede, size: 17)
            VStack(spacing: 14) {
                ForEach(copy.options, id: \.choice) { option in
                    ChoiceCard(option: option, selected: model.selection == option.choice) {
                        model.selection = option.choice
                    }
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Where Skjald does the work")
            Text(copy.hint)
                .font(Theme.body(13)).lineHeight(1.45, size: 13)
                .foregroundStyle(Theme.dim)
            let ready = FirstRun.canContinue(model.selection)
            Button { model.confirmChoice() } label: {
                Text(copy.continueLabel).frame(maxWidth: .infinity)
            }
            .buttonStyle(ChooseContinueStyle(ready: ready))
            .disabled(!ready)
            .padding(.top, 6)
        }
        .task { await plans.refresh() }
    }
}

/// One radio card: a 1 pt pink border, pink at 10 % and a pink dot when selected.
private struct ChoiceCard: View {
    let option: FirstRun.ChoiceOption
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 12) {
                    ZStack {
                        Circle().strokeBorder(selected ? Theme.pink : Theme.border, lineWidth: 1.5)
                        if selected { Circle().fill(Theme.pink).padding(4.5) }
                    }
                    .frame(width: 20, height: 20)
                    .accessibilityHidden(true)
                    Text(option.title)
                        .font(Theme.body(17, weight: .bold)).foregroundStyle(Theme.foreground)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if let tag = option.tag { Text(tag).eyebrow(Theme.cyan) }
                }
                Text(option.body)
                    .font(Theme.body(14)).lineHeight(1.5, size: 14)
                    .foregroundStyle(Theme.lede)
                    .padding(.leading, 32)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(18)
            .frame(minHeight: 44)
            .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(selected ? Theme.pinkFill : Theme.foreground.opacity(0.04)))
            .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(selected ? Theme.pink : Theme.border, lineWidth: selected ? 1 : Theme.halfHairline))
            .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(PressStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(option.title)\(option.tag.map { ", \($0)" } ?? "")")
        .accessibilityValue(selected ? "Selected" : "Not selected")
        .accessibilityHint(option.body)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }
}

/// Continue: glass with dim text until a card is picked, then the sunset pill.
private struct ChooseContinueStyle: ButtonStyle {
    let ready: Bool

    func makeBody(configuration: Configuration) -> some View {
        if ready {
            OnboardingPrimaryButtonStyle().makeBody(configuration: configuration)
        } else {
            configuration.label
                .font(Theme.body(16, weight: .semibold))
                .foregroundStyle(Theme.dim)
                .padding(.horizontal, 24)
                .frame(height: 56)
                .onboardingGlass()
        }
    }
}

// MARK: - 2c Your voice

/// After the microphone is allowed: read a few lines so Skjald can call the person "Me". Skippable.
private struct VoiceStepView: View {
    @ObservedObject var model: OnboardingModel
    let wide: Bool
    @State private var saved = false

    var body: some View {
        column {
            Image(systemName: "waveform")
                .font(.system(size: 22, weight: .regular))
                .foregroundStyle(Theme.pink)
                .frame(width: 56, height: 56)
                .onboardingGlass()
                .accessibilityHidden(true)
            screenTitle(OwnVoiceCopy.title, size: wide ? 52 : 36)
            serifLine(OwnVoiceCopy.body, size: wide ? 21 : 19)
            OwnVoiceRecorder(core: { try await model.ownVoiceCore() }, onDone: { saved = true })
            Button { model.finishVoiceStep() } label: {
                Text(saved ? OwnVoiceCopy.next : OwnVoiceCopy.skip).frame(maxWidth: .infinity)
            }
            .buttonStyle(saved ? AnyButtonStyle(OnboardingPrimaryButtonStyle()) : AnyButtonStyle(OnboardingSecondaryButtonStyle()))
            .disabled(model.opening)
        }
    }
}

/// Lets one button switch between the two styles.
private struct AnyButtonStyle: ButtonStyle {
    private let make: (Configuration) -> AnyView
    init<S: ButtonStyle>(_ style: S) { make = { AnyView(style.makeBody(configuration: $0)) } }
    func makeBody(configuration: Configuration) -> some View { make(configuration) }
}

// MARK: - 2b The microphone

/// The only permission. "Allow microphone" and "Later" both go to Home, with the download already running.
/// A refusal shows the plain explanation instead.
private struct MicrophoneStepView: View {
    @ObservedObject var model: OnboardingModel
    let wide: Bool

    var body: some View {
        Group {
            if FirstRun.welcomeView(microphone: model.microphone) == .denied {
                DeniedView(model: model)
            } else {
                ask
            }
        }
        // Coming back from System Settings: look again. Only after a real refusal.
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
            Task { await model.recheckMicrophoneAfterSettings() }
        }
    }

    private var copy: FirstRun.WelcomeCopy { FirstRun.welcomeCopy(model.device) }

    private var ask: some View {
        column {
            Image(systemName: "mic")
                .font(.system(size: 22, weight: .regular))
                .foregroundStyle(Theme.pink)
                .frame(width: 56, height: 56)
                .onboardingGlass()
                .accessibilityHidden(true)
            screenTitle(copy.microphone.title, size: wide ? 52 : 36)
            serifLine(copy.microphone.body, size: wide ? 21 : 19)
            OnboardingDownloadCard(model: model)
            Button { Task { await model.allowMicrophone() } } label: {
                Text(copy.continueLabel).frame(maxWidth: .infinity)
            }
            .buttonStyle(OnboardingPrimaryButtonStyle())
            .disabled(model.busy || model.opening)
            .accessibilityAddTraits(model.busy ? .updatesFrequently : [])
            .padding(.top, 6)
        }
    }
}

/// The download as the microphone screen shows it: read-only, so nothing can wait for it.
private struct OnboardingDownloadCard: View {
    @ObservedObject var model: OnboardingModel

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            switch model.downloadState {
            case .notNeeded:
                Text(FirstRun.downloadNotNeeded)
                    .font(Theme.body(14.5, weight: .semibold)).foregroundStyle(Theme.foreground)
            case .downloading(let percent, _, _):
                header(percent: "\(percent)%")
                bar(percent: percent)
                meta
                note(FirstRun.downloadBody)
            case .paused:
                header(percent: nil)
                bar(percent: FirstRun.overallPercent([model.speechPart]))
                meta
                Text(FirstRun.downloadPaused).font(Theme.body(13.5, weight: .semibold)).foregroundStyle(Theme.pink)
                note(FirstRun.downloadBody)
            case .ready:
                Text(FirstRun.downloadReady)
                    .font(Theme.body(14.5, weight: .semibold)).foregroundStyle(Theme.foreground)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(Theme.surface.opacity(0.66)))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Theme.foreground.opacity(0.14), lineWidth: Theme.halfHairline))
        .accessibilityElement(children: .combine)
    }

    private func header(percent: String?) -> some View {
        HStack {
            Text(FirstRun.downloadTitle).font(Theme.body(14.5, weight: .semibold)).foregroundStyle(Theme.foreground)
            Spacer(minLength: 0)
            if let percent { Text(percent).font(Theme.mono(12)).monospacedDigit().foregroundStyle(Theme.muted) }
        }
    }

    private func bar(percent: Int) -> some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(Color.onboardingTrack)
                Capsule().fill(Theme.foreground).frame(width: geo.size.width * CGFloat(percent) / 100)
            }
        }
        .frame(height: 5)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(FirstRun.downloadTitle)
        .accessibilityValue("\(percent) percent")
    }

    private var meta: some View {
        Text(model.downloadMeta).font(Theme.mono(12)).tracking(12 * 0.04).textCase(.uppercase).foregroundStyle(Theme.dim)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(Theme.body(13.5)).lineHeight(1.4, size: 13.5).foregroundStyle(Theme.lede)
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

            OnboardingDownloadCard(model: model).padding(.top, 16)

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
        Button(copy.skip) { model.later() }
            .buttonStyle(OnboardingSecondaryButtonStyle())
        Button { Task { await model.allowMicrophone() } } label: {
            Text(copy.actionLabel)
        }
        .buttonStyle(OnboardingPrimaryButtonStyle())
        .disabled(model.busy)
    }
}
