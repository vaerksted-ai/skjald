import Foundation

/// An event pushed by the Rust core. Names and payloads match the Tauri app's events
/// (`recording-started`, `transcript-update`, `outcome-written`, `import-progress`, ...);
/// `payloadJSON` is the payload as JSON with camelCase keys.
struct CoreEvent: Sendable {
    let name: String
    let payloadJSON: String

    func decode<T: Decodable>(_ type: T.Type) -> T? {
        try? JSONDecoder().decode(T.self, from: Data(payloadJSON.utf8))
    }
}

/// Receives events from Rust (on whatever thread Rust calls from) and fans them out as an
/// AsyncStream, so a view model can `for await event in events.stream()` on the main actor.
///
/// Register once, right after opening the core: `core.setEventListener(listener: CoreEvents.shared)`.
final class CoreEvents: EventListener, @unchecked Sendable {
    static let shared = CoreEvents()

    private let lock = NSLock()
    private var continuations: [UUID: AsyncStream<CoreEvent>.Continuation] = [:]

    /// Each call gets its own stream; it finishes when the consuming task is cancelled.
    func stream() -> AsyncStream<CoreEvent> {
        AsyncStream { continuation in
            let id = UUID()
            lock.lock(); continuations[id] = continuation; lock.unlock()
            continuation.onTermination = { [weak self] _ in
                self?.lock.lock(); self?.continuations[id] = nil; self?.lock.unlock()
            }
        }
    }

    func onEvent(name: String, payloadJson: String) {
        let event = CoreEvent(name: name, payloadJSON: payloadJson)
        lock.lock(); let targets = Array(continuations.values); lock.unlock()
        for continuation in targets { continuation.yield(event) }
    }
}
