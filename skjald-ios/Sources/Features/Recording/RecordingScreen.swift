import SwiftUI
import UIKit

/// The recording screen (design handoff v5, "Recording"): the sunset ground, the counter, the wave
/// you tap to mark, and Pause · Done · Notes. The announcement card rises over it at the start; a
/// call or a low battery shows the inline notice. Once Done is pressed it becomes the reels while
/// the take is saved, then Processing. Ported from `IosRecordingScreen` and `RecordingFace`
/// (components/ios/recording/).
///
/// Pushing `Route.recording` arms the microphone and shows the room's level; Start begins the take
/// (or shows the one in progress).
struct RecordingScreen: View {
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var model = RecordingModel.shared
    @Environment(\.scenePhase) private var scenePhase
    @State private var notesOpen = false

    var body: some View {
        ZStack {
            switch model.phase {
            case .saving:
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    ProcessingReels(line: model.stopLine, length: RecordingClock.format(model.seconds(at: context.date)), place: model.writePlace)
                }
            case .live where model.consentPending:
                // The announcement takes the whole screen.
                ConsentView(model: model)
            case .live, .checking:
                RecordingFace(model: model, notesOpen: $notesOpen)
            case .starting:
                GettingReadyView(engine: model.startingEngine)
            case .idle:
                Theme.background.ignoresSafeArea()
            }
        }
        .navigationBarBackButtonHidden(true)
        .toolbar(.hidden, for: .navigationBar)
        .task { await model.checkRoomIfNeeded() }
        // The check screen left without a take (the chevron, a push over it): the microphone is
        // released, and armed again when the screen comes back.
        .onDisappear { model.cancelCheck() }
        .onChange(of: scenePhase) { phase in
            if phase == .active {
                Task { await model.checkRoomIfNeeded() }
            } else {
                model.cancelCheck()
            }
        }
        .onChange(of: model.finished) { finished in
            guard let finished else { return }
            model.acknowledgeFinished()
            notesOpen = false
            if let id = finished.meetingId {
                // Every device goes to Processing after Stop.
                router.path = router.path.filter { $0 != .recording } + [.processing(id: id)]
            } else {
                router.path.removeAll { $0 == .recording }
            }
        }
        // The gate refused the take: nothing was started, so the dialog says so and the screen goes back, whichever button.
        .meetingGateDialog(gate: model.blockedGate, onViewPlans: { reason in
            MeetingAllowance.shared.openPlans(for: reason)
            router.presentedSheet = .paywall
        }, onDismiss: {
            model.acknowledgeBlocked()
            router.path.removeAll { $0 == .recording }
        })
        .alert(
            "Couldn't start recording",
            isPresented: Binding(get: { model.errorMessage != nil && model.phase == .idle }, set: { if !$0 { model.errorMessage = nil } })
        ) {
            Button("OK") {
                model.errorMessage = nil
                router.path.removeAll { $0 == .recording }
            }
        } message: {
            Text(model.errorMessage ?? "")
        }
    }
}

// MARK: - The face

private struct RecordingFace: View {
    @ObservedObject var model: RecordingModel
    @Binding var notesOpen: Bool
    @EnvironmentObject private var router: AppRouter
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var poweredOn = false
    @State private var scanned = false
    @State private var languageMenuOpen = false
    @State private var micMenuOpen = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// Before the take: the microphone is armed and the meter runs, and nothing is recorded.
    private var checking: Bool { model.phase == .checking }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                Theme.sunsetDeep.ignoresSafeArea()
                scanline(width: geo.size.width, height: geo.size.height)
                if model.isPaused { trackingBars(height: geo.size.height) }

                TimelineView(.periodic(from: .now, by: 0.25)) { context in
                    let seconds = model.seconds(at: context.date)
                    VStack(spacing: 0) {
                        header(topInset: geo.safeAreaInsets.top)
                        if let line = model.meetingsLeftLine {
                            Text(line)
                                .font(Theme.mono(12))
                                .tracking(RecordingTokens.eyebrowTracking)
                                .foregroundStyle(RecordingTokens.onSunset.opacity(0.9))
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 28)
                                .padding(.top, 8)
                        }
                        if model.professionalUse {
                            TextField("", text: $model.pendingSubject, prompt: Text("Person or case").foregroundColor(RecordingTokens.onSunset.opacity(0.7)))
                                .font(Theme.body(15))
                                .submitLabel(.done)
                                .accessibilityLabel("Person or case")
                                .padding(.horizontal, 16)
                                .frame(minHeight: 44)
                                .recordingGlass(RoundedRectangle(cornerRadius: 14))
                                .padding(.horizontal, 28)
                                .padding(.top, 8)
                        }
                        if let playback = model.playbackNotice {
                            Text(playback)
                                .font(Theme.body(13))
                                .lineSpacing(13 * 0.4 - 3)
                                .foregroundStyle(RecordingTokens.onSunset.opacity(0.9))
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 28)
                                .padding(.top, 8)
                        }
                        centre(seconds: seconds)
                        notice(seconds: seconds)
                        transport(seconds: seconds, bottomInset: geo.safeAreaInsets.bottom)
                    }
                    .denseTypeSize()
                }

                if notesOpen {
                    RecordingNotes(model: model, geo: geo, onClose: { withAnimation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.3)) { notesOpen = false } })
                        .transition(.move(edge: .bottom))
                        .zIndex(30)
                }
                if languageMenuOpen {
                    languageMenu
                        .zIndex(40)
                }
                if micMenuOpen {
                    micMenu
                        .zIndex(40)
                }
            }
            // `animate-crt`: the ground powers on like a CRT, a line opening to the full screen.
            .scaleEffect(x: poweredOn ? 1 : 1.08, y: poweredOn ? 1 : 0.006)
            .opacity(poweredOn ? 1 : 0.7)
            .foregroundStyle(RecordingTokens.onSunset)
        }
        .preferredColorScheme(.dark)
        .onAppear { powerOn() }
    }

    /// The CRT power-on plays on the first take of the day only (and never with Reduce Motion).
    private func powerOn() {
        let play = model.playPowerOn
        model.noteIntroShown()
        guard !reduceMotion, play else { poweredOn = true; scanned = true; return }
        withAnimation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.55)) { poweredOn = true }
        withAnimation(.easeOut(duration: 0.8).delay(0.25)) { scanned = true }
    }

    /// `animate-scan`: a 14 % tall gradient line falls once from -12 % to 112 % and fades.
    private func scanline(width: CGFloat, height: CGFloat) -> some View {
        LinearGradient(
            colors: [.clear, RecordingTokens.onSunset.opacity(0.28), .clear],
            startPoint: .top, endPoint: .bottom
        )
        .frame(height: height * 0.14)
        .frame(maxWidth: .infinity)
        .position(x: width / 2, y: scanned ? height * 1.12 + height * 0.07 : -height * 0.12 + height * 0.07)
        .opacity(scanned ? 0 : 0.9)
        .allowsHitTesting(false)
    }

    /// Pausing drifts two VHS tracking bars (`animate-tracking`, 2.4 s linear).
    private func trackingBars(height: CGFloat) -> some View {
        TrackingBars(height: height)
            .allowsHitTesting(false)
    }

    // MARK: Header

    private func header(topInset: CGFloat) -> some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
            : AnyLayout(HStackLayout(spacing: 12))
        return layout {
            HStack(spacing: 8) {
                BlipDot(color: RecordingTokens.onSunset, pulsing: model.isLive && !model.isPaused)
                Text(RecordingFaceRules.statusLabel(
                    paused: model.isPaused,
                    interrupted: model.interruptedAt != nil,
                    checking: checking
                ).uppercased())
                    .font(Theme.mono(12))
                    .tracking(RecordingTokens.eyebrowTracking)
                    .accessibilityAddTraits(.updatesFrequently)
                minimiseButton
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button {
                withAnimation(.easeOut(duration: 0.25)) {
                    micMenuOpen.toggle()
                    languageMenuOpen = false
                }
            } label: {
                Image(systemName: "mic")
                    .font(.system(size: 12, weight: .semibold))
                    .padding(.horizontal, 10)
                    .frame(minWidth: 44, minHeight: 44)
                    .background(Capsule().fill(RecordingTokens.onSunset.opacity(0.14)))
                    .overlay(Capsule().strokeBorder(RecordingTokens.onSunset.opacity(0.4), lineWidth: 0.5))
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Microphone")
            .accessibilityValue(model.currentInput?.name ?? "")
            // The language needs the core, which the take opens: the check screen leaves it out.
            if !checking {
                Button {
                    withAnimation(.easeOut(duration: 0.25)) {
                        languageMenuOpen.toggle()
                        micMenuOpen = false
                    }
                } label: {
                    HStack(spacing: 6) {
                        // One line, as the prototype: "DA · EN · ON DEVICE".
                        Text(RecordingFaceRules.hearingLabel(
                            MeetingLanguage.shown(choice: model.language, heard: model.heardLanguages),
                            where: model.writePlace.chipPlace
                        ).uppercased())
                            .font(Theme.mono(12))
                            .tracking(12 * 0.08)
                            .lineLimit(1)
                        Image(systemName: "chevron.down")
                            .font(.system(size: 10, weight: .heavy))
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(Capsule().fill(RecordingTokens.onSunset.opacity(0.14)))
                    .overlay(Capsule().strokeBorder(RecordingTokens.onSunset.opacity(0.4), lineWidth: 0.5))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .accessibilityLabel("Meeting language")
                .accessibilityValue(model.readerLabel.isEmpty ? "" : model.readerSpoken)
            }
        }
        .padding(.horizontal, 28)
        // The prototype's 60 pt from the screen's top; the safe area is already part of it.
        .padding(.top, max(16, 60 - topInset))
        .zIndex(40)
    }

    /// 32 pt glass chevron: back to Home, keeps recording (Home shows the dock; the dock returns here).
    private var minimiseButton: some View {
        Button {
            Haptics.select()
            router.path.removeAll { $0 == .recording }
        } label: {
            Image(systemName: "chevron.down")
                .font(.system(size: 14, weight: .bold))
                .foregroundStyle(RecordingTokens.onSunset)
                .frame(width: 32, height: 32)
                .background(Circle().fill(RecordingTokens.onSunset.opacity(0.14)))
                .overlay(Circle().strokeBorder(RecordingTokens.onSunset.opacity(0.4), lineWidth: 0.5))
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .padding(.leading, -6)
        .accessibilityLabel("Back to Home, keep recording")
    }

    private var languageMenu: some View {
        ZStack(alignment: .topTrailing) {
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { withAnimation(.easeOut(duration: 0.25)) { languageMenuOpen = false } }
                .accessibilityLabel("Close the language menu")
            VStack(alignment: .leading, spacing: 0) {
                Text("Language of this meeting")
                    .font(Theme.body(14, weight: .bold))
                    .padding(.horizontal, 10)
                    .padding(.top, 8)
                    .padding(.bottom, 6)
                ForEach(MeetingLanguage.allCases) { option in
                    let on = option == model.language
                    Button {
                        model.setLanguage(option)
                        withAnimation(.easeOut(duration: 0.25)) { languageMenuOpen = false }
                    } label: {
                        HStack(spacing: 10) {
                            VStack(alignment: .leading, spacing: 1) {
                                Text(option.label)
                                    .font(Theme.body(15, weight: .semibold))
                                    .foregroundStyle(Theme.foreground)
                                Text(option.sub(heard: model.heardLanguages))
                                    .font(Theme.body(12.5))
                                    .lineSpacing(12.5 * 0.35 - 3)
                                    .foregroundStyle(Theme.lede)
                                    .multilineTextAlignment(.leading)
                            }
                            Spacer(minLength: 0)
                            if on {
                                Text("On").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan)
                            }
                        }
                        .padding(10)
                        .frame(minHeight: 44)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 12).fill(on ? RecordingTokens.segOn : .clear))
                        .contentShape(Rectangle())
                    }
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
                if let note = model.readerNote {
                    // The preferred engine is not available (hviske missing or would not load): say so.
                    Text(note)
                        .font(Theme.body(12.5))
                        .lineSpacing(12.5 * 0.4 - 3)
                        .foregroundStyle(Theme.pink)
                        .padding(.horizontal, 10)
                        .padding(.top, 8)
                }
                Text(SpeechRoute.ignoresLanguage(engine: model.readerEngine) ? MeetingLanguage.parakeetFooter : MeetingLanguage.footer)
                    .font(Theme.body(12.5))
                    .lineSpacing(12.5 * 0.4 - 3)
                    .foregroundStyle(Theme.lede)
                    .padding(.horizontal, 10)
                    .padding(.top, 8)
                    .padding(.bottom, 8)
            }
            .padding(10)
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .frame(width: 280)
            .foregroundStyle(Theme.foreground)
            .recordingGlassSheet(RoundedRectangle(cornerRadius: 20))
            .shadow(color: .black.opacity(0.4), radius: 25, y: 20)
            .padding(.trailing, 20)
            .padding(.top, 64)
            .transition(.opacity.combined(with: .offset(y: 14)))
            .accessibilityLabel("Language of this meeting")
        }
    }

    /// The room's microphone: built in, a USB one, a Bluetooth one. "Automatic" is the system's route,
    /// which is today's behaviour; choosing one keeps the receiver out of a room recording.
    private var micMenu: some View {
        ZStack(alignment: .topTrailing) {
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { withAnimation(.easeOut(duration: 0.25)) { micMenuOpen = false } }
                .accessibilityLabel("Close the microphone menu")
            VStack(alignment: .leading, spacing: 0) {
                Text("Microphone")
                    .font(Theme.body(14, weight: .bold))
                    .padding(.horizontal, 10)
                    .padding(.top, 8)
                    .padding(.bottom, 6)
                micRow(uid: nil, name: "Automatic", detail: "Let the \(RecordingDevice.now) choose")
                ForEach(model.inputOptions) { input in
                    micRow(uid: input.uid, name: input.name, detail: input.kindLabel)
                }
                if model.inputOptions.isEmpty {
                    Text("No microphone is available.")
                        .font(Theme.body(12.5))
                        .foregroundStyle(Theme.lede)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                }
            }
            .padding(10)
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .frame(width: 280)
            .foregroundStyle(Theme.foreground)
            .recordingGlassSheet(RoundedRectangle(cornerRadius: 20))
            .shadow(color: .black.opacity(0.4), radius: 25, y: 20)
            .padding(.trailing, 20)
            .padding(.top, 64)
            .transition(.opacity.combined(with: .offset(y: 14)))
            .accessibilityLabel("Microphone")
        }
    }

    private func micRow(uid: String?, name: String, detail: String) -> some View {
        let on = model.preferredInputUID == uid
        return Button {
            model.chooseInput(uid)
            withAnimation(.easeOut(duration: 0.25)) { micMenuOpen = false }
        } label: {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(name)
                        .font(Theme.body(15, weight: .semibold))
                        .foregroundStyle(Theme.foreground)
                    Text(detail)
                        .font(Theme.body(12.5))
                        .foregroundStyle(Theme.lede)
                }
                Spacer(minLength: 0)
                if on {
                    Text("On").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan)
                }
            }
            .padding(10)
            .frame(minHeight: 44)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 12).fill(on ? RecordingTokens.segOn : .clear))
            .contentShape(Rectangle())
        }
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    // MARK: Counter, wave, line, hint

    @ViewBuilder
    private func centre(seconds: Double) -> some View {
        if checking {
            checkCentre
        } else {
            liveCentre(seconds: seconds)
        }
    }

    /// Before the take: the microphone the take will read and the room's level now.
    private var checkCentre: some View {
        VStack(spacing: 16) {
            Text("Check the room")
                .font(Theme.mono(12))
                .tracking(RecordingTokens.eyebrowTracking)
                .foregroundStyle(RecordingTokens.onSunset.opacity(0.85))

            Text(model.currentInput?.name ?? "No microphone")
                .font(Theme.serif(26, weight: .semibold))
                .multilineTextAlignment(.center)
                .lineLimit(2)
                .minimumScaleFactor(0.7)
                .frame(maxWidth: 320)

            if let kind = model.currentInput?.kindLabel {
                Text(kind.uppercased())
                    .font(Theme.mono(12))
                    .tracking(12 * 0.08)
                    .foregroundStyle(RecordingTokens.onSunset.opacity(0.85))
            }

            micMeter(width: 200, height: 5)
                .padding(.top, 6)

            Text("Speak normally and watch the bar. Nothing is recorded until you tap Start.")
                .font(Theme.body(15))
                .lineSpacing(15 * 1.4 - 19)
                .foregroundStyle(RecordingTokens.onSunset.opacity(0.85))
                .multilineTextAlignment(.center)
                .frame(maxWidth: 300)
                .padding(.top, 4)
        }
        .padding(.horizontal, 28)
        .frame(maxHeight: .infinity)
    }

    private func liveCentre(seconds: Double) -> some View {
        let clock = RecordingClock.format(seconds)
        let line = model.isPaused ? "" : model.latestLine
        return VStack(spacing: 34) {
            VStack(spacing: 12) {
                Text(clock)
                    .shadow(color: .white.opacity(0.45), radius: 11)
                    .font(Theme.mono(88, scales: false))   // the timer is a graphic: fixed
                    .monospacedDigit()
                    .tracking(-0.05 * 88)
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("Recorded \(RecordingClock.spoken(seconds))")
                    .accessibilityAddTraits(.updatesFrequently)

                micMeter()
            }

            MarkerWave(
                running: model.isLive && !model.isPaused,
                markers: model.markers,
                onMark: { model.mark(at: seconds) }
            )

            VStack(spacing: 6) {
                // The line before, smaller and dimmer, so overlapping talk does not flicker.
                Text(model.isPaused ? "" : model.previousLine)
                    .font(Theme.serif(17))
                    .lineSpacing(17 * 1.4 - 21.5)
                    .opacity(0.55)
                    .multilineTextAlignment(.center)
                    .lineLimit(2)
                    .frame(maxWidth: 320, minHeight: 24, alignment: .bottom)
                    .accessibilityHidden(true)
                Text(line)
                    .font(Theme.serif(21))
                    // leading-[1.45]: 30.45 pt a line; Source Serif 4's own line is ~28.75 pt.
                    .lineSpacing(21 * 1.45 - 28.75)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 320, minHeight: 62, alignment: .top)
                    .id(line)
                    .transition(.opacity)
                    .animation(.easeOut(duration: 0.5), value: line)
            }

            Text((RecordingFaceRules.hintLine(count: model.markers.count, coach: model.showMarkHint) ?? " ").uppercased())
                .font(Theme.mono(12))
                .tracking(12 * 0.1)
                .foregroundStyle(RecordingTokens.onSunset.opacity(0.85))
                .padding(.top, -18)
        }
        .padding(.horizontal, 28)
        .frame(maxHeight: .infinity)
    }

    /// The room's level: near the foot in a quiet room, at the top when the room clips. It is fed
    /// from the first buffer, so both show in the first second, on the check screen and the take.
    private func micMeter(width: CGFloat = 132, height: CGFloat = 3) -> some View {
        let fill = CaptureInputRules.meterFill(peak: model.micPeak)
        return GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(RecordingTokens.onSunset.opacity(0.22))
                Capsule()
                    .fill(RecordingTokens.onSunset)
                    .frame(width: max(0, geo.size.width * fill))
            }
        }
        .frame(width: width, height: height)
        .animation(.linear(duration: 0.1), value: fill)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Microphone level")
        .accessibilityValue("\(Int((fill * 100).rounded())) percent")
    }

    // MARK: Notices

    @ViewBuilder
    private func notice(seconds: Double) -> some View {
        // A take that has stopped keeping audio outranks the call and battery notes.
        if model.audioProblem == nil, let cause = InterruptionCopy.active(interruptedAt: model.interruptedAt, lowBattery: model.lowBattery) {
            let text = InterruptionCopy.notice(
                cause: cause,
                mac: false,
                deviceName: RecordingDevice.name,
                batteryLevel: model.lowBattery,
                clock: RecordingClock.format(seconds)
            )
            let noticeLayout = typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12))
                : AnyLayout(HStackLayout(spacing: 12))
            noticeLayout {
                Text(text.text)
                    .font(Theme.body(14))
                    .lineSpacing(14 * 0.45 - 3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button {
                    if cause == .call { Task { await model.resumeAfterInterruption() } } else { model.dismissBattery() }
                } label: {
                    Text(text.primary)
                        .font(Theme.body(14, weight: .semibold))
                        .foregroundStyle(Color(hex: 0xB8336E))
                        .padding(.horizontal, 14)
                        .frame(minHeight: 36)
                        .background(Capsule().fill(RecordingTokens.onSunset))
                }
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 16)
            .background(RoundedRectangle(cornerRadius: 20).fill(RecordingTokens.onSunset.opacity(0.14)))
            .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(RecordingTokens.onSunset.opacity(0.35), lineWidth: 0.5))
            .padding(.horizontal, 28)
            .padding(.bottom, 16)
            .transition(.move(edge: .bottom).combined(with: .opacity))
            .accessibilityAddTraits(.isModal)
        } else if let health = model.notice(at: seconds) {
            RecordingHealthNoticeCard(
                notice: health,
                onPrimary: {
                    // The audio problems end in Stop and save: what was kept is the take.
                    if health.kind == .audio { Task { await model.done() }; return }
                    model.dismissNotice(health.kind)
                    if health.kind == .storage { router.push(.settings) }
                },
                onSecondary: {
                    model.dismissNotice(health.kind)
                    if health.kind == .long { Task { await model.done() } }
                }
            )
        }
    }

    // MARK: Transport

    @ViewBuilder
    private func transport(seconds: Double, bottomInset: CGFloat) -> some View {
        if checking {
            startButton(bottomInset: bottomInset)
        } else {
            transportBar(seconds: seconds, bottomInset: bottomInset)
        }
    }

    /// The check screen's one action: begin the take on the microphone and level just checked.
    private func startButton(bottomInset: CGFloat) -> some View {
        Button {
            Task { await model.beginIfNeeded() }
        } label: {
            Text("Start recording")
                .font(Theme.body(17, weight: .semibold))
                .foregroundStyle(Theme.pink)
                .padding(.horizontal, 36)
                .frame(minHeight: 64)
                .background(Capsule().fill(RecordingTokens.onSunset))
                .shadow(color: .black.opacity(0.25), radius: 20, y: 16)
        }
        .buttonStyle(PressScaleStyle(scale: 0.96))
        .accessibilityLabel("Start recording")
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 28)
        // The prototype's 52 pt; the home-indicator inset is already part of it.
        .padding(.bottom, max(16, 52 - bottomInset))
    }

    private func transportBar(seconds: Double, bottomInset: CGFloat) -> some View {
        HStack(spacing: 28) {
            RoundButton(
                label: model.isPaused ? "Resume recording" : "Pause recording",
                systemImage: model.isPaused ? "play.fill" : "pause.fill",
                disabled: model.interruptedAt != nil || model.phase != .live || model.audioProblem?.endsTheTake == true
            ) { Task { await model.togglePause() } }

            Button {
                Task { await model.done() }
            } label: {
                Text("Done")
                    .font(Theme.body(17, weight: .semibold))
                    .foregroundStyle(Theme.pink)
                    .padding(.horizontal, 36)
                    .frame(minHeight: 64)
                    .background(Capsule().fill(RecordingTokens.onSunset))
                    .shadow(color: .black.opacity(0.25), radius: 20, y: 16)
            }
            .buttonStyle(PressScaleStyle(scale: 0.96))
            .accessibilityLabel("Done")

            RoundButton(
                label: "Your notes",
                systemImage: "text.alignleft",
                pressed: notesOpen,
                badge: model.notes.count
            ) { withAnimation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.3)) { notesOpen.toggle() } }
        }
        .padding(.horizontal, 28)
        // The prototype's 52 pt; the home-indicator inset is already part of it.
        .padding(.bottom, max(16, 52 - bottomInset))
    }
}

/// Pause, notes: 58 glass rounds on the sunset ground.
private struct RoundButton: View {
    let label: String
    let systemImage: String
    var disabled = false
    var pressed: Bool?
    var badge = 0
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                Image(systemName: systemImage)
                    .font(.system(size: 18, weight: .semibold))
                    .frame(width: 58, height: 58)
                    .background(Circle().fill(RecordingTokens.onSunset.opacity(pressed == true ? 0.28 : 0.14)))
                    .overlay(Circle().strokeBorder(RecordingTokens.onSunset.opacity(0.4), lineWidth: 0.5))
            
                if badge > 0 {
                    Text("\(badge)")
                        .font(Theme.body(12, weight: .semibold))
                        .foregroundStyle(Theme.pink)
                        .padding(.horizontal, 6)
                        .frame(minWidth: 20, minHeight: 20)
                        .background(Capsule().fill(RecordingTokens.onSunset))
                        .offset(x: 4, y: -4)
                }
            }
        }
        .buttonStyle(PressScaleStyle(scale: 0.96))
        .disabled(disabled)
        .opacity(disabled ? 0.5 : 1)
        .accessibilityLabel(label)
        .accessibilityAddTraits(pressed == true ? .isSelected : [])
    }
}

// MARK: - The wave

/// 48 bars, each with its own opacity, height, speed and delay (design prototype "Recording").
/// Animated while recording; still while paused and, under Reduce Motion, at their full height.
/// It is one button: a tap drops a marker, which stays as a white pin with a cyan ripple ring that
/// plays once.
private struct MarkerWave: View {
    let running: Bool
    let markers: [Double]
    let onMark: () -> Void

    private struct Bar {
        let h: CGFloat, o: Double, s: Double, d: Double
    }

    private static let bars: [Bar] = (0..<48).map { i in
        let n = abs(sin(Double(i) * 1.21) * 0.6 + sin(Double(i) * 0.37) * 0.4)
        let edge = 1 - abs(Double(i) - 23.5) / 30
        return Bar(
            h: CGFloat((14 + n * 100 * edge).rounded()),
            o: 0.3 + n * 0.65,
            s: 0.9 + Double(i % 6) * 0.2,
            d: Double(i % 9) * 0.11
        )
    }

    var body: some View {
        Button(action: onMark) {
            GeometryReader { geo in
                ZStack(alignment: .topLeading) {
                    HStack(spacing: 4) {
                        ForEach(0..<Self.bars.count, id: \.self) { i in
                            WaveBar(bar: Self.bars[i], running: running)
                        }
                    }
                    // `flex justify-center` with shrink-0 bars: on a narrow phone the row overflows
                    // evenly on both sides instead of from the leading edge.
                    .fixedSize()
                    .frame(width: geo.size.width, height: geo.size.height, alignment: .center)

                    ForEach(Array(markers.enumerated()), id: \.offset) { index, t in
                        let x = geo.size.width * RecordingFaceRules.markPinX(t: t, index: index) / 100
                        MarkerPin().position(x: x + 3, y: 11)
                        MarkerRipple().position(x: x + 3, y: 6)
                    }
                }
            }
            .frame(height: 150)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Tap to mark this moment")
    }

    private struct WaveBar: View {
        let bar: Bar
        let running: Bool
        @State private var high = false
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            RoundedRectangle(cornerRadius: 2)
                .fill(RecordingTokens.onSunset)
                .frame(width: 4, height: bar.h)
                .opacity(bar.o)
                // `wv`: scaleY .2 to 1 and back, `bar.s` seconds a cycle, started after `bar.d`.
                .scaleEffect(y: running && !reduceMotion ? (high ? 1 : 0.2) : 1)
                .onAppear { restart() }
                .onChange(of: running) { _ in restart() }
                .accessibilityHidden(true)
        }

        private func restart() {
            high = false
            guard running, !reduceMotion else { return }
            withAnimation(.easeInOut(duration: bar.s / 2).delay(bar.d).repeatForever(autoreverses: true)) { high = true }
        }
    }

    /// `h-1.5 w-1.5 rounded-full bg-on-sunset shadow-[0_0_10px_currentColor]`.
    private struct MarkerPin: View {
        var body: some View {
            Circle().fill(RecordingTokens.onSunset)
                .frame(width: 6, height: 6)
                .shadow(color: RecordingTokens.onSunset, radius: 5)
                .accessibilityHidden(true)
        }
    }

    /// `animate-ripple`: a cyan ring grows from .3 to 3 and fades, once (.9 s).
    private struct MarkerRipple: View {
        @State private var played = false

        var body: some View {
            Circle()
                .strokeBorder(Theme.cyan, lineWidth: 1.5)
                .shadow(color: Theme.cyan, radius: 8)
                .frame(width: 40, height: 40)
                .scaleEffect(played ? 3 : 0.3)
                .opacity(played ? 0 : 0.95)
                .allowsHitTesting(false)
                .onAppear { withAnimation(.easeOut(duration: 0.9)) { played = true } }
                .accessibilityHidden(true)
        }
    }
}

/// Two VHS tracking bars, 3 px and 9 px, drifting down in 2.4 s linear and starting over; the
/// second runs 1.1 s ahead (`animation-delay: -1.1s`).
private struct TrackingBars: View {
    let height: CGFloat

    var body: some View {
        ZStack(alignment: .top) {
            TrackingBar(height: height, thickness: 3, opacity: 0.35, phase: 0)
            TrackingBar(height: height, thickness: 9, opacity: 0.12, phase: 1.1 / 2.4)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .accessibilityHidden(true)
    }
}

private struct TrackingBar: View {
    let height: CGFloat
    let thickness: CGFloat
    let opacity: Double
    /// Fraction of the cycle already elapsed at the start (a negative CSS delay).
    let phase: Double
    @State private var moving = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        // top: -8 % to 108 % of the screen.
        let start = height * (-0.08 + 1.16 * phase)
        return Rectangle()
            .fill(RecordingTokens.onSunset.opacity(opacity))
            .frame(height: thickness)
            .offset(y: moving ? height * 1.08 : start)
            .onAppear {
                guard !reduceMotion else { return }
                let full = 2.4
                // Run out the rest of the first cycle, then loop the whole one.
                withAnimation(.linear(duration: full * (1 - phase))) { moving = true }
                DispatchQueue.main.asyncAfter(deadline: .now() + full * (1 - phase)) {
                    moving = false
                    withAnimation(.linear(duration: full).repeatForever(autoreverses: false)) { moving = true }
                }
            }
    }
}

// MARK: - Notes

/// Typed notes while recording (prototype "Your notes"): a glass sheet rising over the controls
/// with the notes so far, each stamped with its moment, and a field. Kept apart from the transcript
/// and merged into the outcome. The grabber closes it.
private struct RecordingNotes: View {
    @ObservedObject var model: RecordingModel
    let geo: GeometryProxy
    let onClose: () -> Void
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 0)
            TimelineView(.periodic(from: .now, by: 1)) { context in
                let seconds = model.seconds(at: context.date)
                VStack(spacing: 0) {
                    Button(action: onClose) {
                        Capsule().fill(Theme.dim.opacity(0.5)).frame(width: 38, height: 5)
                            .frame(maxWidth: .infinity, minHeight: 44)
                    }
                    .accessibilityLabel("Hide notes")

                    ScrollViewReader { proxy in
                        ScrollView {
                            VStack(spacing: 0) {
                                ForEach(model.notes) { n in
                                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                                        Text(RecordingClock.format(n.t))
                                            .font(Theme.mono(12))
                                            .foregroundStyle(Theme.cyan)
                                        Text(n.text)
                                            .font(Theme.body(15))
                                            .lineSpacing(15 * 0.4 - 3)
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                    }
                                    .padding(.vertical, 10)
                                    .overlay(alignment: .bottom) { Rectangle().fill(Theme.foreground.opacity(0.1)).frame(height: 1) }
                                    .id(n.id)
                                }
                            }
                        }
                        .onChange(of: model.notes.count) { _ in
                            if let last = model.notes.last { withAnimation { proxy.scrollTo(last.id, anchor: .bottom) } }
                        }
                    }

                    HStack(spacing: 8) {
                        TextField("", text: $draft, prompt: Text("Note at \(RecordingClock.format(seconds))").foregroundColor(Theme.dim))
                            .font(Theme.body(16))
                            .submitLabel(.send)
                            .focused($focused)
                            .onSubmit { commit(seconds) }
                            .accessibilityLabel("Note")
                            .padding(.horizontal, 16)
                            .frame(minHeight: 50)
                            .recordingGlass(RoundedRectangle(cornerRadius: 14))
                        Button { commit(seconds) } label: {
                            Image(systemName: "arrow.right")
                                .font(.system(size: 16, weight: .semibold))
                                .foregroundStyle(RecordingTokens.onSunset)
                                .frame(width: 50, height: 50)
                                .background(RoundedRectangle(cornerRadius: 14).fill(Theme.sunset))
                        }
                        .accessibilityLabel("Save note")
                    }
                    .padding(.top, 14)
                }
            }
            .padding(.horizontal, 28)
            .padding(.top, 8)
            .padding(.bottom, 24)
            .frame(maxHeight: geo.size.height * 0.58)
            .fixedSize(horizontal: false, vertical: false)
            .foregroundStyle(Theme.foreground)
            .recordingGlassSheet(UnevenRoundedRectangleShape(top: 30))
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Your notes")
        }
        .ignoresSafeArea(edges: .bottom)
        .onAppear { focused = true }
    }

    private func commit(_ seconds: Double) {
        guard !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        model.addNote(at: seconds, text: draft)
        draft = ""
    }
}

/// Rounded top corners only (`rounded-b-none rounded-t-sheet`).
private struct UnevenRoundedRectangleShape: Shape {
    let top: CGFloat

    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: rect.minX, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.minX, y: rect.minY + top))
        p.addArc(center: CGPoint(x: rect.minX + top, y: rect.minY + top), radius: top, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
        p.addLine(to: CGPoint(x: rect.maxX - top, y: rect.minY))
        p.addArc(center: CGPoint(x: rect.maxX - top, y: rect.minY + top), radius: top, startAngle: .degrees(270), endAngle: .degrees(0), clockwise: false)
        p.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        p.closeSubpath()
        return p
    }
}

// MARK: - Recovery states

/// A recovery state on the recording screen (design handoff v5.1, "Recovery states"): what
/// happened, what was kept, what to do. The same glass card as the call and battery notice, with its
/// label and title, and one or two buttons.
private struct RecordingHealthNoticeCard: View {
    let notice: RecordingNotice
    let onPrimary: () -> Void
    let onSecondary: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            EyebrowText(text: notice.tag, color: RecordingTokens.onSunset.opacity(0.9), tracking: 12 * 0.1)
            Text(notice.title)
                .font(Theme.body(17, weight: .bold))
                .padding(.top, 4)
            Text(notice.body)
                .font(Theme.body(14))
                .lineSpacing(14 * 0.45 - 3)
                .padding(.top, 4)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Button(action: onPrimary) {
                    Text(notice.primary)
                        .font(Theme.body(14, weight: .semibold))
                        .foregroundStyle(Theme.pink)
                        .padding(.horizontal, 16)
                        .frame(minHeight: 44)
                        .background(Capsule().fill(RecordingTokens.onSunset))
                }
                if let secondary = notice.secondary {
                    Button(action: onSecondary) {
                        Text(secondary)
                            .font(Theme.body(14, weight: .semibold))
                            .padding(.horizontal, 16)
                            .frame(minHeight: 44)
                            .background(Capsule().fill(RecordingTokens.onSunset.opacity(0.14)))
                            .overlay(Capsule().strokeBorder(RecordingTokens.onSunset.opacity(0.4), lineWidth: 0.5))
                    }
                }
            }
            .padding(.top, 12)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 18)
        .padding(.vertical, 16)
        .background(RoundedRectangle(cornerRadius: 20).fill(RecordingTokens.onSunset.opacity(0.14)))
        .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(RecordingTokens.onSunset.opacity(0.35), lineWidth: 0.5))
        .padding(.horizontal, 28)
        .padding(.bottom, 16)
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(notice.tag)
    }
}

/// Between pressing Record and the take running. Loading the speech model takes several seconds on a phone, and nothing is
/// recorded until it is done, so the screen says so. Same look as the write-up screen: two turning reels, one italic line, a caption.
private struct GettingReadyView: View {
    let engine: String?

    var body: some View {
        let copy = RecordingStartCopy.lines(engine: engine)
        VStack(spacing: 24) {
            HStack(spacing: 26) {
                Reel(tone: .pink, seconds: 2.6)
                Rectangle().fill(RecordingTokens.hairline).frame(width: 64, height: 2)
                Reel(tone: .cyan, seconds: 1.7)
            }
            Text(copy.title)
                .font(Theme.serifItalic(26))
                .lineSpacing(26 * 0.03)
                .multilineTextAlignment(.center)
                .foregroundStyle(Theme.foreground)
            EyebrowText(text: copy.detail, color: Theme.pink, tracking: 12 * 0.1)
        }
        .padding(40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background.ignoresSafeArea())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.updatesFrequently)
    }
}
