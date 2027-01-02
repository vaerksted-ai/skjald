import SwiftUI
import WatchKit

struct ContentView: View {
  @EnvironmentObject private var recorder: Recorder
  @EnvironmentObject private var transfer: Transfer
  @StateObject private var flow = RecordFlow()
  @ObservedObject private var launcher = Launcher.shared
  @Environment(\.scenePhase) private var scenePhase

  var body: some View {
    Group {
      if recorder.isRecording {
        RecordingView()
      } else if flow.active {
        ConsentView(flow: flow)
      } else {
        switch transfer.phase {
        case .sending(let item, let fraction): SendingView(item: item, fraction: fraction)
        case .delivered(let item): DeliveredView(item: item)
        // Queued and ready are not screens: they are the note under Record.
        case .idle, .waiting, .ready: IdleView(flow: flow)
        }
      }
    }
    .background(Color.black)
    .onChange(of: launcher.requests) { _ in startIfRequested() }
    .onChange(of: scenePhase) { phase in
      if phase == .active {
        startIfRequested()
        // Back in front after a call took the microphone: pick the recording up again. A pause the
        // person asked for is not touched (`PauseRules.resumesOnActivate`).
        recorder.resumeIfWaiting()
      }
    }
    .onAppear { startIfRequested() }
    .onChange(of: transfer.consentProgress) { flow.apply($0) }
  }

  private func startIfRequested() {
    if launcher.consume() { flow.begin(recorder: recorder, transfer: transfer) }
  }
}

// MARK: Start

/// The start screen: the line to say (when Announce is on) and one button, with one note under it. Saying
/// the line is the consent step, so there is no screen between this and recording, and no Cancel.
struct IdleView: View {
  @EnvironmentObject private var recorder: Recorder
  @EnvironmentObject private var transfer: Transfer
  @ObservedObject var flow: RecordFlow
  /// "Ended early at 41:08. Saved." until tapped away or the next recording starts.
  @AppStorage(EarlyEndNotice.key) private var earlyEnd = ""
  @AppStorage(Experiment.singleCAFKey) private var singleCAF = false
  @AppStorage(Experiment.streamKey) private var streamWhileRecording = true

  private var rules: ConsentRules { transfer.context.rules }
  /// The line is said here. Strict rules ask the phone instead, on their own screen.
  private var saysLine: Bool { rules.announce && !rules.strict }

  private var note: StartNote? {
    StartNote.pick(
      failure: flow.failure, endedEarly: earlyEnd, queued: isQueued, ready: readyInfo != nil,
      writingUpSince: transfer.writingUpSince)
  }

  private var isQueued: Bool {
    if case .waiting = transfer.phase { return true }
    return false
  }

  private var readyInfo: ReadyInfo? {
    if case .ready(_, let info) = transfer.phase { return info }
    return nil
  }

  var body: some View {
    FitOrScroll {
      VStack(alignment: .leading, spacing: 0) {
        if saysLine {
          Text(WatchCopy.t("Tell the room")).scaledFont(12).foregroundStyle(Palette.dim)
          Text("\u{201C}\(transfer.context.announceLine)\u{201D}").scaledFont(15, weight: .semibold)
            .fixedSize(horizontal: false, vertical: true).padding(.top, 4)
        } else if rules.strict {
          Text(WatchCopy.t("Everyone must agree before it records.")).scaledFont(12).foregroundStyle(Palette.dim)
        }
        Spacer(minLength: 4)
        Button { flow.press(recorder: recorder, transfer: transfer) } label: {
          Text(WatchCopy.t(saysLine ? "Said it, start" : "Record")).scaledFont(15, weight: .bold).frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.plain).foregroundStyle(.white).background(Palette.sunsetDeep).clipShape(Capsule())
        .overlay { Capsule().strokeBorder(Palette.sunsetRim, lineWidth: 1) }
        noteRow
        if !saysLine { Spacer(minLength: 4) }

        #if DEBUG
          // Spike switches, see Experiment.swift: debug builds only, not product UI.
          Toggle("One CAF file", isOn: $singleCAF).font(.footnote)
          Toggle("Send while recording", isOn: $streamWhileRecording).font(.footnote)
          if !Experiment.lastRun.isEmpty { Text(Experiment.lastRun).scaledFont(10, design: .monospaced).foregroundStyle(.secondary) }
          if !Experiment.lastRecovery.isEmpty { Text(Experiment.lastRecovery).scaledFont(10, design: .monospaced).foregroundStyle(Palette.amber) }
        #endif
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
  }

  /// One row under Record, or nothing. Failures and an early end read in pink, and the early end goes
  /// away with a tap; "Ready" is the one row that is a button.
  @ViewBuilder private var noteRow: some View {
    switch note {
    case .failure(let text):
      NoteRow(dot: Palette.pink, text: text, color: Palette.pink, border: Palette.pink.opacity(0.5))
    case .endedEarly(let text):
      Button { earlyEnd = "" } label: {
        NoteRow(dot: Palette.pink, text: text, color: Palette.pink, border: Palette.pink.opacity(0.5))
      }
      .buttonStyle(.plain)
    case .queued:
      NoteRow(dot: Palette.amber, text: WatchCopy.t("Waiting for iPhone"), color: Palette.waiting, border: Palette.hairline, blinks: true)
    case .ready:
      Button {
        if let info = readyInfo {
          transfer.openOnPhone(info)
          transfer.dismissDelivered()
        }
      } label: {
        NoteRow(dot: nil, text: "\(WatchCopy.t("Ready on iPhone")) \u{00B7} \(WatchCopy.t("Open"))", color: Palette.cyan, border: Palette.cyan, bold: true)
      }
      .buttonStyle(.plain)
    case .writingUp:
      NoteRow(dot: Palette.dim, text: WatchCopy.t(Routing.writingUpText(processOn: transfer.context.processOn)), color: Palette.body, border: Palette.hairline)
    case nil:
      EmptyView()
    }
  }
}

/// The status row: a capsule with an optional dot and one line. Several lines are fine for a long failure.
struct NoteRow: View {
  var dot: Color?
  var text: String
  var color: Color
  var border: Color
  var blinks = false
  var bold = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var on = false

  var body: some View {
    HStack(alignment: .top, spacing: 8) {
      if let dot {
        Circle().fill(dot).frame(width: 8, height: 8).padding(.top, 4)
          .opacity(blinks && !on ? 0.25 : 1)
          .accessibilityHidden(true)
      }
      Text(text).scaledFont(12, weight: bold ? .semibold : .regular).foregroundStyle(color)
        .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
      Spacer(minLength: 0)
    }
    .padding(.horizontal, 12).padding(.vertical, 6).frame(minHeight: 32)
    .overlay(RoundedRectangle(cornerRadius: 16).stroke(border, lineWidth: 1))
    .padding(.top, 8)
    .onAppear {
      if blinks && !reduceMotion { withAnimation(.easeInOut(duration: 0.8).repeatForever()) { on = true } } else { on = true }
    }
  }
}

// MARK: Strict rules (v5.1 "Watch consent")

/// Everyone must agree: ask the phone, then wait for the count. Saying the line is on the start screen.
struct ConsentView: View {
  @EnvironmentObject private var recorder: Recorder
  @EnvironmentObject private var transfer: Transfer
  @ObservedObject var flow: RecordFlow

  private struct Copy {
    var title: String
    var body: String
    var go: String
    var enabled = true
  }

  private var copy: Copy {
    switch flow.step {
    case .waiting(let agreed, let total):
      let ready = flow.step.canStart
      return Copy(title: WatchCopy.agreed(agreed, of: total), body: WatchCopy.t("Asking on your iPhone."), go: ready ? WatchCopy.t("Start recording") : WatchCopy.t("Waiting\u{2026}"), enabled: ready)
    case .strict, .announce, .none:  // only `.strict` opens this screen
      return Copy(title: WatchCopy.t("Everyone must agree"), body: WatchCopy.t("Participants confirm on your iPhone first."), go: WatchCopy.t("Ask on iPhone"))
    }
  }

  var body: some View {
    let copy = copy
    FitOrScroll {
      VStack(alignment: .leading, spacing: 4) {
        Text(copy.title).scaledFont(20, weight: .bold).tracking(-0.4)
        Text(copy.body).scaledFont(12).foregroundStyle(Palette.body).fixedSize(horizontal: false, vertical: true)
        if let failure = flow.failure { Text(failure).scaledFont(12).foregroundStyle(Palette.pink) }
        Spacer(minLength: 4)
        Button(action: go) {
          Text(copy.go).scaledFont(14, weight: .bold).frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.plain).foregroundStyle(.white)
        .background(Palette.sunsetDeep.opacity(copy.enabled ? 1 : 0.35)).clipShape(Capsule())
        .disabled(!copy.enabled)
        // Stays under every step: on the waiting step it also withdraws the request on the phone.
        Button { flow.cancel(transfer: transfer) } label: {
          Text(WatchCopy.t("Cancel")).scaledFont(13, weight: .semibold).frame(maxWidth: .infinity, minHeight: 34)
        }
        .buttonStyle(.plain).foregroundStyle(.white).background(Palette.key).clipShape(Capsule())
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
  }

  private func go() {
    switch flow.step {
    case .waiting: flow.startAfterAgreement(recorder: recorder, transfer: transfer)
    case .strict, .announce, .none: flow.askPhone(transfer: transfer)
    }
  }
}

// MARK: Recording

struct RecordingView: View {
  @EnvironmentObject private var recorder: Recorder
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var blink = false
  /// "Marked" shows in the status slot for a moment after a tap on the wave.
  @State private var markedAt: Date?
  /// When the finger came down on Stop; nil when it is not held. Drives the pill's fill (`HoldToStop.fill`).
  @State private var holdStart: Date?
  /// The hold completed and Stop fired, so letting go is not a tap.
  @State private var holdFired = false

  var body: some View {
    FitOrScroll {
      VStack(spacing: 4) {
        HStack {
          HStack(spacing: 5) {
            Circle().fill(Palette.pink).frame(width: 7, height: 7).opacity(recorder.paused || blink ? 1 : 0.25)
            Text(WatchCopy.t(recorder.paused ? "PAUSED" : "REC")).scaledFont(12, design: .monospaced).foregroundStyle(Palette.pink)
          }
          Spacer()
        }
        // A graphic: fixed size, like the phone's timer.
        Text(timeString(recorder.elapsed)).font(.system(size: 38, design: .monospaced)).tracking(-1.5).monospacedDigit()
          .accessibilityLabel(Self.spokenTime(recorder.elapsed))
        Button { mark() } label: {
          Waveform(level: recorder.level)
        }
        .buttonStyle(.plain)
        .disabled(recorder.paused)
        .accessibilityLabel(WatchCopy.t("Mark this moment"))
        if recorder.waitingToResume {
          Button { recorder.resumeIfWaiting() } label: {
            Text(WatchCopy.t("Paused. Tap to continue")).scaledFont(13, weight: .semibold).frame(maxWidth: .infinity, minHeight: 36)
          }
          .buttonStyle(.plain).foregroundStyle(Palette.pink)
          .background(Capsule().stroke(Palette.pink, lineWidth: 1))
          .accessibilityLabel(WatchCopy.t("Recording is paused. Continue recording"))
        } else {
          statusText
        }
        Spacer(minLength: 2)
        HStack(spacing: 8) {
          stopPill
          pauseButton
        }
      }
      .padding(.horizontal, 6)
    }
    .onAppear {
      if reduceMotion { blink = true } else { withAnimation(.easeInOut(duration: 0.6).repeatForever()) { blink = true } }
    }
  }

  /// One slot under the wave: the pause, a moment of "Marked" after a tap, else the reassurance.
  private var statusText: some View {
    let marked = markedAt != nil && !recorder.paused
    return Text(WatchCopy.t(recorder.paused ? "Paused" : (marked ? "Marked" : "Saved on watch")))
      .scaledFont(12, design: .monospaced)
      .foregroundStyle(recorder.paused || marked ? Palette.pink : Palette.dim)
      .frame(maxWidth: .infinity, minHeight: 14)
  }

  /// Press and hold (`HoldToStop`): the glass pill fills left to right with the deep sunset gradient
  /// (the bright one is too light for the white label) and stops when full. The label says "Hold to
  /// stop", so a tap that lets go early needs no hint of its own. Assistive technologies activate it
  /// like a button: a plain stop, no hold.
  private var stopPill: some View {
    TimelineView(.animation(paused: holdStart == nil)) { context in
      let held = holdStart.map { context.date.timeIntervalSince($0) } ?? 0
      let fill = holdFired ? 1 : HoldToStop.fill(heldFor: held)
      ZStack(alignment: .leading) {
        Capsule().fill(Palette.glass)
        GeometryReader { proxy in
          Capsule().fill(Palette.sunsetDeepAcross)
            .frame(width: reduceMotion ? proxy.size.width : proxy.size.width * fill)
            .opacity(reduceMotion ? fill : 1)
        }
        HStack(spacing: 8) {
          RoundedRectangle(cornerRadius: 3).fill(.white).frame(width: 12, height: 12)
          Text(WatchCopy.t("Hold to stop")).scaledFont(13, weight: .bold).lineLimit(1).minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity, minHeight: 44)
      }
    }
    .clipShape(Capsule())
    .overlay(Capsule().stroke(Palette.hairline, lineWidth: 0.5))
    .contentShape(Capsule())
    .onLongPressGesture(minimumDuration: HoldToStop.seconds, maximumDistance: 30) {
      holdFired = true
      stopNow()
    } onPressingChanged: { pressing in
      if pressing {
        holdFired = false
        holdStart = Date()
      } else {
        holdStart = nil
      }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(WatchCopy.t("Stop recording"))
    .accessibilityAddTraits(.isButton)
    .accessibilityAction { stopNow() }
  }

  private var pauseButton: some View {
    Button {
      if recorder.paused { recorder.resume() } else { recorder.pause() }
    } label: {
      Image(systemName: recorder.paused ? "play.fill" : "pause.fill").font(.system(size: 15, weight: .bold))
        .frame(width: 44, height: 44)
    }
    .buttonStyle(.plain).foregroundStyle(.white)
    .background(Palette.glass).clipShape(Circle())
    .overlay(Circle().stroke(Palette.hairline, lineWidth: 0.5))
    .disabled(recorder.waitingToResume)
    .accessibilityLabel(WatchCopy.t(recorder.paused ? "Resume recording" : "Pause recording"))
  }

  private func mark() {
    guard recorder.mark() else { return }
    WKInterfaceDevice.current().play(.click)
    let at = Date()
    markedAt = at
    Task {
      try? await Task.sleep(nanoseconds: 1_200_000_000)
      if markedAt == at { markedAt = nil }
    }
  }

  private func stopNow() {
    WKInterfaceDevice.current().play(.click)
    Task { _ = try? await recorder.stop(); Transfer.shared.sendPending() }
  }

  static func spokenTime(_ seconds: TimeInterval) -> String {
    let total = Int(max(0, seconds))
    let m = total / 60, s = total % 60
    return WatchCopy.spokenTime(minutes: m, seconds: s)
  }
}

/// Nine bars, 3 pt wide with 3 pt between, in the sunset colours. Heights and colours are the
/// prototype's; each bar breathes between 20% and 100% on its own period, scaled by the mic level.
struct Waveform: View {
  let level: Float
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private struct Bar { let height: CGFloat; let color: Color; let period: Double }
  private static let bars: [Bar] = [
    Bar(height: 14, color: Palette.amber, period: 0.80), Bar(height: 30, color: Palette.pink, period: 0.95),
    Bar(height: 20, color: Palette.pink, period: 1.10), Bar(height: 36, color: Palette.violet, period: 1.25),
    Bar(height: 18, color: Palette.amber, period: 1.40), Bar(height: 28, color: Palette.pink, period: 0.80),
    Bar(height: 12, color: Palette.pink, period: 0.95), Bar(height: 32, color: Palette.violet, period: 1.10),
    Bar(height: 16, color: Palette.amber, period: 1.25),
  ]

  var body: some View {
    TimelineView(.animation(paused: reduceMotion)) { context in
      let t = context.date.timeIntervalSinceReferenceDate
      HStack(alignment: .center, spacing: 3) {
        ForEach(Array(Self.bars.enumerated()), id: \.offset) { _, bar in
          // With Reduce Motion the bars still follow the level, without the breathing.
          let wave = reduceMotion ? 1 : 0.5 + 0.5 * sin(t * 2 * .pi / bar.period)
          let scale = 0.2 + 0.8 * wave * CGFloat(0.4 + 0.6 * level)
          Capsule().fill(bar.color).frame(width: 3, height: bar.height * max(0.2, scale))
        }
      }
      .frame(maxWidth: .infinity, minHeight: 44, maxHeight: 44)
      .contentShape(Rectangle())
    }
  }
}

// MARK: Handed off

/// Screen 3, first half: the recording is on its way to the phone. A queued recording (phone away) is not
/// a screen; it is the note under Record.
struct SendingView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording
  let fraction: Double

  var body: some View {
    FitOrScroll {
      VStack(alignment: .leading, spacing: 0) {
        Text(WatchCopy.t(Routing.sendingTitle(processOnCloud: transfer.context.processOnCloud))).scaledFont(20, weight: .bold).tracking(-0.4)
        Text(item.meta).scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim).padding(.top, 6)
        Capsule().fill(Palette.track).frame(height: 6)
          .overlay(alignment: .leading) {
            GeometryReader { proxy in
              Capsule().fill(Palette.sunsetAcross).frame(width: proxy.size.width * fraction)
            }
          }
          .clipShape(Capsule()).padding(.top, 14)
        HStack {
          Spacer()
          Text("\(Int(fraction * 100))%")
        }
        .scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim).padding(.top, 8)
        Spacer(minLength: 0)
        Text(WatchCopy.t("You can lower your wrist. It keeps going.")).scaledFont(12).foregroundStyle(Palette.dim)
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
  }
}

/// Screen 3, second half: the phone has it. Clears itself back to the start screen, where the note says it
/// is being written up. The copy follows where it is written up.
struct DeliveredView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording

  var body: some View {
    let copy = Routing.deliveredCopy(processOn: transfer.context.processOn)
    FitOrScroll {
      VStack(alignment: .leading, spacing: 0) {
        Image(systemName: "checkmark").font(.system(size: 15, weight: .bold)).foregroundStyle(Palette.ink)
          .frame(width: 30, height: 30).background(Palette.cyan).clipShape(Circle())
          .accessibilityHidden(true)
        Text(WatchCopy.t(copy.title)).scaledFont(20, weight: .bold).tracking(-0.4).padding(.top, 10)
        Text(item.meta).scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim).padding(.top, 6)
        Text(WatchCopy.t(copy.body)).scaledFont(12).foregroundStyle(Palette.dim).padding(.top, 8)
        Spacer(minLength: 0)
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
    // No Done tap: the screen clears itself. The task is cancelled if the screen goes away first (a
    // recording started, or the write-up arrived), and starts again if it comes back.
    .task {
      try? await Task.sleep(nanoseconds: UInt64(Routing.deliveredClearSeconds * 1_000_000_000))
      if !Task.isCancelled { transfer.dismissDelivered() }
    }
  }
}

func timeString(_ seconds: TimeInterval) -> String {
  let total = Int(max(0, seconds))
  return String(format: "%02d:%02d", total / 60, total % 60)
}
