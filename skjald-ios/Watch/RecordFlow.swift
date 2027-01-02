import Foundation

/// Record -> (say it | ask the phone) -> recording. Saying it happens on the start screen itself; only
/// strict rules open a screen of their own. The rules are `ConsentRules` and `ConsentStep`.
@MainActor
final class RecordFlow: ObservableObject {
  @Published private(set) var step: ConsentStep = .none
  /// Set while the strict-rules screens are showing.
  @Published private(set) var active = false
  @Published var failure: String?

  /// watch_refused (Product Marketing, "Skjald plan paywall copy", section 7): the watch's refusal while the phone's meeting
  /// gate is closed. The watch cannot see the phone's copy file (`PlanCopy`), so the three languages are here: the first of the
  /// watch's languages that is Danish, Swedish or English picks one, English otherwise. It shows under Record in a scrolling
  /// view with no line limit, so the full form is used and the copy's short form is not needed.
  private static var blockedText: String {
    for tag in Locale.preferredLanguages {
      let code = tag.lowercased().split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? ""
      switch code {
      case "da": return "M\u{E5}nedsgr\u{E6}nsen er n\u{E5}et. \u{C5}bn Skjald p\u{E5} din iPhone for at se muligheder."
      case "sv": return "M\u{E5}nadsgr\u{E4}nsen \u{E4}r n\u{E5}dd. \u{D6}ppna Skjald p\u{E5} din iPhone f\u{F6}r att se alternativ."
      case "en": return "Limit reached. Open Skjald on your iPhone to see options."
      default: continue
      }
    }
    return "Limit reached. Open Skjald on your iPhone to see options."
  }

  private var requestId: String?
  private var announcedAtMs: Double?

  /// Record was asked for from outside the start screen (complication, Action button, reminder). Strict
  /// rules open their screen; with Announce on the start screen already shows the line to say and waits
  /// for "Said it, start", so nothing starts here.
  func begin(recorder: Recorder, transfer: Transfer) {
    guard let rules = opening(recorder: recorder, transfer: transfer) else { return }
    if rules.strict {
      active = true
      step = .strict
    } else if !rules.announce {
      Task { await start(recorder: recorder, transfer: transfer) }
    }
  }

  /// The button on the start screen: "Record", or "Said it, start" when Announce is on.
  func press(recorder: Recorder, transfer: Transfer) {
    guard let rules = opening(recorder: recorder, transfer: transfer) else { return }
    if rules.strict {
      active = true
      step = .strict
    } else if rules.announce {
      saidIt(recorder: recorder, transfer: transfer)
    } else {
      Task { await start(recorder: recorder, transfer: transfer) }
    }
  }

  /// The checks both entry points share. Nil when nothing should start.
  private func opening(recorder: Recorder, transfer: Transfer) -> ConsentRules? {
    guard !recorder.isRecording, !active else { return nil }
    failure = nil
    // The meeting gate is the phone's (free meetings, the entry plan's month): it says when the next meeting needs a plan.
    guard transfer.context.meetingsOpen else {
      failure = Self.blockedText
      return nil
    }
    return transfer.context.rules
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
      failure = WatchCopy.t("Open Skjald on your iPhone first.")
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
      fail(WatchCopy.t("Allow the microphone in Settings."))
    } catch Recorder.Failure.lowStorage {
      fail(WatchCopy.t("Not enough space on the watch."))
    } catch {
      fail(WatchCopy.t("Could not start."))
    }
  }

  private func fail(_ message: String) {
    if let id = requestId { Transfer.shared.cancelConsent(requestId: id) }
    reset()
    failure = message
  }
}
