import Foundation

/// Record -> (announce | ask the phone) -> recording. One instance owns the screens between
/// the two; the rules are `ConsentRules` and `ConsentStep`.
@MainActor
final class RecordFlow: ObservableObject {
  @Published private(set) var step: ConsentStep = .none
  /// Set while the record flow is showing (even for `.none`, for the brief start).
  @Published private(set) var active = false
  @Published var failure: String?

  /// TODO(copy): the watch's refusal while the phone's meeting gate is closed.
  private static let blockedText = "Open Skjald on your iPhone to continue."

  private var requestId: String?
  private var announcedAtMs: Double?

  /// Record was pressed (button, complication, Action button, reminder).
  func begin(recorder: Recorder, transfer: Transfer) {
    guard !recorder.isRecording, !active else { return }
    failure = nil
    // The meeting gate is the phone's (free meetings, the entry plan's month): it says when the next meeting needs a plan.
    guard transfer.context.meetingsOpen else {
      failure = Self.blockedText
      return
    }
    let rules = transfer.context.rules
    guard rules.gated else {
      Task { await start(recorder: recorder, transfer: transfer) }
      return
    }
    active = true
    step = rules.firstStep
  }

  /// "Said it, start".
  func saidIt(recorder: Recorder, transfer: Transfer) {
    announcedAtMs = Date().timeIntervalSince1970 * 1000
    Task { await start(recorder: recorder, transfer: transfer) }
  }

  /// "Ask on iPhone".
  func askPhone(transfer: Transfer) {
    let id = UUID().uuidString.lowercased()
    guard transfer.askPhoneForConsent(requestId: id) else {
      failure = "Open Skjald on your iPhone first."
      return
    }
    failure = nil
    requestId = id
    step = .waiting(agreed: 0, total: 0)
  }

  /// Progress from the phone, for this request only.
  func apply(_ progress: ConsentProgress?) {
    guard let progress, progress.requestId == requestId else { return }
    step = step.updated(agreed: progress.agreed, total: progress.total)
  }

  /// "Start recording" once everyone agreed.
  func startAfterAgreement(recorder: Recorder, transfer: Transfer) {
    guard step.canStart else { return }
    announcedAtMs = Date().timeIntervalSince1970 * 1000
    Task { await start(recorder: recorder, transfer: transfer) }
  }

  func cancel(transfer: Transfer) {
    if let id = requestId { transfer.cancelConsent(requestId: id) }
    reset()
  }

  private func reset() {
    step = .none
    active = false
    requestId = nil
    announcedAtMs = nil
  }

  private func start(recorder: Recorder, transfer: Transfer) async {
    let meta = announcedAtMs.map {
      Recorder.ConsentMeta(requestId: requestId, announcedAtMs: $0, announceLine: transfer.context.announceLine)
    }
    do {
      try await recorder.start(consent: meta)
      reset()
    } catch Recorder.Failure.permissionDenied {
      fail("Allow the microphone in Settings.")
    } catch Recorder.Failure.lowStorage {
      fail("Not enough space on the watch.")
    } catch {
      fail("Could not start.")
    }
  }

  private func fail(_ message: String) {
    if let id = requestId { Transfer.shared.cancelConsent(requestId: id) }
    reset()
    failure = message
  }
}
