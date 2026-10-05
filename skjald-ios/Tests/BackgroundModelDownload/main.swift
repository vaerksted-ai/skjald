import Foundation

// Runs BackgroundModelDownloader against a local HTTP server: a 30 MB file arrives whole with its progress counted, a 404
// is an error that leaves no file, and a cancel is reported as CANCELLED. Run with scripts/test-model-download.sh.
let args = CommandLine.arguments
guard args.count == 4 else { print("usage: main <port> <out dir> <ok|404|cancel>"); exit(2) }
let (port, out, mode) = (args[1], args[2], args[3])
let d = BackgroundModelDownloader.shared
d.resume()
let dest = "\(out)/\(mode).bin"
Task {
    var failures = 0
    func check(_ ok: Bool, _ what: String) { if !ok { failures += 1; print("FAIL: \(what)") } }
    switch mode {
    case "ok":
        var last: UInt64 = 0
        let watcher = Task { while !Task.isCancelled { try? await Task.sleep(nanoseconds: 200_000_000); last = d.received(key: dest) } }
        do { try await d.download(key: dest, url: "http://127.0.0.1:\(port)/big.bin", dest: dest, expectedBytes: 0) } catch { check(false, "download threw \(error)") }
        watcher.cancel()
        let size = (try? FileManager.default.attributesOfItem(atPath: dest)[.size] as? Int) ?? -1
        check(size == 30 * 1024 * 1024 + 4, "the file is whole (\(size))")
        check(d.received(key: dest) == UInt64(size), "progress counted every byte")
    case "404":
        do { try await d.download(key: dest, url: "http://127.0.0.1:\(port)/missing.bin", dest: dest, expectedBytes: 0); check(false, "a 404 must throw") }
        catch { check("\(error)".contains("404"), "the error names the status: \(error)") }
        check(!FileManager.default.fileExists(atPath: dest), "no file is left")
    default:
        Task { try? await Task.sleep(nanoseconds: 50_000_000); d.cancel(key: dest) }
        do { try await d.download(key: dest, url: "http://127.0.0.1:\(port)/big.bin", dest: dest, expectedBytes: 0); check(false, "a cancel must throw") }
        catch { check("\(error)".contains("CANCELLED"), "reported as cancelled: \(error)") }
        check(!FileManager.default.fileExists(atPath: dest), "no file is left")
    }
    print(failures == 0 ? "\(mode): ok" : "\(mode): \(failures) FAILED")
    exit(failures == 0 ? 0 : 1)
}
RunLoop.main.run()
