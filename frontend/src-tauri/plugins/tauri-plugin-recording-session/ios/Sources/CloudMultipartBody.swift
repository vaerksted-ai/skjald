import Foundation

/// Builds the `POST /v1/jobs` multipart body as a FILE (contract-v2: `metadata` first, then
/// `audio`; `Content-Length` required). A background `URLSession` can only upload from a file,
/// and the audio is streamed into it in chunks so a long meeting never sits in memory.
///
/// Pure Foundation, no UIKit: `frontend/scripts/test-cloud-multipart.sh` compiles this file with
/// `swiftc` on the Mac and checks the bytes against what the cloud service parses.
enum CloudMultipartBody {
  enum BuildError: Error, CustomStringConvertible {
    case cannotRead(String)
    case cannotWrite(String)
    var description: String {
      switch self {
      case .cannotRead(let m): return "Could not read the recording: \(m)"
      case .cannotWrite(let m): return "Could not prepare the upload: \(m)"
      }
    }
  }

  static func makeBoundary() -> String { "skjald-" + UUID().uuidString.lowercased() }

  /// Writes the body to `bodyURL` (replacing any file there) and returns its exact length in bytes.
  static func build(
    boundary: String,
    metadataJSON: String,
    audioURL: URL,
    bodyURL: URL
  ) throws -> UInt64 {
    let fm = FileManager.default
    try? fm.removeItem(at: bodyURL)
    guard fm.createFile(atPath: bodyURL.path, contents: nil) else {
      throw BuildError.cannotWrite("cannot create \(bodyURL.lastPathComponent)")
    }
    let out: FileHandle
    let input: FileHandle
    do { out = try FileHandle(forWritingTo: bodyURL) } catch { throw BuildError.cannotWrite("\(error)") }
    defer { try? out.close() }
    do { input = try FileHandle(forReadingFrom: audioURL) } catch { throw BuildError.cannotRead("\(error)") }
    defer { try? input.close() }

    var written: UInt64 = 0
    func put(_ data: Data) throws {
      do { try out.write(contentsOf: data) } catch { throw BuildError.cannotWrite("\(error)") }
      written += UInt64(data.count)
    }

    let head =
      "--\(boundary)\r\n"
      + "Content-Disposition: form-data; name=\"metadata\"\r\n"
      + "Content-Type: application/json\r\n\r\n"
      + metadataJSON + "\r\n"
      + "--\(boundary)\r\n"
      + "Content-Disposition: form-data; name=\"audio\"; filename=\"audio\"\r\n"
      + "Content-Type: application/octet-stream\r\n\r\n"
    try put(Data(head.utf8))

    let chunk = 1 << 20
    while true {
      let data: Data
      do { data = try input.read(upToCount: chunk) ?? Data() } catch { throw BuildError.cannotRead("\(error)") }
      if data.isEmpty { break }
      try put(data)
    }
    try put(Data("\r\n--\(boundary)--\r\n".utf8))
    return written
  }
}
