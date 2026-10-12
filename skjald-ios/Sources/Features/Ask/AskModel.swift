import SwiftUI

// Ask's wording and state, translated from frontend/src/components/session/askState.ts and
// useSessionAsk.ts. Kept free of views so the rules read the same as the web's.

/// Where a citation points: a line in a session (not always the one on screen).
struct AskCitationTarget: Hashable {
    let meetingId: String
    let lineId: String
    /// Seconds into that session's recording.
    let t: Double
}

enum AskStatus: Equatable {
    case idle, loading, answered, error
}

/// What Ask needs from the core. The app wires `CoreAskService(core:)` into the environment;
/// the default refuses, so a screen shown before that fails with a sentence, not a crash.
protocol AskService: Sendable {
    /// `meetingId == nil` asks every kept session. Throws with a plain message.
    func ask(meetingId: String?, question: String, language: String?) async throws -> AskAnswer
    /// The provider id configured for outcomes, for the cloud disclosure.
    func provider() async -> String?
}

struct CoreAskService: AskService {
    let core: SkjaldCore

    func ask(meetingId: String?, question: String, language: String?) async throws -> AskAnswer {
        do {
            // Same memory reason as writing an outcome: free the speech model before the on-device model runs.
            _ = core.speechEngineRelease()
            return try await core.ask(meetingId: meetingId, question: question, language: language)
        } catch SkjaldError.Failed(let message) {
            // The core's messages are already plain ("No summary model is set up", ...).
            throw AskFailure(message: message)
        }
    }

    func provider() async -> String? {
        (try? await core.outcomeModelProvider()) ?? nil
    }
}

/// The service the environment defaults to: it forwards to the core-backed one once
/// `TimelineStore` has opened the core (`AskServices.core`), and refuses plainly before that.
/// Nothing injected `CoreAskService` into the environment, so Ask always said "isn't available".
struct UnavailableAskService: AskService {
    func ask(meetingId: String?, question: String, language: String?) async throws -> AskAnswer {
        guard let live = AskServices.core.value else {
            throw AskFailure(message: "Ask isn't available yet.")
        }
        return try await live.ask(meetingId: meetingId, question: question, language: language)
    }

    func provider() async -> String? { await AskServices.core.value?.provider() }
}

enum AskServices {
    /// Set when the core is opened.
    static let core = AskServiceBox()
}

final class AskServiceBox: @unchecked Sendable {
    private let lock = NSLock()
    private var service: CoreAskService?

    var value: CoreAskService? {
        get { lock.lock(); defer { lock.unlock() }; return service }
        set { lock.lock(); service = newValue; lock.unlock() }
    }
}

struct AskFailure: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

private struct AskServiceKey: EnvironmentKey {
    static let defaultValue: AskService = UnavailableAskService()
}

extension EnvironmentValues {
    var askService: AskService {
        get { self[AskServiceKey.self] }
        set { self[AskServiceKey.self] = newValue }
    }
}

enum AskCopy {
    /// The answer is typed 2 characters every 18 ms.
    static let typeChars = 2
    static let typeInterval: UInt64 = 18_000_000  // ns

    /// The field's placeholder: it changes once there is an answer on screen, and names the scope.
    static func placeholder(hasAnswer: Bool, allMeetings: Bool = false) -> String {
        if hasAnswer { return "Ask something else" }
        return allMeetings ? "Ask all meetings anything" : "Ask this meeting anything"
    }

    /// "phone" / "iPad" (the web's `deviceWordNow`).
    static var deviceWord: String {
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "phone"
    }

    /// `formatMoment` in sessionFormat.ts: "m:ss"-style with zero-padded minutes, "h:mm:ss" from an hour.
    static func moment(_ t: Double) -> String {
        guard t.isFinite, t >= 0 else { return "" }
        let s = Int(t.rounded(.down))
        let h = s / 3600
        let rest = String(format: "%02d:%02d", (s % 3600) / 60, s % 60)
        return h > 0 ? "\(h):\(rest)" : rest
    }

    /// The part of `text` shown after `ticks` steps (never cuts a character in half).
    static func typewriterSlice(_ text: String, ticks: Int) -> String {
        let end = max(0, ticks) * typeChars
        let chars = Array(text)
        if end >= chars.count { return text }
        return String(chars[0..<end])
    }

    static func typewriterSteps(_ text: String) -> Int {
        (text.count + typeChars - 1) / typeChars
    }
}

/// A question handed to the next Ask screen (Home search's "Ask all meetings about ..."), once.
@MainActor
final class AskPrefill {
    static let shared = AskPrefill()
    private var text: String?

    func set(_ text: String?) { self.text = text }
    /// The pending question, once; nil after that.
    func take() -> String? {
        defer { text = nil }
        return text
    }
}

/// The Ask bar's state: the latest question and its answer. Switching session, or closing the
/// card, starts over; an answer that arrives after that is ignored (useSessionAsk.ts).
@MainActor
final class AskViewModel: ObservableObject {
    @Published var draft = ""
    @Published private(set) var status: AskStatus = .idle
    @Published private(set) var question = ""
    @Published private(set) var answer: AskAnswer?
    @Published private(set) var errorMessage: String?
    @Published private(set) var provider: String?

    private var request = 0
    private var meetingId: String?
    private var language: String?
    private var service: AskService = UnavailableAskService()
    private var task: Task<Void, Never>?

    /// Called by the view when it appears and whenever the scope changes.
    func configure(service: AskService, meetingId: String?, language: String?) {
        let scopeChanged = self.meetingId != meetingId
        self.service = service
        self.meetingId = meetingId
        self.language = language
        if scopeChanged {
            close()
            draft = ""
        }
    }

    func loadProvider() async {
        provider = await service.provider()
    }

    var citations: [AskCitation] {
        guard let answer, answer.found else { return [] }
        return answer.citations
    }

    /// Where the question went: the pink cloud warning, or once answered the dim on-device line.
    var disclosure: AskDisclosure? {
        AskRules.disclosure(provider: provider, device: AskCopy.deviceWord, answered: status == .answered)
    }

    /// Suggested questions while the bar is idle and the field empty.
    var showsSuggestions: Bool {
        AskRules.showsSuggestions(isIdle: status == .idle, draft: draft)
    }

    /// Puts a question in the field without asking it (the Search row's "Ask all meetings about ..."):
    /// with a cloud provider asking sends the lines off the device, so the person sends it. Only into an
    /// idle bar with an empty field.
    func prefill(_ text: String) {
        guard status == .idle, draft.isEmpty else { return }
        draft = text
    }

    func close() {
        request += 1
        task?.cancel()
        status = .idle
        question = ""
        answer = nil
        errorMessage = nil
    }

    func submit(_ text: String) {
        let asked = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !asked.isEmpty else { return }
        request += 1
        let mine = request
        question = asked
        draft = ""
        answer = nil
        errorMessage = nil
        status = .loading
        let service = service, meetingId = meetingId, language = language
        task?.cancel()
        task = Task { [weak self] in
            do {
                let result = try await service.ask(meetingId: meetingId, question: asked, language: language)
                guard let self, mine == self.request else { return }
                self.answer = result
                self.status = .answered
            } catch {
                guard let self, mine == self.request else { return }
                self.errorMessage = error.skjaldText
                self.status = .error
            }
        }
    }

    func retry() { submit(question) }
}
