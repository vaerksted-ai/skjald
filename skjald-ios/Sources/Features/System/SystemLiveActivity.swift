import ActivityKit
import Foundation

/// The recording Live Activity (pink RECORDING, bars, timer, Stop) on the Lock Screen and in the
/// Dynamic Island. Started, updated and ended from `RecordingModel` (small additive hooks there);
/// the widget that draws it is the `SkjaldLiveActivity` extension. Stop is a `LiveActivityIntent`
/// (Shared/SkjaldRecordingActivity.swift) and arrives as a system action (`SystemActions`).
///
/// Buttons in a Live Activity need iOS 17; without Stop it is not worth showing, so below 17 nothing
/// is started. Everything here is a no-op when the person turned Live Activities off.
@MainActor
final class SystemLiveActivity {
    static let shared = SystemLiveActivity()

    /// `Activity<SkjaldRecordingAttributes>`, type-erased so the class can exist below iOS 17.
    private var activity: Any?

    /// `timerStart` is the recording start less paused time, so the system timer shows active time.
    func start(title: String, timerStart: Date) {
        guard #available(iOS 17.0, *) else { return }
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        end()
        let state = SkjaldRecordingAttributes.ContentState(paused: false, timerStart: timerStart, elapsedSeconds: 0)
        do {
            activity = try Activity.request(
                attributes: SkjaldRecordingAttributes(title: title),
                content: ActivityContent(state: state, staleDate: nil),
                pushType: nil)
        } catch {
            NSLog("[SystemLiveActivity] could not start: \(error)")
        }
    }

    /// `elapsed` is the active time in seconds; `paused` freezes the widget's timer at it.
    func update(paused: Bool, elapsed: Double) {
        guard #available(iOS 17.0, *), let activity = activity as? Activity<SkjaldRecordingAttributes> else { return }
        let state = SkjaldRecordingAttributes.ContentState(
            paused: paused, timerStart: Date().addingTimeInterval(-max(0, elapsed)), elapsedSeconds: max(0, elapsed))
        Task { await activity.update(ActivityContent(state: state, staleDate: nil)) }
    }

    func end() {
        guard #available(iOS 17.0, *) else { return }
        // Also ends one left over from a previous launch (a crash while recording).
        for leftover in Activity<SkjaldRecordingAttributes>.activities {
            Task { await leftover.end(nil, dismissalPolicy: .immediate) }
        }
        activity = nil
    }
}
