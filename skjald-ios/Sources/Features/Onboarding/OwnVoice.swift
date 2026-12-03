import SwiftUI

/// Teaching Skjald the owner's own voice (first run and Settings > Privacy > Voices). The core turns a take into the voice
/// print of the fixed "Me" speaker; a voice that matches it is called "Me" in meetings where the microphone hears
/// everyone. The take itself is not kept. Copy mirrors the desktop app's `lib/ownVoice.ts`.
enum OwnVoiceCopy {
    static let seconds = 12
    static let title = "Teach Skjald your voice."
    static let body =
        "Read the lines below out loud. Skjald keeps a voice print on this \(deviceWordNow()), so in meetings where the microphone hears everyone it knows which voice is yours and calls it \u{201C}Me\u{201D}. The recording itself is not kept."
    /// The reading text in the phone's language: Danish on a Danish phone, else English.
    static var prompt: String {
        Locale.current.language.languageCode?.identifier == "da" ? promptDanish : promptEnglish
    }
    static let promptDanish =
        "Godmorgen, alle sammen. Tak fordi I har afsat tid i dag. Jeg vil gerne starte med et hurtigt overblik over, hvor vi st\u{00E5}r, s\u{00E5} h\u{00F8}re hvad der st\u{00E5}r i vejen for jer, og slutte af med, hvem der g\u{00F8}r hvad inden fredag."
    static let promptEnglish =
        "Good morning, everyone. Thanks for making time today. I would like to start with a quick look at where we are, then hear what is blocking you, and finish with who does what before Friday."
    static let start = "Start"
    static let listening = "Listening\u{2026} keep reading"
    static let saving = "Saving\u{2026}"
    static let done = "Done. Skjald will recognise you."
    static let again = "Record again"
    static let skip = "Not now"
    static let next = "Continue"
    static let settingsTitle = "My voice"
    static let settingsOn = "Skjald recognises you as \u{201C}Me\u{201D} in meetings."
    static let settingsOff = "Not taught yet. Meetings can still tell you from others by the microphone."
    static let settingsAction = "Record my voice"
    static let settingsRedo = "Record again"
    static let removeTitle = "Remove my voice"
    static let removeDescription = "Skjald forgets how you sound."
    static let remove = "Remove"
}

/// One take: listens for `OwnVoiceCopy.seconds` on the microphone, then hands the 16 kHz samples to the core.
@MainActor
final class OwnVoiceTake: ObservableObject {
    enum Phase: Equatable { case idle, listening, saving, done }

    @Published private(set) var phase: Phase = .idle
    @Published private(set) var secondsLeft = OwnVoiceCopy.seconds
    @Published private(set) var problem: String?

    private let capture = MicrophoneCapture()
    private let box = SampleBox()

    var busy: Bool { phase == .listening || phase == .saving }

    func start(core: @escaping () async throws -> SkjaldCore) async {
        guard !busy else { return }
        problem = nil
        box.reset()
        secondsLeft = OwnVoiceCopy.seconds
        capture.onSamples = { [box] in box.append($0) }
        do {
            guard await MicrophoneCapture.requestPermission() else { throw MicrophoneCapture.CaptureError.permissionDenied }
            phase = .listening
            try await capture.start()
        } catch {
            phase = .idle
            problem = error.localizedDescription
            return
        }
        for _ in 0..<OwnVoiceCopy.seconds {
            try? await Task.sleep(nanoseconds: 1_000_000_000)
            secondsLeft -= 1
        }
        capture.stop()
        phase = .saving
        do {
            try await core().ownVoiceEnroll(samples: box.take())
            phase = .done
        } catch {
            phase = .idle
            if let e = error as? SkjaldError, case .Failed(let message) = e { problem = message } else { problem = String(describing: error) }
        }
    }
}

/// The capture callback runs on a background queue.
private final class SampleBox: @unchecked Sendable {
    private let lock = NSLock()
    private var samples: [Float] = []

    func reset() { lock.lock(); samples = []; lock.unlock() }
    func append(_ more: [Float]) { lock.lock(); samples.append(contentsOf: more); lock.unlock() }
    func take() -> [Float] { lock.lock(); defer { lock.unlock() }; return samples }
}

/// The prompt, the state line and the button. Used by the first-run screen and by Settings.
struct OwnVoiceRecorder: View {
    @StateObject private var take = OwnVoiceTake()
    let core: () async throws -> SkjaldCore
    var onDone: () -> Void = {}

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(OwnVoiceCopy.prompt)
                .font(Theme.serif(18)).foregroundStyle(Theme.foreground)
                .padding(16).frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 16).fill(Color.white.opacity(0.06)))
            Group {
                switch take.phase {
                case .listening: Text("\(OwnVoiceCopy.listening) (\(take.secondsLeft)s)").foregroundStyle(Theme.pink)
                case .saving: Text(OwnVoiceCopy.saving).foregroundStyle(Theme.muted)
                case .done: Text(OwnVoiceCopy.done).foregroundStyle(Theme.cyan)
                case .idle:
                    if let problem = take.problem { Text(problem).foregroundStyle(Theme.pink) } else { Text(" ") }
                }
            }
            .font(Theme.body(15)).frame(minHeight: 22, alignment: .leading)
            .accessibilityAddTraits(.updatesFrequently)
            Button {
                Task { await take.start(core: core); if take.phase == .done { onDone() } }
            } label: {
                Text(take.phase == .done ? OwnVoiceCopy.again : OwnVoiceCopy.start).frame(maxWidth: .infinity)
            }
            .buttonStyle(OnboardingPrimaryButtonStyle())
            .disabled(take.busy)
        }
    }
}
