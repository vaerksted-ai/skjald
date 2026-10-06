import SwiftUI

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
        case .waiting(let item): WaitingView(item: item)
        case .sending(let item, let fraction): SendingView(item: item, fraction: fraction)
        case .delivered: DeliveredView()
        case .ready(let item, let info): ReadyView(item: item, info: info)
        }
      }
    }
    .background(Color.black)
    .onChange(of: launcher.requests) { _ in startIfRequested() }
    .onChange(of: scenePhase) { phase in
      if phase == .active {
        startIfRequested()
        // Back in front after a call took the microphone: pick the recording up again.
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
        Text("Skjald").font(.system(size: 20, weight: .bold))
        if transfer.context.rules.gated {
          Text(transfer.context.strict ? "Everyone must agree before it records." : "Announce before recording is on.")
            .font(.system(size: 12)).foregroundStyle(Palette.dim).multilineTextAlignment(.center)
        }
        Button { flow.begin(recorder: recorder, transfer: transfer) } label: {
          Text("Record").font(.system(size: 15, weight: .bold)).frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.plain).foregroundStyle(.white).background(Palette.sunset).clipShape(Capsule())
        if let failure = flow.failure { Text(failure).font(.footnote).foregroundStyle(Palette.pink) }

        #if DEBUG
          // Spike switches, see Experiment.swift: debug builds only, not product UI.
          Toggle("One CAF file", isOn: $singleCAF).font(.footnote)
          Toggle("Send while recording", isOn: $streamWhileRecording).font(.footnote)
          if !Experiment.lastRun.isEmpty { Text(Experiment.lastRun).font(.system(size: 10, design: .monospaced)).foregroundStyle(.secondary) }
          if !Experiment.lastRecovery.isEmpty { Text(Experiment.lastRecovery).font(.system(size: 10, design: .monospaced)).foregroundStyle(Palette.amber) }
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
    VStack(alignment: .leading, spacing: 4) {
      Text(copy.tag).font(.system(size: 12, design: .monospaced)).tracking(0.7).foregroundStyle(Palette.amber)
      Text(copy.title).font(.system(size: 20, weight: .bold)).tracking(-0.4)
      Text(copy.body).font(.system(size: 12)).foregroundStyle(Palette.body).fixedSize(horizontal: false, vertical: true)
      if let failure = flow.failure { Text(failure).font(.system(size: 12)).foregroundStyle(Palette.pink) }
      Spacer(minLength: 4)
      Button(action: go) {
        Text(copy.go).font(.system(size: 14, weight: .bold)).frame(maxWidth: .infinity, minHeight: 44)
      }
      .buttonStyle(.plain).foregroundStyle(.white)
      .background(Palette.sunset.opacity(copy.enabled ? 1 : 0.35)).clipShape(Capsule())
      .disabled(!copy.enabled)
      Button { flow.cancel(transfer: transfer) } label: {
        Text("Cancel").font(.system(size: 13, weight: .semibold)).frame(maxWidth: .infinity, minHeight: 34)
      }
      .buttonStyle(.plain).foregroundStyle(.white).background(Palette.key).clipShape(Capsule())
    }
    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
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
  @State private var blink = false

  var body: some View {
    VStack(spacing: 4) {
      HStack {
        HStack(spacing: 5) {
          Circle().fill(Palette.pink).frame(width: 7, height: 7).opacity(blink ? 1 : 0.25)
          Text("REC").font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.pink)
        }
        Spacer()
        Text(recorder.markCount == 0 ? Self.clock() : "\(recorder.markCount) \(recorder.markCount == 1 ? "mark" : "marks")")
          .font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.dim)
      }
      Text(timeString(recorder.elapsed)).font(.system(size: 38, design: .monospaced)).tracking(-1.5).monospacedDigit()
      Button { recorder.mark() } label: {
        Waveform(level: recorder.level)
      }
      .buttonStyle(.plain)
      .accessibilityLabel("Mark this moment")
      if recorder.waitingToResume {
        Button { recorder.resumeIfWaiting() } label: {
          Text("Paused. Tap to continue").font(.system(size: 13, weight: .semibold)).frame(maxWidth: .infinity, minHeight: 36)
        }
        .buttonStyle(.plain).foregroundStyle(Palette.pink)
        .background(Capsule().stroke(Palette.pink, lineWidth: 1))
        .accessibilityLabel("Recording is paused. Continue recording")
      } else {
        Text("Saved on watch").font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.dim)
      }
      Spacer(minLength: 2)
      Button { Task { _ = try? await recorder.stop(); Transfer.shared.sendPending() } } label: {
        HStack(spacing: 8) {
          RoundedRectangle(cornerRadius: 3).fill(.white).frame(width: 12, height: 12)
          Text("Stop").font(.system(size: 15, weight: .bold))
        }
        .frame(maxWidth: .infinity, minHeight: 44)
      }
      .buttonStyle(.plain).foregroundStyle(.white).background(Palette.sunset).clipShape(Capsule())
      .accessibilityLabel("Stop recording")
    }
    .padding(.horizontal, 6)
    .onAppear { withAnimation(.easeInOut(duration: 0.6).repeatForever()) { blink = true } }
  }

  static func clock() -> String {
    let f = DateFormatter()
    f.dateFormat = "H:mm"
    return f.string(from: Date())
  }
}

/// Nine bars, 3 pt wide with 3 pt between, in the sunset colours. Heights and colours are the
/// prototype's; each bar breathes between 20% and 100% on its own period, scaled by the mic level.
struct Waveform: View {
  let level: Float

  private struct Bar { let height: CGFloat; let color: Color; let period: Double }
  private static let bars: [Bar] = [
    Bar(height: 14, color: Palette.amber, period: 0.80), Bar(height: 30, color: Palette.pink, period: 0.95),
    Bar(height: 20, color: Palette.pink, period: 1.10), Bar(height: 36, color: Palette.violet, period: 1.25),
    Bar(height: 18, color: Palette.amber, period: 1.40), Bar(height: 28, color: Palette.pink, period: 0.80),
    Bar(height: 12, color: Palette.pink, period: 0.95), Bar(height: 32, color: Palette.violet, period: 1.10),
    Bar(height: 16, color: Palette.amber, period: 1.25),
  ]

  var body: some View {
    TimelineView(.animation) { context in
      let t = context.date.timeIntervalSinceReferenceDate
      HStack(alignment: .center, spacing: 3) {
        ForEach(Array(Self.bars.enumerated()), id: \.offset) { _, bar in
          let wave = 0.5 + 0.5 * sin(t * 2 * .pi / bar.period)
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

struct WaitingView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording
  @State private var blink = false

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text("Saved on watch").font(.system(size: 20, weight: .bold)).tracking(-0.4)
      Text(item.meta).font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.dim)
      HStack(spacing: 8) {
        Circle().fill(Palette.amber).frame(width: 8, height: 8).opacity(blink ? 1 : 0.25)
        Text("Waiting for iPhone").font(.system(size: 13)).foregroundStyle(Palette.waiting)
      }
      .padding(.top, 8)
      Text("Sends when your phone is in range.").font(.system(size: 12)).foregroundStyle(Palette.dim)
      Spacer(minLength: 0)
      Text("\(transfer.inQueue) in queue \u{00B7} \(megabytes(transfer.queuedBytes))")
        .font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.dim)
    }
    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    .onAppear { withAnimation(.easeInOut(duration: 0.8).repeatForever()) { blink = true } }
  }
}

struct SendingView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording
  let fraction: Double

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text(Routing.sendingTitle(processOnCloud: transfer.context.processOnCloud)).font(.system(size: 20, weight: .bold)).tracking(-0.4)
      Text(item.meta).font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.dim).padding(.top, 6)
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
      .font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.dim).padding(.top, 8)
      Spacer(minLength: 0)
      Text("You can lower your wrist. It keeps going.").font(.system(size: 12)).foregroundStyle(Palette.dim)
    }
    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
  }
}

/// Imported by the phone, write-up not finished yet.
struct DeliveredView: View {
  @EnvironmentObject private var transfer: Transfer

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text("Sent to iPhone").font(.system(size: 20, weight: .bold)).tracking(-0.4)
      Text("It is being written up on your phone.").font(.system(size: 12)).foregroundStyle(Palette.dim)
      Spacer(minLength: 0)
      Button("Done") { transfer.dismissDelivered() }.tint(Palette.cyan)
    }
    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
  }
}

/// The phone finished the write-up: "Ready on iPhone", and Handoff to open it there.
struct ReadyView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording
  let info: ReadyInfo

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Image(systemName: "checkmark").font(.system(size: 15, weight: .bold)).foregroundStyle(Palette.ink)
        .frame(width: 30, height: 30).background(Palette.cyan).clipShape(Circle())
      Text("Ready on iPhone").font(.system(size: 20, weight: .bold)).tracking(-0.4).padding(.top, 10)
      Text(item.meta).font(.system(size: 12, design: .monospaced)).foregroundStyle(Palette.dim).padding(.top, 6)
      Text("Write-up finished. Open it on your phone.").font(.system(size: 12)).foregroundStyle(Palette.dim).padding(.top, 8)
      Spacer(minLength: 4)
      Button { transfer.openOnPhone(info) } label: {
        Text("Open on iPhone").font(.system(size: 14, weight: .semibold)).frame(maxWidth: .infinity, minHeight: 44)
          .overlay(Capsule().stroke(Palette.cyan, lineWidth: 0.5))
      }
      .buttonStyle(.plain).foregroundStyle(Palette.cyan)
      Button("Done") { transfer.dismissDelivered() }.font(.system(size: 12)).buttonStyle(.plain).foregroundStyle(Palette.dim)
        .frame(maxWidth: .infinity, minHeight: 30)
    }
    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
  }
}

func timeString(_ seconds: TimeInterval) -> String {
  let total = Int(max(0, seconds))
  return String(format: "%02d:%02d", total / 60, total % 60)
}

func megabytes(_ bytes: Int64) -> String { String(format: "%.1f MB", Double(bytes) / 1_048_576) }
