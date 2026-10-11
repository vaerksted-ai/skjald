import Foundation

// Runs BackgroundModelDownloader against a local HTTP server: a 30 MB file arrives whole with its progress counted, a 404
// is an error that leaves no file, and a cancel is reported as CANCELLED. A disk too full to hold twice the model refuses
// to start (nospace), a transfer off Wi-Fi waits for it or for the tap and the cap lets a small one through (wifi), and
// resume data the server cannot use falls back to a fresh start by itself (resume). Run with scripts/test-model-download.sh.
let args = CommandLine.arguments
guard args.count == 4 else { print("usage: main <port> <out dir> <ok|404|cancel>"); exit(2) }
let (port, out, mode) = (args[1], args[2], args[3])
let d = BackgroundModelDownloader.shared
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
