import SwiftUI

/// The shell's recording control, floating over the bottom of Home (components/ios/IosRecordBar.tsx).
///
/// Idle: the sunset Record pill, over a fade the list scrolls under. Import is in Home's top bar.
/// While recording, on the screens that are not the recording screen: a glass timer with pause and
/// stop, so a recording can always be ended (`HomeModel.recording` follows `RecordingModel`). Tapping the
/// timer goes back to the recording screen.
struct RecordDock: View {
    @EnvironmentObject private var model: HomeModel
    @EnvironmentObject private var router: AppRouter
    let bottomInset: CGFloat
    let onRecord: () -> Void
    @Environment(\.deskLayout) private var deskLayout
    @ObservedObject private var keyboard = HardwareKeyboard.shared
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        if let recording = model.recording {
            // The recording screen is its own control; on the iPad it sits beside this list.
            if router.path.last != .recording {
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    var live = recording
                    live.seconds = Int(RecordingModel.shared.seconds(at: context.date))
                    return ActiveRecordingDock(status: live, bottomInset: bottomInset, onReturn: { router.push(.recording) },
                                               onPauseResume: model.onPauseResume, onStop: model.onStop)
                }
            }
        } else {
            idle
        }
    }

    private var idle: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(spacing: 10))
            : AnyLayout(HStackLayout(spacing: 10))
        return layout {
            Button(action: onRecord) {
                HStack(spacing: 10) {
                    Circle().fill(Theme.onSunset).frame(width: 10, height: 10)
                    Text("Record").font(Theme.body(17, weight: .semibold))
                    // On the iPad shell with a keyboard attached: the shortcut (DeskShortcuts).
                    if deskLayout && keyboard.attached {
                        Text("\u{2318}R").font(Theme.mono(12)).opacity(0.75).accessibilityHidden(true)
                    }
                }
                .foregroundStyle(Theme.onSunset)
                .padding(.horizontal, 34)
                .frame(minHeight: 56)
                .background(Theme.sunsetDeep, in: Capsule())
                .glowing()
            }
            .buttonStyle(PressStyle(scale: 0.96))
            .accessibilityLabel("Record")
            .accessibilityHint(deskLayout && keyboard.attached ? "Command R" : "")
        }
        // The button sits in a centred glass capsule (padding 8, blur, hairline, shadow).
        .padding(8)
        .glass()
        .shadow(color: .black.opacity(0.28), radius: 16, y: 6)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 24)
        .padding(.top, 50)
        // 32 from the bottom (above the home indicator's inset when there is one)
        .padding(.bottom, max(32, bottomInset + 6))
        // The fade is the dock's own background: the list scrolls under it.
        .background(ScrollEdgeFade(edge: .bottom).ignoresSafeArea(edges: .bottom))
        .denseTypeSize()
    }
}

/// While recording: a glass timer with pause and stop (`animate-rise`, `glass`, py 6, pl 16, pr 6).
struct ActiveRecordingDock: View {
    let status: HomeRecordingStatus
    let bottomInset: CGFloat
    var onReturn: () -> Void = {}
    let onPauseResume: () -> Void
    let onStop: () -> Void

    private var clock: String {
        let h = status.seconds / 3600, m = (status.seconds % 3600) / 60, s = status.seconds % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%02d:%02d", m, s)
    }

    var body: some View {
        HStack(spacing: 12) {
            Button(action: onReturn) {
                HStack(spacing: 12) {
                    Circle().fill(Theme.pink).blipping()
                        .frame(width: 8, height: 8)
                    Text(clock).font(Theme.mono(15)).monospacedDigit().foregroundStyle(Theme.foreground)
                }
                .frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(PressStyle())
            .accessibilityLabel("Recording, \(clock)")
            .accessibilityHint("Goes back to the recording")
            Button(action: onPauseResume) {
                Group {
                    if status.isPaused { Icon(PlayGlyph(), size: 16, filled: true) } else { Icon(PauseGlyph(), size: 16, filled: true) }
                }
                .foregroundStyle(Theme.foreground).frame(width: 44, height: 44)
            }
            .buttonStyle(PressStyle())
            .accessibilityLabel(status.isPaused ? "Resume recording" : "Pause recording")
            Button(action: onStop) {
                Icon(SquareGlyph(), size: 14, filled: true).foregroundStyle(Theme.onSunset)
                    .frame(width: 44, height: 44).background(Theme.sunset, in: Circle())
            }
            .buttonStyle(PressStyle())
            .accessibilityLabel("Stop recording")
        }
        .padding(.vertical, 6).padding(.leading, 16).padding(.trailing, 6)
        .glass()
        .riseOnAppear()
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 14)
        .padding(.bottom, bottomInset + 28)
    }
}
