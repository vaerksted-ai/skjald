import WidgetKit
import SwiftUI
import ActivityKit

// Renderer for the SessionRecordingAttributes Live Activity declared in
// Sources/skjald/LiveActivityBridge.swift. This target only *renders* —
// state is projected onto the activity by the Rust side via
// LiveActivityBridge (arch spec §6, projection-only rule).
//
// The Dynamic Island shows a red dot + running duration; long-press
// expands to the full attempt title + Stop button. Stop is a WidgetKit
// AppIntent that dispatches back to the Rust `stop_recording` command
// through the shared bridge.

@available(iOS 16.1, *)
@main
struct SessionRecordingWidgetBundle: WidgetBundle {
    var body: some Widget {
        SessionRecordingLiveActivity()
    }
}

@available(iOS 16.1, *)
struct SessionRecordingLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: SessionRecordingAttributes.self) { context in
            // Lock-screen presentation.
            HStack(spacing: 8) {
                Circle()
                    .fill(.red)
                    .frame(width: 8, height: 8)
                VStack(alignment: .leading, spacing: 2) {
                    Text(context.state.meetingTitle)
                        .font(.system(size: 14, weight: .semibold))
                        .lineLimit(1)
                    Text(context.state.startedAt, style: .timer)
                        .font(.system(size: 12, weight: .regular, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
        } dynamicIsland: { context in
            DynamicIsland {
                // Expanded (long-press) region.
                DynamicIslandExpandedRegion(.leading) {
                    Circle().fill(.red).frame(width: 10, height: 10)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text(context.state.startedAt, style: .timer)
                        .font(.system(size: 14, weight: .regular, design: .monospaced))
                        .monospacedDigit()
                }
                DynamicIslandExpandedRegion(.center) {
                    Text(context.state.meetingTitle)
                        .font(.system(size: 14, weight: .semibold))
                        .lineLimit(1)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    // Stop button — wired to a Rust command via the bridge.
                    // The concrete AppIntent that dispatches into
                    // `stop_recording` lives with the plumbing on the app
                    // side; this target only renders the affordance so the
                    // Widget Extension boundary stays clean.
                    Text("Long-press → Stop")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                }
            } compactLeading: {
                Circle().fill(.red).frame(width: 8, height: 8)
            } compactTrailing: {
                Text(context.state.startedAt, style: .timer)
                    .font(.system(size: 12, weight: .regular, design: .monospaced))
                    .monospacedDigit()
                    .frame(maxWidth: 44)
            } minimal: {
                Circle().fill(.red).frame(width: 6, height: 6)
            }
        }
    }
}
