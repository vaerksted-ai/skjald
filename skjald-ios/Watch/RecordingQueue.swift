import Foundation

/// A finished recording waiting to reach the phone.
struct QueuedRecording: Codable, Identifiable, Equatable {
  var id: String
  var title: String
  var startedAt: Date
  var durationSeconds: Double
  var markersSeconds: [Double]
  var bytes: Int64
  /// File names inside `Queue/<id>/`, in order. watchOS cannot join AAC files (no
  /// AVAssetExportSession), so the phone does; each chunk travels as its own file.
  var chunks: [String]
  var consentRequestId: String?
  var announcedAtMs: Double?
  var announceLine: String?
  /// True once the phone has acknowledged the import; the file is deleted then.
  var delivered = false

  /// "Design review"-style name line under the title: the start time and the length.
  var meta: String { "\(title) · \(timeString(durationSeconds))" }
}

/// The queue on disk: `queue.json` plus one directory of AAC chunks per recording. Everything the watch
/// has recorded and the phone has not yet acknowledged lives here, so a killed app loses
/// nothing already stopped.
final class RecordingQueue {
  static let shared = RecordingQueue()

  private let lock = NSLock()
  private var items: [QueuedRecording] = []

  static var directory: URL {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    let dir = base.appendingPathComponent("Queue", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  private var indexURL: URL { Self.directory.appendingPathComponent("queue.json") }

  static func directory(for id: String) -> URL { directory.appendingPathComponent(id, isDirectory: true) }
  static func chunkURL(_ id: String, _ name: String) -> URL { directory(for: id).appendingPathComponent(name) }

  init() {
    if let data = try? Data(contentsOf: indexURL),
      let decoded = try? JSONDecoder().decode([QueuedRecording].self, from: data)
    {
      items = decoded
    }
  }

  var all: [QueuedRecording] {
    lock.lock(); defer { lock.unlock() }
    return items
  }

  /// Recordings the phone has not acknowledged yet, oldest first.
  var pending: [QueuedRecording] { all.filter { !$0.delivered }.sorted { $0.startedAt < $1.startedAt } }

  func add(_ item: QueuedRecording) {
    lock.lock(); defer { lock.unlock() }
    items.removeAll { $0.id == item.id }
    items.append(item)
    save()
  }

  /// The phone imported it: drop the chunks and keep a delivered row so the watch can say so.
  func markDelivered(_ id: String) {
    lock.lock(); defer { lock.unlock() }
    guard let index = items.firstIndex(where: { $0.id == id }) else { return }
    items[index].delivered = true
    try? FileManager.default.removeItem(at: Self.directory(for: id))
    save()
  }

  private func save() {
    if let data = try? JSONEncoder().encode(items) { try? data.write(to: indexURL, options: .atomic) }
  }
}
