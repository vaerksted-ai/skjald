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
        case .idle: IdleView(flow: flow)
        case .waiting(let item): WaitingView(item: item, flow: flow)
        case .sending(let item, let fraction): SendingView(item: item, fraction: fraction, flow: flow)
        case .delivered: DeliveredView(flow: flow)
        case .ready(let item, let info): ReadyView(item: item, info: info, flow: flow)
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

// MARK: Idle

struct IdleView: View {
  @EnvironmentObject private var recorder: Recorder
  @EnvironmentObject private var transfer: Transfer
  @ObservedObject var flow: RecordFlow
  @AppStorage(Experiment.singleCAFKey) private var singleCAF = false
  @AppStorage(Experiment.streamKey) private var streamWhileRecording = true

  var body: some View {
    ScrollView {
      VStack(spacing: 10) {
        Text("Skjald").scaledFont(20, weight: .bold)
        if transfer.context.rules.gated {
          Text(transfer.context.strict ? "Everyone must agree before it records." : "Announce before recording is on.")
            .scaledFont(12).foregroundStyle(Palette.dim).multilineTextAlignment(.center)
        }
        Button { flow.begin(recorder: recorder, transfer: transfer) } label: {
          Text("Record").scaledFont(15, weight: .bold).frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.plain).foregroundStyle(.white).background(Palette.sunsetDeep).clipShape(Capsule())
        if let failure = flow.failure { Text(failure).font(.footnote).foregroundStyle(Palette.pink) }

        #if DEBUG
          // Spike switches, see Experiment.swift: debug builds only, not product UI.
          Toggle("One CAF file", isOn: $singleCAF).font(.footnote)
          Toggle("Send while recording", isOn: $streamWhileRecording).font(.footnote)
          if !Experiment.lastRun.isEmpty { Text(Experiment.lastRun).scaledFont(10, design: .monospaced).foregroundStyle(.secondary) }
          if !Experiment.lastRecovery.isEmpty { Text(Experiment.lastRecovery).scaledFont(10, design: .monospaced).foregroundStyle(Palette.amber) }
        #endif
      }
      .padding()
    }
  }
}

// MARK: Consent (v5.1 "Watch consent")

struct ConsentView: View {
  @EnvironmentObject private var recorder: Recorder
  @EnvironmentObject private var transfer: Transfer
  @ObservedObject var flow: RecordFlow

  private struct Copy {
    var tag: String
    var title: String
    var body: String
    var go: String
    var enabled = true
  }

  private var copy: Copy {
    switch flow.step {
    case .announce, .none:
      return Copy(tag: "ANNOUNCE", title: "Tell the room", body: "\u{201C}\(transfer.context.announceLine)\u{201D}", go: "Said it, start")
    case .strict:
      return Copy(tag: "STRICT RULES", title: "Everyone must agree", body: "Participants confirm on your iPhone first.", go: "Ask on iPhone")
    case .waiting(let agreed, let total):
      let ready = flow.step.canStart
      return Copy(tag: "WAITING", title: "\(agreed) of \(total) agreed", body: "Asking on your iPhone.", go: ready ? "Start recording" : "Waiting\u{2026}", enabled: ready)
    }
  }

  var body: some View {
    let copy = copy
    FitOrScroll {
      VStack(alignment: .leading, spacing: 4) {
        Text(copy.tag).scaledFont(12, design: .monospaced).tracking(0.7).foregroundStyle(Palette.amber)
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
          Text("Cancel").scaledFont(13, weight: .semibold).frame(maxWidth: .infinity, minHeight: 34)
        }
        .buttonStyle(.plain).foregroundStyle(.white).background(Palette.key).clipShape(Capsule())
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
  }

  private func go() {
    switch flow.step {
    case .announce, .none: flow.saidIt(recorder: recorder, transfer: transfer)
    case .strict: flow.askPhone(transfer: transfer)
    case .waiting: flow.startAfterAgreement(recorder: recorder, transfer: transfer)
    }
  }
}

// MARK: Recording

struct RecordingView: View {
  @EnvironmentObject private var recorder: Recorder
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @AppStorage(MarkHint.key) private var markHintShown = false
  @State private var blink = false
  /// When the finger came down on Stop; nil when it is not held. Drives the pill's fill (`HoldToStop.fill`).
  @State private var holdStart: Date?
  /// The hold completed and Stop fired, so letting go is not a tap.
  @State private var holdFired = false
  @State private var showHoldHint = false
  @State private var hideHint: DispatchWorkItem?

  var body: some View {
    FitOrScroll {
      VStack(spacing: 4) {
        HStack {
          HStack(spacing: 5) {
            Circle().fill(Palette.pink).frame(width: 7, height: 7).opacity(recorder.paused || blink ? 1 : 0.25)
            Text(recorder.paused ? "PAUSED" : "REC").scaledFont(12, design: .monospaced).foregroundStyle(Palette.pink)
          }
          Spacer()
          Text(recorder.markCount == 0 ? Self.clock() : "\(recorder.markCount) \(recorder.markCount == 1 ? "mark" : "marks")")
            .scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim)
        }
        // A graphic: fixed size, like the phone's timer.
        Text(timeString(recorder.elapsed)).font(.system(size: 38, design: .monospaced)).tracking(-1.5).monospacedDigit()
          .accessibilityLabel(Self.spokenTime(recorder.elapsed))
        Button { mark() } label: {
          Waveform(level: recorder.level)
        }
        .buttonStyle(.plain)
        .disabled(recorder.paused)
        .accessibilityLabel("Mark this moment")
        if recorder.waitingToResume {
          Button { recorder.resumeIfWaiting() } label: {
            Text("Paused. Tap to continue").scaledFont(13, weight: .semibold).frame(maxWidth: .infinity, minHeight: 36)
          }
          .buttonStyle(.plain).foregroundStyle(Palette.pink)
          .background(Capsule().stroke(Palette.pink, lineWidth: 1))
          .accessibilityLabel("Recording is paused. Continue recording")
        } else {
          Text(statusLine).scaledFont(12, design: .monospaced)
            .foregroundStyle(showHoldHint || recorder.paused ? Palette.pink : Palette.dim)
            .frame(maxWidth: .infinity, minHeight: 14)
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

  /// One slot under the wave: the Stop hint while it shows, else the pause, the first-time mark
  /// hint, else the reassurance.
  private var statusLine: String {
    if showHoldHint { return "Hold to stop" }
    if recorder.paused { return "Paused" }
    if MarkHint.shouldShow(shownBefore: markHintShown, markCount: recorder.markCount) { return "Tap the wave to mark" }
    return "Saved on watch"
  }

  /// Press and hold (`HoldToStop`): the glass pill fills left to right with the deep sunset gradient
  /// (the bright one is too light for the white Stop label) and stops when full. A tap shows
  /// "Hold to stop". Assistive technologies activate it like a button: a plain stop, no hold.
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
          Text("Stop").scaledFont(15, weight: .bold)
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
        showHoldHint = false
        holdStart = Date()
      } else {
        let held = holdStart.map { Date().timeIntervalSince($0) } ?? 0
        holdStart = nil
        if !holdFired, HoldToStop.release(heldFor: held) == .hint { showHint() }
      }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("Stop recording")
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
    .accessibilityLabel(recorder.paused ? "Resume recording" : "Pause recording")
  }

  private func mark() {
    guard recorder.mark() else { return }
    WKInterfaceDevice.current().play(.click)
    markHintShown = true
  }

  private func stopNow() {
    markHintShown = true  // the hint is for the first recording; it has had its go
    WKInterfaceDevice.current().play(.click)
    Task { _ = try? await recorder.stop(); Transfer.shared.sendPending() }
  }

  private func showHint() {
    hideHint?.cancel()
    showHoldHint = true
    let work = DispatchWorkItem { showHoldHint = false }
    hideHint = work
    DispatchQueue.main.asyncAfter(deadline: .now() + HoldToStop.hintSeconds, execute: work)
  }

  static func clock() -> String {
    let f = DateFormatter()
    f.dateFormat = "H:mm"
    return f.string(from: Date())
  }

  static func spokenTime(_ seconds: TimeInterval) -> String {
    let total = Int(max(0, seconds))
    let m = total / 60, s = total % 60
    return "\(m) \(m == 1 ? "minute" : "minutes") \(s) \(s == 1 ? "second" : "seconds")"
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

// MARK: Queue states

/// Record on the queue screens, so a recording that is still queued never hides the way to start the
/// next one. Same flow as the idle screen's button (consent included), smaller, with its own failure line.
struct QueueRecordButton: View {
  @EnvironmentObject private var recorder: Recorder
  @EnvironmentObject private var transfer: Transfer
  @ObservedObject var flow: RecordFlow

  var body: some View {
    VStack(spacing: 4) {
      Button { flow.begin(recorder: recorder, transfer: transfer) } label: {
        Text("Record").scaledFont(14, weight: .bold).frame(maxWidth: .infinity, minHeight: 36)
      }
      .buttonStyle(.plain).foregroundStyle(.white).background(Palette.sunsetDeep).clipShape(Capsule())
      if let failure = flow.failure { Text(failure).scaledFont(12).foregroundStyle(Palette.pink) }
    }
  }
}

struct WaitingView: View {
  @EnvironmentObject private var transfer: Transfer
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  let item: QueuedRecording
  @ObservedObject var flow: RecordFlow
  @State private var blink = false

  var body: some View {
    FitOrScroll {
      VStack(alignment: .leading, spacing: 6) {
        Text("Saved on watch").scaledFont(20, weight: .bold).tracking(-0.4)
        Text(item.meta).scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim)
        HStack(spacing: 8) {
          Circle().fill(Palette.amber).frame(width: 8, height: 8).opacity(blink ? 1 : 0.25)
          Text("Waiting for iPhone").scaledFont(13).foregroundStyle(Palette.waiting)
        }
        .padding(.top, 8)
        Text("Sends when your phone is in range.").scaledFont(12).foregroundStyle(Palette.dim)
        QueueRecordButton(flow: flow).padding(.top, 8)
        Spacer(minLength: 0)
        Text("\(transfer.inQueue) in queue \u{00B7} \(megabytes(transfer.queuedBytes))")
          .scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim)
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
    .onAppear {
      if reduceMotion { blink = true } else { withAnimation(.easeInOut(duration: 0.8).repeatForever()) { blink = true } }
    }
  }
}

struct SendingView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording
  let fraction: Double
  @ObservedObject var flow: RecordFlow

  var body: some View {
    FitOrScroll {
      VStack(alignment: .leading, spacing: 0) {
        Text(Routing.sendingTitle(processOnCloud: transfer.context.processOnCloud)).scaledFont(20, weight: .bold).tracking(-0.4)
        Text(item.meta).scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim).padding(.top, 6)
        Capsule().fill(Palette.track).frame(height: 6)
          .overlay(alignment: .leading) {
            GeometryReader { proxy in
              Capsule().fill(Palette.sunsetAcross).frame(width: proxy.size.width * fraction)
            }
          }
          .clipShape(Capsule()).padding(.top, 14)
        HStack {
          Text("\(megabytes(Int64(Double(item.bytes) * fraction))) of \(megabytes(item.bytes))")
          Spacer()
          Text("\(Int(fraction * 100))%")
        }
        .scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim).padding(.top, 8)
        QueueRecordButton(flow: flow).padding(.top, 8)
        Spacer(minLength: 0)
        Text("You can lower your wrist. It keeps going.").scaledFont(12).foregroundStyle(Palette.dim)
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
  }
}

/// Imported by the phone, write-up not finished yet. The copy follows where it is written up.
struct DeliveredView: View {
  @EnvironmentObject private var transfer: Transfer
  @ObservedObject var flow: RecordFlow

  var body: some View {
    let copy = Routing.deliveredCopy(processOn: transfer.context.processOn)
    FitOrScroll {
      VStack(alignment: .leading, spacing: 8) {
        Text(copy.title).scaledFont(20, weight: .bold).tracking(-0.4)
        Text(copy.body).scaledFont(12).foregroundStyle(Palette.dim)
        Spacer(minLength: 0)
        QueueRecordButton(flow: flow)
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

/// The phone finished the write-up: "Ready on iPhone", and Handoff to open it there.
struct ReadyView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording
  let info: ReadyInfo
  @ObservedObject var flow: RecordFlow

  var body: some View {
    FitOrScroll {
      VStack(alignment: .leading, spacing: 0) {
        Image(systemName: "checkmark").font(.system(size: 15, weight: .bold)).foregroundStyle(Palette.ink)
          .frame(width: 30, height: 30).background(Palette.cyan).clipShape(Circle())
          .accessibilityHidden(true)
        Text("Ready on iPhone").scaledFont(20, weight: .bold).tracking(-0.4).padding(.top, 10)
        Text(item.meta).scaledFont(12, design: .monospaced).foregroundStyle(Palette.dim).padding(.top, 6)
        Text("Write-up finished. Open it on your phone.").scaledFont(12).foregroundStyle(Palette.dim).padding(.top, 8)
        Spacer(minLength: 4)
        Button { transfer.openOnPhone(info) } label: {
          Text("Open on iPhone").scaledFont(14, weight: .semibold).frame(maxWidth: .infinity, minHeight: 44)
            .overlay(Capsule().stroke(Palette.cyan, lineWidth: 0.5))
        }
        .buttonStyle(.plain).foregroundStyle(Palette.cyan)
        QueueRecordButton(flow: flow).padding(.top, 6)
        Button("Done") { transfer.dismissDelivered() }.scaledFont(12).buttonStyle(.plain).foregroundStyle(Palette.dim)
          .frame(maxWidth: .infinity, minHeight: 30)
      }
      .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }
  }
}

func timeString(_ seconds: TimeInterval) -> String {
  let total = Int(max(0, seconds))
  return String(format: "%02d:%02d", total / 60, total % 60)
}

func megabytes(_ bytes: Int64) -> String { String(format: "%.1f MB", Double(bytes) / 1_048_576) }
