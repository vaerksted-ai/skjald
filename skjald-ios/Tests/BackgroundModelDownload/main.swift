import CryptoKit
import Foundation

// Runs BackgroundModelDownloader against a local HTTP server: a 30 MB file arrives whole with its progress counted, a 404
// is an error that leaves no file, and a cancel is reported as CANCELLED. A disk too full to hold twice the model refuses
// to start (nospace), a transfer off Wi-Fi waits for it or for the tap and the cap lets a small one through (wifi), and
// resume data the server cannot use falls back to a fresh start by itself (resume). The range_*, drop and xproc_* modes run
// against rangeserver.py, which does HTTP Range the way the real model hosts do: a stopped transfer continues from where it
// was (range_resume), a file that changed meanwhile or a server that ignores Range or rejects the Range request is fetched
// again from the start (range_changed, range_ignored, range_403, range_416), a dropped connection keeps its bytes (drop),
// and the resume data survives the process (xproc_a, then xproc_b in a new process). Run with scripts/test-model-download.sh.
setvbuf(stdout, nil, _IONBF, 0)
let args = CommandLine.arguments
guard args.count == 4 else { print("usage: main <port> <out dir> <ok|404|cancel>"); exit(2) }
let (port, out, mode) = (args[1], args[2], args[3])
let d = BackgroundModelDownloader.shared
let dest = "\(out)/\(mode.hasPrefix("xproc") ? "xproc" : mode).bin"

let base = "http://127.0.0.1:\(port)"
struct LogEntry: Decodable { let path: String; let range: String?; let ifRange: String?; let status: Int }
func serverLog(_ path: String) async -> [LogEntry] {
    guard let (data, _) = try? await URLSession.shared.data(from: URL(string: "\(base)/ctl/log")!),
          let all = try? JSONDecoder().decode([LogEntry].self, from: data) else { return [] }
    return all.filter { $0.path == path }
}
func serverSha(_ path: String) async -> String {
    struct S: Decodable { let sha256: String }
    guard let (data, _) = try? await URLSession.shared.data(from: URL(string: "\(base)/ctl/sha\(path)")!),
          let s = try? JSONDecoder().decode(S.self, from: data) else { return "?" }
    return s.sha256
}
func serverCall(_ path: String) async { _ = try? await URLSession.shared.data(from: URL(string: "\(base)\(path)")!) }
func fileSha(_ path: String) -> String {
    guard let data = try? Data(contentsOf: URL(fileURLWithPath: path)) else { return "-" }
    return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
}
func fileSize(_ path: String) -> Int { (try? FileManager.default.attributesOfItem(atPath: path)[.size] as? Int) ?? -1 }
/// Stops `key` once more than `bytes` have arrived, and waits until the downloader lists it as paused (or gives up).
func stopAfter(_ bytes: UInt64, key: String) {
    Task { while d.received(key: key) < bytes { try? await Task.sleep(nanoseconds: 2_000_000) }; d.cancel(key: key) }
}
func waitPaused(_ key: String) async -> BackgroundModelDownloader.Transfer? {
    for _ in 0..<100 {
        if let t = d.transfers.first(where: { $0.key == key && $0.state == .paused }) { return t }
        try? await Task.sleep(nanoseconds: 50_000_000)
    }
    return nil
}
func startOf(_ range: String?) -> Int? {
    guard let r = range, r.hasPrefix("bytes="), let n = Int(r.dropFirst(6).prefix(while: { $0 != "-" })) else { return nil }
    return n
}
let MB = 1024 * 1024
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
    case "nospace":
        d.freeSpace = { _ in 1024 * 1024 }
        do { try await d.download(key: dest, url: "http://127.0.0.1:\(port)/big.bin", dest: dest, expectedBytes: 100 * 1024 * 1024); check(false, "a full disk must throw") }
        catch { check("\(error)".contains(ModelDownloadRules.noSpacePrefix), "the error carries the marker: \(error)") }
        check(!FileManager.default.fileExists(atPath: dest), "no file is left")
        check(!d.transfers.contains { $0.key == dest }, "nothing is left running")
    case "wifi":
        d.wifiOnly = true
        d.network = .cellular
        let url = "http://127.0.0.1:\(port)/big.bin"
        let big = Task { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 300 * 1024 * 1024) }
        try? await Task.sleep(nanoseconds: 1_200_000_000)
        check(d.transfers.first { $0.state == .waitingForWiFi } != nil, "waits for Wi-Fi: \(d.transfers)")
        check(d.received(key: dest) == 0 && !FileManager.default.fileExists(atPath: dest), "nothing was fetched meanwhile")
        d.allowCellular()
        do { try await big.value } catch { check(false, "the tap lets it go: \(error)") }
        let size = (try? FileManager.default.attributesOfItem(atPath: dest)[.size] as? Int) ?? -1
        check(size == 30 * 1024 * 1024 + 4, "the file is whole after the tap (\(size))")
        // Switch off, a small file passes the cap on cellular without a tap.
        d.wifiOnly = false
        let small = "\(out)/small.bin"
        do { try await d.download(key: small, url: url, dest: small, expectedBytes: 1024 * 1024) } catch { check(false, "a small file goes on cellular: \(error)") }
        check(FileManager.default.fileExists(atPath: small), "the small file arrived")
        // Back on Wi-Fi, a waiting transfer starts by itself.
        d.wifiOnly = true; d.network = .cellular
        let again = "\(out)/again.bin"
        let waiting = Task { try await d.download(key: again, url: url, dest: again, expectedBytes: 300 * 1024 * 1024) }
        try? await Task.sleep(nanoseconds: 700_000_000)
        check(d.transfers.first { $0.state == .waitingForWiFi } != nil, "waits again")
        d.network = .wifi
        do { try await waiting.value } catch { check(false, "Wi-Fi returns, it goes: \(error)") }
        check(FileManager.default.fileExists(atPath: again), "the file arrived on Wi-Fi")
    case "resume":
        // Resume data the server cannot use (here it is not even a resume blob): the file is fetched from the start.
        d.savePaused(dest, data: Data("not resume data".utf8), bytes: 30 * 1024 * 1024)
        check(d.transfers.first { $0.key == dest }?.state == .paused, "a stopped transfer is listed as paused")
        do { try await d.download(key: dest, url: "http://127.0.0.1:\(port)/big.bin", dest: dest, expectedBytes: 0) } catch { check(false, "falls back to a fresh start: \(error)") }
        let size = (try? FileManager.default.attributesOfItem(atPath: dest)[.size] as? Int) ?? -1
        check(size == 30 * 1024 * 1024 + 4, "the file is whole (\(size))")
        check(!d.transfers.contains { $0.key == dest }, "the resume data is gone")
        // A stop with no resume data to keep (this server cannot continue a transfer) leaves nothing paused.
        Task { while d.received(key: dest + "2") == 0 { try? await Task.sleep(nanoseconds: 2_000_000) }; d.cancel(key: dest + "2") }
        do { try await d.download(key: dest + "2", url: "http://127.0.0.1:\(port)/big.bin", dest: dest + "2", expectedBytes: 0); check(false, "a stop must throw") }
        catch { check("\(error)".contains("CANCELLED"), "reported as cancelled: \(error)") }
    case "range_resume":
        await serverCall("/ctl/reset")
        let url = "\(base)/slow.bin"
        stopAfter(8 * UInt64(MB), key: dest)
        do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0); check(false, "a stop must throw") }
        catch { check("\(error)".contains("CANCELLED"), "reported as cancelled: \(error)") }
        let paused = await waitPaused(dest)
        check(paused != nil, "the stopped transfer is kept as paused")
        let kept = paused?.received ?? 0
        check(kept >= UInt64(MB), "it kept what had arrived (\(kept) bytes)")
        check(!FileManager.default.fileExists(atPath: dest), "no half file at the destination")
        do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0) } catch { check(false, "the second download threw \(error)") }
        check(fileSize(dest) == 30 * MB + 4, "the file is whole (\(fileSize(dest)))")
        check(fileSha(dest) == (await serverSha("/slow.bin")), "the bytes are the server's bytes (sha256)")
        let log = await serverLog("/slow.bin")
        check(log.count == 2, "exactly two requests: \(log)")
        if log.count == 2 {
            check(log[0].range == nil && log[0].status == 200, "first request is a plain GET: \(log[0])")
            let start = startOf(log[1].range)
            check(start != nil && start! > 0 && log[1].status == 206, "second asks for the rest with Range and gets 206: \(log[1])")
            check(start.map { UInt64($0) <= kept && kept - UInt64($0) < UInt64(MB) } ?? false, "and starts where the first stopped (range \(start ?? -1), kept \(kept))")
            check(log[1].ifRange != nil, "with an If-Range validator: \(log[1])")
        }
        check(!d.transfers.contains { $0.key == dest }, "nothing is left paused afterwards")
    case "range_changed":
        await serverCall("/ctl/reset")
        let url = "\(base)/changing.bin"
        stopAfter(8 * UInt64(MB), key: dest)
        do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0); check(false, "a stop must throw") } catch {}
        check(await waitPaused(dest) != nil, "paused with resume data")
        print("note: stopped and paused")
        let before = await serverSha("/changing.bin")
        await serverCall("/ctl/flip")
        let after = await serverSha("/changing.bin")
        check(before != after, "the server's file changed")
        do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0) } catch { check(false, "the download after the change threw \(error)") }
        check(fileSha(dest) == after, "the file is the NEW version whole, not old bytes joined to new (sha256)")
        let log = await serverLog("/changing.bin")
        check(log.contains { $0.range != nil && $0.ifRange != nil && $0.status == 200 }, "the resume was tried and answered 200 (the If-Range validator no longer matches): \(log)")
        // macOS's URLSession takes that whole 200 body as the file; another OS version may refuse it and the downloader then asks
        // again with a plain GET. Either way the file is the new version, and the last answer is a 200.
        check(log.last?.status == 200, "the last answer is a 200: \(log)")
        check(!d.transfers.contains { $0.key == dest }, "nothing is left paused")
    case "range_ignored", "range_403", "range_416":
        await serverCall("/ctl/reset")
        let name = mode == "range_ignored" ? "norange" : mode == "range_403" ? "expired" : "gone"
        let url = "\(base)/\(name).bin"
        stopAfter(8 * UInt64(MB), key: dest)
        do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0); check(false, "a stop must throw") } catch {}
        let paused = await waitPaused(dest)
        print("note: paused entry after the stop: \(paused.map { "\($0.received) bytes" } ?? "none (no resume data was produced)")")
        do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0) } catch { check(false, "the download threw instead of starting over: \(error)") }
        check(fileSize(dest) == 30 * MB + 4, "the file is whole (\(fileSize(dest)))")
        check(fileSha(dest) == (await serverSha("/\(name).bin")), "the bytes are the server's bytes (sha256)")
        let log = await serverLog("/\(name).bin")
        check(log.last?.status == 200, "the last answer is a full 200 (a plain GET, or the resume answered with the whole file): \(log)")
        check(!d.transfers.contains { $0.key == dest }, "nothing is left paused")
    case "drop":
        await serverCall("/ctl/reset")
        let url = "\(base)/drop.bin"
        var failed = false
        do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0) } catch { failed = true; print("note: the cut connection surfaced as: \(error)") }
        if failed {
            let paused = await waitPaused(dest)
            print("note: paused entry after the drop: \(paused.map { "\($0.received) bytes" } ?? "none")")
            do { try await d.download(key: dest, url: url, dest: dest, expectedBytes: 0) } catch { check(false, "the retry threw \(error)") }
        }
        check(fileSha(dest) == (await serverSha("/drop.bin")), "the file is whole and right after the drop (sha256)")
        let log = await serverLog("/drop.bin")
        print("note: requests: \(log)")
        check(log.count >= 2, "the file needed a second request: \(log)")
        check(log.dropFirst().contains { ($0.range != nil && $0.status == 206) || ($0.range == nil && $0.status == 200) }, "and it was answered")
        check(!d.transfers.contains { $0.key == dest }, "nothing is left paused")
    case "xproc_a":
        await serverCall("/ctl/reset")
        stopAfter(8 * UInt64(MB), key: dest)
        do { try await d.download(key: dest, url: "\(base)/slow.bin", dest: dest, expectedBytes: 0); check(false, "a stop must throw") } catch {}
        let paused = await waitPaused(dest)
        check(paused != nil && paused!.received >= UInt64(MB), "paused with bytes kept (\(paused?.received ?? 0)); this process now ends")
    case "xproc_b":
        // A new process: Swift seeds String.hashValue per process, so a resume file named after it would never be found.
        let listed = d.transfers.first { $0.key == dest }
        check(listed?.state == .paused && (listed?.received ?? 0) >= UInt64(MB), "the new process still lists the paused transfer: \(String(describing: listed))")
        do { try await d.download(key: dest, url: "\(base)/slow.bin", dest: dest, expectedBytes: 0) } catch { check(false, "the download threw \(error)") }
        check(fileSha(dest) == (await serverSha("/slow.bin")), "the file is whole and right (sha256)")
        let log = await serverLog("/slow.bin")
        let last = log.last
        check(last.map { (startOf($0.range) ?? 0) > 0 && $0.status == 206 } ?? false, "the new process asked only for the rest (Range, 206): \(log)")
    default:
        // Stop as soon as bytes flow (the first call also sets the session up, so a fixed delay is not reliable).
        Task { while d.received(key: dest) == 0 { try? await Task.sleep(nanoseconds: 2_000_000) }; d.cancel(key: dest) }
        do { try await d.download(key: dest, url: "http://127.0.0.1:\(port)/big.bin", dest: dest, expectedBytes: 0); check(false, "a cancel must throw") }
        catch { check("\(error)".contains("CANCELLED"), "reported as cancelled: \(error)") }
        check(!FileManager.default.fileExists(atPath: dest), "no file is left")
    }
    print(failures == 0 ? "\(mode): ok" : "\(mode): \(failures) FAILED")
    exit(failures == 0 ? 0 : 1)
}
RunLoop.main.run()
