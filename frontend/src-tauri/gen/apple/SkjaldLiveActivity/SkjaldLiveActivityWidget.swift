// LOCAL MODIFICATION (not produced by `tauri ios init`): widget extension that draws the
// recording Live Activity - timer + Stop only (design handoff §4: "Lock screen / Dynamic
// Island: timer + Stop only").

import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

private let ink = Color(red: 17 / 255, green: 17 / 255, blue: 16 / 255)
private let paper = Color(red: 250 / 255, green: 250 / 255, blue: 248 / 255)
private let record = Color(red: 181 / 255, green: 49 / 255, blue: 26 / 255)
private let muted = Color(red: 168 / 255, green: 162 / 255, blue: 154 / 255)

@main
struct SkjaldLiveActivityBundle: WidgetBundle {
  var body: some Widget {
    SkjaldRecordingLiveActivity()
  }
}

struct SkjaldRecordingLiveActivity: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: SkjaldRecordingAttributes.self) { context in
      HStack(spacing: 14) {
        StatusDot(paused: context.state.paused)
        VStack(alignment: .leading, spacing: 2) {
          Text(context.state.paused ? "PAUSED" : "RECORDING")
            .font(.system(size: 11, weight: .medium, design: .monospaced))
            .tracking(1.5)
            .foregroundStyle(context.state.paused ? muted : record)
          RecordingTimer(state: context.state)
            .font(.system(size: 30, weight: .semibold, design: .monospaced))
            .foregroundStyle(paper)
        }
        Spacer()
        StopButton()
      }
      .padding(.horizontal, 20)
      .padding(.vertical, 16)
      .activityBackgroundTint(ink)
      .activitySystemActionForegroundColor(paper)
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) {
          HStack(spacing: 8) {
            StatusDot(paused: context.state.paused)
            RecordingTimer(state: context.state)
              .font(.system(size: 22, weight: .semibold, design: .monospaced))
          }
          .padding(.leading, 6)
        }
        DynamicIslandExpandedRegion(.trailing) {
          StopButton()
        }
      } compactLeading: {
        StatusDot(paused: context.state.paused)
      } compactTrailing: {
        RecordingTimer(state: context.state)
          .font(.system(size: 14, weight: .semibold, design: .monospaced))
          .frame(maxWidth: 56)
      } minimal: {
        StatusDot(paused: context.state.paused)
      }
      .keylineTint(record)
    }
  }
}

private struct StatusDot: View {
  let paused: Bool
  var body: some View {
    Circle().fill(paused ? muted : record).frame(width: 8, height: 8)
  }
}

/// A running system timer while recording (it keeps counting with the app
/// suspended); the frozen elapsed time while paused.
private struct RecordingTimer: View {
  let state: SkjaldRecordingAttributes.ContentState
  var body: some View {
    if state.paused {
      Text(Self.format(state.elapsedSeconds)).monospacedDigit()
    } else {
      Text(timerInterval: state.timerStart...Date.distantFuture, countsDown: false).monospacedDigit()
    }
  }

  static func format(_ seconds: Double) -> String {
    let s = Int(seconds.rounded(.down))
    return s >= 3600
      ? String(format: "%d:%02d:%02d", s / 3600, (s % 3600) / 60, s % 60)
      : String(format: "%02d:%02d", s / 60, s % 60)
  }
}

private struct StopButton: View {
  var body: some View {
    Button(intent: StopRecordingIntent()) {
      Image(systemName: "stop.fill")
        .font(.system(size: 16, weight: .bold))
        .foregroundStyle(ink)
        .frame(width: 44, height: 44)
        .background(Circle().fill(paper))
    }
    .buttonStyle(.plain)
    .accessibilityLabel("Stop")
  }
}
