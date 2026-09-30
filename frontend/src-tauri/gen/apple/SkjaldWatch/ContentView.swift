import SwiftUI

struct ContentView: View {
  @EnvironmentObject private var recorder: Recorder
  @EnvironmentObject private var transfer: Transfer
  @State private var failure: String?

  var body: some View {
    Group {
      if recorder.isRecording {
        RecordingView(failure: $failure)
      } else {
        switch transfer.phase {
        case .idle: IdleView(failure: $failure)
        case .waiting(let item): WaitingView(item: item)
        case .sending(let item, let fraction): SendingView(item: item, fraction: fraction)
        case .delivered: DeliveredView()
        }
      }
    }
    .background(Color.black)
  }
}

private func start(_ recorder: Recorder, _ failure: Binding<String?>) {
  Task {
    do { try await recorder.start() } catch Recorder.Failure.permissionDenied {
      failure.wrappedValue = "Allow the microphone in Settings."
    } catch Recorder.Failure.lowStorage {
      failure.wrappedValue = "Not enough space on the watch."
    } catch { failure.wrappedValue = "Could not start." }
  }
}

struct IdleView: View {
  @EnvironmentObject private var recorder: Recorder
  @Binding var failure: String?
  @AppStorage(Experiment.singleCAFKey) private var singleCAF = false
  @AppStorage(Experiment.workoutKey) private var workout = false

  var body: some View {
    ScrollView {
      VStack(spacing: 10) {
        Text("Skjald").font(.system(size: 20, weight: .bold))
        Button { start(recorder, $failure) } label: {
          Text("Record").font(.system(size: 16, weight: .semibold)).frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.plain).background(Palette.sunset).clipShape(Capsule())
        if let failure { Text(failure).font(.footnote).foregroundStyle(Palette.pink) }

        // Spike switches: see Experiment.swift. Not product UI.
        Toggle("One CAF file", isOn: $singleCAF).font(.footnote)
        Toggle("Workout session", isOn: $workout).font(.footnote)
        if !Experiment.lastRun.isEmpty { Text(Experiment.lastRun).font(.system(size: 10, design: .monospaced)).foregroundStyle(.secondary) }
        if !Experiment.lastRecovery.isEmpty { Text(Experiment.lastRecovery).font(.system(size: 10, design: .monospaced)).foregroundStyle(Palette.amber) }
      }
      .padding()
    }
  }
}

struct RecordingView: View {
  @EnvironmentObject private var recorder: Recorder
  @Binding var failure: String?
  @State private var blink = false

  var body: some View {
    VStack(spacing: 6) {
      HStack(spacing: 5) {
        Circle().fill(Palette.pink).frame(width: 7, height: 7).opacity(blink ? 1 : 0.25)
        Text("REC").font(.system(size: 11, weight: .semibold, design: .monospaced)).foregroundStyle(Palette.pink)
      }
      Text(timeString(recorder.elapsed)).font(.system(size: 38, weight: .regular, design: .monospaced))
      Button { recorder.mark() } label: {
        Waveform(level: recorder.level).frame(height: 28)
      }
      .buttonStyle(.plain)
      .accessibilityLabel("Mark this moment")
      Text(recorder.markCount == 0 ? "Saved on watch" : "Saved on watch · \(recorder.markCount) marked")
        .font(.system(size: 11)).foregroundStyle(.secondary)
      Button { Task { _ = try? await recorder.stop(); Transfer.shared.sendPending() } } label: {
        Text("Stop").font(.system(size: 16, weight: .semibold)).frame(maxWidth: .infinity, minHeight: 44)
      }
      .buttonStyle(.plain).background(Palette.sunset).clipShape(Capsule())
    }
    .padding(.horizontal, 8)
    .onAppear { withAnimation(.easeInOut(duration: 0.8).repeatForever()) { blink = true } }
  }
}

struct Waveform: View {
  let level: Float
  private static let shape: [CGFloat] = [0.4, 0.7, 1.0, 0.6, 0.85, 0.5, 0.9, 0.65, 0.4]
  var body: some View {
    HStack(alignment: .center, spacing: 4) {
      ForEach(Array(Self.shape.enumerated()), id: \.offset) { index, base in
        Capsule().fill(Palette.sunset)
          .frame(width: 4, height: 28 * max(0.15, base * CGFloat(0.25 + 0.75 * level)))
      }
    }
    .frame(maxWidth: .infinity, minHeight: 44)
    .animation(.easeOut(duration: 0.2), value: level)
  }
}

struct WaitingView: View {
  @EnvironmentObject private var transfer: Transfer
  let item: QueuedRecording

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text("Saved on watch").font(.system(size: 20, weight: .bold))
      Text("\(item.title) · \(timeString(item.durationSeconds))").font(.system(size: 11, design: .monospaced)).foregroundStyle(.secondary)
      Label("Waiting for iPhone", systemImage: "circle.fill").font(.system(size: 12, weight: .semibold))
        .foregroundStyle(Palette.amber).labelStyle(.titleAndIcon)
      Text("Sends when your phone is in range.").font(.system(size: 12)).foregroundStyle(.secondary)
      Spacer(minLength: 0)
      Text("\(transfer.inQueue) in queue · \(megabytes(transfer.queuedBytes))").font(.system(size: 10, design: .monospaced)).foregroundStyle(.secondary)
    }
    .frame(maxWidth: .infinity, alignment: .leading).padding()
  }
}

struct SendingView: View {
  let item: QueuedRecording
  let fraction: Double

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text("Sending to iPhone").font(.system(size: 18, weight: .bold))
      ProgressView(value: fraction).tint(Palette.pink)
      Text("\(megabytes(Int64(Double(item.bytes) * fraction))) of \(megabytes(item.bytes)) / \(Int(fraction * 100))%")
        .font(.system(size: 11, design: .monospaced)).foregroundStyle(.secondary)
      Text("You can lower your wrist. It keeps going.").font(.system(size: 12)).foregroundStyle(.secondary)
    }
    .frame(maxWidth: .infinity, alignment: .leading).padding()
  }
}

struct DeliveredView: View {
  @EnvironmentObject private var transfer: Transfer

  var body: some View {
    VStack(spacing: 8) {
      Image(systemName: "checkmark").font(.system(size: 22, weight: .bold)).foregroundStyle(.black)
        .frame(width: 44, height: 44).background(Palette.cyan).clipShape(Circle())
      Text("Sent to iPhone").font(.system(size: 18, weight: .bold))
      Text("It is being written up on your phone.").font(.system(size: 12)).foregroundStyle(.secondary).multilineTextAlignment(.center)
      Button("Done") { transfer.dismissDelivered() }.tint(Palette.cyan)
    }
    .padding()
  }
}

func timeString(_ seconds: TimeInterval) -> String {
  let total = Int(max(0, seconds))
  return String(format: "%02d:%02d", total / 60, total % 60)
}

func megabytes(_ bytes: Int64) -> String { String(format: "%.1f MB", Double(bytes) / 1_048_576) }
