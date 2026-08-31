// Session-recording Live Activity bridge — Design C (iOS Dynamic Island).
//
// This shim is the Swift-side counterpart to the Rust module at
// `frontend/src-tauri/src/ios_live_activity.rs`. It exposes `@_cdecl`
// entry points the Rust bridge calls to start / update / end the
// ActivityKit Live Activity as `session-transition` events arrive.
//
// FOLLOW-UP REQUIRED before this ships to a device:
//   1. Add a Widget Extension target to `gen/apple/project.yml` that
//      declares a `Widget` implementing `ActivityAttributes`, wired to
//      the ContentState below. `xcodegen generate` will regenerate the
//      Xcode project against it.
//   2. Update the app entitlements plist to include Live Activities
//      capability (`NSSupportsLiveActivities` is already added to
//      `frontend/src-tauri/Info.plist`).
//   3. Verify `IPHONEOS_DEPLOYMENT_TARGET >= 16.1` in
//      `tauri.ios.conf.json` — ActivityKit requires it.
//   4. Physical device test on iPhone 14 Pro+ (Dynamic Island required
//      for the compact/expanded presentations to render).
//
// This file compiles as-is on iOS 16.1+ with ActivityKit linked. It
// intentionally avoids importing the Widget target's Activity type so
// the app target still builds without the Extension present.

#if canImport(ActivityKit)
import ActivityKit
import Foundation

/// Content state for the session recording Live Activity. Payload is
/// deliberately minimal — arch spec constrains it to
/// `{ meetingTitle, startedAt }`. No auth tokens, no user data.
@available(iOS 16.1, *)
public struct SessionRecordingAttributes: ActivityAttributes {
    public struct ContentState: Codable, Hashable {
        public var meetingTitle: String
        public var startedAt: Date

        public init(meetingTitle: String, startedAt: Date) {
            self.meetingTitle = meetingTitle
            self.startedAt = startedAt
        }
    }

    public let meetingId: String

    public init(meetingId: String) {
        self.meetingId = meetingId
    }
}

@available(iOS 16.1, *)
enum LiveActivityBridge {
    /// One active Live Activity per capture session — keyed by meetingId
    /// so `end` from a background thread finds the right activity to
    /// dismiss.
    private static var current: [String: Activity<SessionRecordingAttributes>] = [:]
    private static let queue = DispatchQueue(label: "skjald.live-activity.bridge")

    static func start(meetingId: String, meetingTitle: String, startedAt: Date) {
        queue.async {
            guard ActivityAuthorizationInfo().areActivitiesEnabled else {
                NSLog("skjald: Live Activities not enabled in Settings; skipping start for %@", meetingId)
                return
            }
            do {
                let attributes = SessionRecordingAttributes(meetingId: meetingId)
                let contentState = SessionRecordingAttributes.ContentState(
                    meetingTitle: meetingTitle,
                    startedAt: startedAt
                )
                if #available(iOS 16.2, *) {
                    let content = ActivityContent(state: contentState, staleDate: nil)
                    let activity = try Activity<SessionRecordingAttributes>.request(
                        attributes: attributes,
                        content: content,
                        pushType: nil // in-process updates only per arch spec §Known constraints
                    )
                    current[meetingId] = activity
                } else {
                    let activity = try Activity<SessionRecordingAttributes>.request(
                        attributes: attributes,
                        contentState: contentState,
                        pushType: nil
                    )
                    current[meetingId] = activity
                }
                NSLog("skjald: Live Activity started for %@", meetingId)
            } catch {
                NSLog("skjald: Live Activity start failed for %@: %@", meetingId, "\(error)")
            }
        }
    }

    static func end(meetingId: String) {
        queue.async {
            guard let activity = current.removeValue(forKey: meetingId) else { return }
            Task {
                if #available(iOS 16.2, *) {
                    await activity.end(
                        ActivityContent(state: activity.content.state, staleDate: nil),
                        dismissalPolicy: .immediate
                    )
                } else {
                    await activity.end(dismissalPolicy: .immediate)
                }
            }
        }
    }
}

// MARK: - C ABI for the Rust bridge

/// Start a Live Activity for the given meeting. Called from
/// `ios_live_activity::start_live_activity` in the Rust bridge on the
/// `intended → capturing` transition (Beat 3 signal at t=0).
@_cdecl("skjald_ios_live_activity_start")
public func skjald_ios_live_activity_start(
    _ meetingIdCStr: UnsafePointer<CChar>,
    _ meetingTitleCStr: UnsafePointer<CChar>,
    _ startedAtEpochSeconds: Int64
) {
    guard #available(iOS 16.1, *) else { return }
    let meetingId = String(cString: meetingIdCStr)
    let meetingTitle = String(cString: meetingTitleCStr)
    let startedAt = Date(timeIntervalSince1970: TimeInterval(startedAtEpochSeconds))
    LiveActivityBridge.start(meetingId: meetingId, meetingTitle: meetingTitle, startedAt: startedAt)
}

/// End the Live Activity for the given meeting. Called on any terminal
/// transition (`saved | failed | stopped`) — never let the island linger.
@_cdecl("skjald_ios_live_activity_end")
public func skjald_ios_live_activity_end(
    _ meetingIdCStr: UnsafePointer<CChar>
) {
    guard #available(iOS 16.1, *) else { return }
    let meetingId = String(cString: meetingIdCStr)
    LiveActivityBridge.end(meetingId: meetingId)
}
#endif // canImport(ActivityKit)
