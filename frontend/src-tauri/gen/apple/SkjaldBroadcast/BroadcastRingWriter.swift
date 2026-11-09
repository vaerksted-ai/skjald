import Foundation

/// The extension's end of the audio hand-off (docs/IOS_SYSTEM_AUDIO.md): a ring buffer in one
/// file of the App Group container. Layout and rules are documented in
/// `skjald-core/src/recording/broadcast_ring.rs`, which reads it; keep the two in step
/// (`scripts/test-broadcast-ring.sh` writes with this file and reads with that one).
///
/// Foundation only, so it compiles in the extension, in the tests and on a Mac. No locks and no
/// allocation per call beyond one small buffer: this runs on ReplayKit's delivery queue inside
/// a process that is killed at about 50 MB.
final class BroadcastRingWriter {
  static let magic: UInt32 = 0x5242_4B53  // "SKBR"
  static let version: UInt32 = 1
  static let sampleRate: UInt32 = 16_000
  static let headerLength = 64
  /// Sixty seconds of 16 kHz mono Int16: 1.92 MB, a rounding error next to the 50 MB limit.
  static let defaultCapacity: UInt32 = sampleRate * 60

  enum State: UInt32 { case idle = 0, live = 1, stopped = 2, failed = 3 }

  private static let offCapacity = 12
  private static let offWriteIndex = 16
  private static let offHeartbeat = 24
  private static let offState = 32
  private static let offFlags = 36
  private static let offSession = 40

  private let fd: Int32
  private let capacity: UInt64
  /// Samples written since this broadcast began. The reader sees it as `write_index`.
  private(set) var written: UInt64 = 0

  /// Creates (or truncates) the ring at `url`, in state `live`. Returns nil when the file cannot
  /// be created, which the handler reports as a failed broadcast.
  init?(url: URL, capacity: UInt32 = BroadcastRingWriter.defaultCapacity, session: UInt64) {
    let fd = open(url.path, O_RDWR | O_CREAT | O_TRUNC, 0o644)
    guard fd >= 0 else { return nil }
    self.fd = fd
    self.capacity = UInt64(capacity)
    guard ftruncate(fd, off_t(Self.headerLength + Int(capacity) * 2)) == 0 else {
      close(fd)
      return nil
    }
    put32(Self.magic, at: 0)
    put32(Self.version, at: 4)
    put32(Self.sampleRate, at: 8)
    put32(capacity, at: Self.offCapacity)
    put64(session, at: Self.offSession)
    setState(.live)
  }

  deinit { close(fd) }

  func setState(_ state: State) { put32(state.rawValue, at: Self.offState) }

  /// True when the app asked for the broadcast to end (flag bit 0).
  var stopRequested: Bool {
    var v: UInt32 = 0
    return pread(fd, &v, 4, off_t(Self.offFlags)) == 4 && UInt32(littleEndian: v) & 1 != 0
  }

  /// Appends samples, then publishes the new write index and a heartbeat. Samples first, index
  /// second: a reader that sees the index sees the samples under it.
  func append(_ samples: UnsafeBufferPointer<Int16>, nowMs: UInt64) {
    var offset = 0
    while offset < samples.count {
      let start = Int(written % capacity)
      let room = Int(capacity) - start
      let n = min(room, samples.count - offset)
      // Little-endian on every Apple platform we ship to.
      let ptr = UnsafeRawPointer(samples.baseAddress! + offset)
      _ = pwrite(fd, ptr, n * 2, off_t(Self.headerLength + start * 2))
      written += UInt64(n)
      offset += n
    }
    put64(written, at: Self.offWriteIndex)
    put64(nowMs, at: Self.offHeartbeat)
  }

  /// Publishes a heartbeat without audio (called from a timer thread; a single 8-byte pwrite).
  func beat(nowMs: UInt64) { put64(nowMs, at: Self.offHeartbeat) }

  /// Appends `count` samples of silence, in small pieces so no big array is made.
  func appendSilence(count: Int, nowMs: UInt64) {
    let piece = [Int16](repeating: 0, count: 1600)
    var left = count
    while left > 0 {
      let n = min(left, piece.count)
      piece.withUnsafeBufferPointer { append(UnsafeBufferPointer(rebasing: $0[0..<n]), nowMs: nowMs) }
      left -= n
    }
  }

  private func put32(_ v: UInt32, at off: Int) {
    var le = v.littleEndian
    _ = pwrite(fd, &le, 4, off_t(off))
  }

  private func put64(_ v: UInt64, at off: Int) {
    var le = v.littleEndian
    _ = pwrite(fd, &le, 8, off_t(off))
  }
}
