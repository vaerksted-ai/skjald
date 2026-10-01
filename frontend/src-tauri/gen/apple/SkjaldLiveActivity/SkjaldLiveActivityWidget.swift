// LOCAL MODIFICATION (not produced by `tauri ios init`): widget extension that draws the
// recording Live Activity and the Lock Screen / Control Center Record button.
//
// v5.1 design ("System integration"): Lock Screen = "RECORDING" in pink with a blinking-dot
// style marker, the mono timer, a pink waveform, and Mark and Stop buttons; Dynamic Island =
// compact pill with three pink bars and the timer, expanded with the timer, Mark and a pink Stop.
// Live Activities cannot animate freely, so the waveform is a fixed pattern (the prototype's).

import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

private let pink = Color(red: 1.0, green: 0.31, blue: 0.64)  // #FF4FA3
private let amber = Color(red: 1.0, green: 0.54, blue: 0.36)  // #FF8A5B
private let violet = Color(red: 0.48, green: 0.29, blue: 1.0)  // #7A4BFF
private let sheet = Color(red: 30 / 255, green: 27 / 255, blue: 52 / 255)  // rgba(30,27,52) of the dark sheet
private let fg = Color(red: 243 / 255, green: 238 / 255, blue: 246 / 255)  // #F3EEF6
private let dim = Color(red: 145 / 255, green: 137 / 255, blue: 176 / 255)  // #9189B0
private let key = Color(red: 42 / 255, green: 40 / 255, blue: 64 / 255)  // #2A2840
private let sunset = LinearGradient(colors: [amber, pink, violet], startPoint: .topLeading, endPoint: .bottomTrailing)

@main
struct SkjaldLiveActivityBundle: WidgetBundle {
  var body: some Widget {
    SkjaldRecordingLiveActivity()
    if #available(iOS 18.0, *) {
      SkjaldRecordControl()
    }
  }
}

/// Lock Screen and Control Center button: starts a recording (the app opens, announce first if on).
@available(iOS 18.0, *)
struct SkjaldRecordControl: ControlWidget {
  var body: some ControlWidgetConfiguration {
    StaticControlConfiguration(kind: "skjald.vaerksted.ai.record") {
      ControlWidgetButton(action: StartRecordingControlIntent()) {
        Label("Record", systemImage: "waveform")
      }
    }
    .displayName("Record")
    .description("Starts recording a meeting.")
  }
}

struct SkjaldRecordingLiveActivity: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: SkjaldRecordingAttributes.self) { context in
      VStack(alignment: .leading, spacing: 12) {
        HStack(spacing: 8) {
          Circle().fill(context.state.paused ? dim : pink).frame(width: 8, height: 8)
          Text(context.state.paused ? "PAUSED" : "RECORDING")
            .font(.system(size: 12, weight: .regular, design: .monospaced))
            .tracking(1.2)
            .foregroundStyle(context.state.paused ? dim : pink)
          Spacer()
          RecordingTimer(state: context.state)
            .font(.system(size: 26, weight: .regular, design: .monospaced))
            .foregroundStyle(fg)
        }
        WaveformBars(paused: context.state.paused)
        HStack(spacing: 8) {
          MarkButton(height: 40)
          StopButton(wide: true)
        }
      }
      .padding(.horizontal, 20)
      .padding(.vertical, 18)
      .activityBackgroundTint(sheet)
      .activitySystemActionForegroundColor(fg)
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) {
          VStack(alignment: .leading, spacing: 0) {
            Text(context.state.paused ? "Paused" : "Recording")
              .font(.system(size: 13, weight: .semibold)).foregroundStyle(context.state.paused ? dim : pink)
            RecordingTimer(state: context.state)
              .font(.system(size: 28, weight: .regular, design: .monospaced))
              .foregroundStyle(.white)
          }
          .padding(.leading, 6)
        }
        DynamicIslandExpandedRegion(.trailing) {
          HStack(spacing: 10) {
            MarkButton(height: 44, circle: true)
            StopButton(wide: false)
          }
        }
      } compactLeading: {
        ThreeBars(color: context.state.paused ? dim : pink)
      } compactTrailing: {
        RecordingTimer(state: context.state)
          .font(.system(size: 13, weight: .regular, design: .monospaced))
          .frame(maxWidth: 56)
      } minimal: {
        ThreeBars(color: context.state.paused ? dim : pink)
      }
      .keylineTint(pink)
    }
  }
}

/// 2 pt bars, 8/14/8 tall, as in the prototype's compact pill.
private struct ThreeBars: View {
  let color: Color
  var body: some View {
    HStack(spacing: 2) {
      ForEach([8, 14, 8], id: \.self) { h in Capsule().fill(color).frame(width: 2, height: CGFloat(h)) }
    }
  }
}

/// The prototype's 20 bar heights (8-30 of 34 pt), pink at 85%.
private struct WaveformBars: View {
  let paused: Bool
  private static let heights: [CGFloat] = [10, 18, 28, 16, 8, 22, 30, 14, 20, 26, 12, 18, 30, 10, 24, 16, 28, 12, 20, 8]
  var body: some View {
    HStack(alignment: .center, spacing: 3) {
      ForEach(Array(Self.heights.enumerated()), id: \.offset) { _, h in
        Capsule().fill((paused ? dim : pink).opacity(0.85)).frame(height: h)
      }
    }
    .frame(height: 34)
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

private struct MarkButton: View {
  let height: CGFloat
  var circle = false
  var body: some View {
    Button(intent: MarkRecordingIntent()) {
      Text("Mark")
        .font(.system(size: circle ? 12 : 14, weight: .semibold))
        .foregroundStyle(fg)
        .frame(maxWidth: circle ? height : .infinity)
        .frame(width: circle ? height : nil, height: height)
        .background(Capsule().fill(circle ? key : fg.opacity(0.08)))
        .overlay(Capsule().stroke(fg.opacity(circle ? 0 : 0.2), lineWidth: 0.5))
    }
    .buttonStyle(.plain)
    .accessibilityLabel("Add a mark")
  }
}

/// Lock Screen: a wide sunset pill with "Stop". Dynamic Island: a 44 pt pink disc with a white square.
private struct StopButton: View {
  let wide: Bool
  var body: some View {
    Button(intent: StopRecordingIntent()) {
      if wide {
        Text("Stop").font(.system(size: 14, weight: .bold)).foregroundStyle(.white)
          .frame(maxWidth: .infinity).frame(height: 40)
          .background(Capsule().fill(sunset))
      } else {
        RoundedRectangle(cornerRadius: 3).fill(.white).frame(width: 14, height: 14)
          .frame(width: 44, height: 44).background(Circle().fill(pink))
      }
    }
    .buttonStyle(.plain)
    .accessibilityLabel("Stop")
  }
}
