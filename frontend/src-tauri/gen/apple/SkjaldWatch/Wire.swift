import Foundation

/// The wire format shared with the phone. `tauri-plugin-watch-capture`'s `WatchWire` has its
/// own copy of these strings: the two sides share a format, not code.
enum Wire {
  static let id = "id"
  static let startedAtMs = "startedAtMs"
  static let durationSeconds = "durationSeconds"
  static let markersSeconds = "markersSeconds"
  /// Position of this chunk (0-based) and how many the recording has.
  static let chunkIndex = "chunkIndex"
  static let chunkCount = "chunkCount"
  static let acknowledged = "acknowledged"
}
