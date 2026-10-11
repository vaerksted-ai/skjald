import Foundation

// The model download rules (ModelDownloadRules): the cellular cap and the Wi-Fi-only switch as one rule, the free-space
// factor, the RAM reasons and the storage bar. Run with scripts/test-model-download.sh.
var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) { if !ok { failures += 1; print("FAIL (line \(line)): \(what)") } }
func equal<T: Equatable>(_ a: T, _ b: T, _ what: String, line: Int = #line) {
    if a != b { failures += 1; print("FAIL (line \(line)): \(what)\n  got:      \(a)\n  expected: \(b)") }
}
typealias R = ModelDownloadRules
let MB: UInt64 = 1024 * 1024, GB: UInt64 = 1024 * 1024 * 1024

// Wi-Fi only and the cap are one rule.
check(R.needsWiFi(wifiOnly: true, bytes: 10 * MB, allowedOnCellular: false), "switch on: even a small file waits")
check(!R.needsWiFi(wifiOnly: false, bytes: 200 * MB, allowedOnCellular: false), "switch off: exactly the cap may start")
check(R.needsWiFi(wifiOnly: false, bytes: 200 * MB + 1, allowedOnCellular: false), "switch off: one byte over the cap waits")
check(R.needsWiFi(wifiOnly: false, bytes: 547 * MB, allowedOnCellular: false), "the large Whisper waits off Wi-Fi")
check(!R.needsWiFi(wifiOnly: true, bytes: 2 * GB, allowedOnCellular: true), "a tap on Download now overrides both")
check(!R.needsWiFi(wifiOnly: false, bytes: 0, allowedOnCellular: false), "unknown size is treated as small")
check(R.isWaitingForWiFi(needsWiFi: true, network: .cellular), "needs Wi-Fi on cellular: waiting")
check(R.isWaitingForWiFi(needsWiFi: true, network: .none), "needs Wi-Fi with no network: waiting")
check(!R.isWaitingForWiFi(needsWiFi: true, network: .wifi), "needs Wi-Fi on Wi-Fi: goes")
check(!R.isWaitingForWiFi(needsWiFi: false, network: .cellular), "small file on cellular: goes")
equal(R.cellularMaxBytesWithoutAsk, 200 * MB, "the cap placeholder is 200 MB")

// Free space is twice the size.
equal(R.spaceNeeded(bytes: 547 * MB), 1094 * MB, "twice 547 MB")
check(R.enoughSpace(free: 1094 * MB, bytes: 547 * MB), "exactly twice is enough")
check(!R.enoughSpace(free: 1094 * MB - 1, bytes: 547 * MB), "one byte short is not")
check(R.enoughSpace(free: 0, bytes: 0), "an unknown size is never refused")
check(R.noSpaceMessage(bytes: GB, free: 500 * MB).hasPrefix(R.noSpacePrefix), "the message carries its marker")
equal(R.noSpaceMessage(bytes: GB, free: 500 * MB), "NO_SPACE: Needs 2.0 GB free, 500 MB is free", "the message says both numbers")

// RAM: the core's tiers (7 GiB, 5 GiB, 3 GiB) read as 8, 6 and 4 GB.
equal(R.marketedGb(thresholdMib: 7 * 1024), 8, "7 GiB tier is the 8 GB phone")
equal(R.marketedGb(thresholdMib: 5 * 1024), 6, "5 GiB tier is the 6 GB phone")
equal(R.deviceGb(reportedMib: 5700), 6, "a 6 GB iPhone reports about 5.6 GiB")
equal(R.deviceGb(reportedMib: 7800), 8, "an 8 GB iPhone reports about 7.6 GiB")
check(R.runs(minMib: nil, deviceMib: 3800), "no floor runs everywhere")
check(!R.runs(minMib: 7 * 1024, deviceMib: 5700), "the 4B does not run on a 6 GB phone")
check(R.runs(minMib: 7 * 1024, deviceMib: 7800), "the 4B runs on an 8 GB phone")
equal(R.wontRunReason(minMib: 7 * 1024, deviceMib: 5700, deviceName: "iPhone"), "Needs 8 GB RAM \u{00B7} this iPhone has 6", "the design's reason")
equal(R.wontRunReason(minMib: 7 * 1024, deviceMib: 5700, deviceName: "iPad"), "Needs 8 GB RAM \u{00B7} this iPad has 6", "the device word follows")
check(R.wontRunReason(minMib: 5 * 1024, deviceMib: 5700, deviceName: "iPhone") == nil, "no reason when it runs")
check(R.wontRunReason(minMib: nil, deviceMib: 100, deviceName: "iPhone") == nil, "no floor, no reason")

// The storage bar.
let none = R.storageShares(transcriber: 0, writer: 0, free: 38 * GB)
equal(none.transcriber, 0, "nothing downloaded: no cyan"); equal(none.writer, 0, "nothing downloaded: no pink")
let bar = R.storageShares(transcriber: 547 * MB, writer: 1221 * MB, free: 38 * GB)
check(bar.transcriber > 0 && bar.writer > bar.transcriber, "the Writer is the larger share")
check(bar.transcriber + bar.writer <= 1, "shares fit the bar")
let sliver = R.storageShares(transcriber: 31 * MB, writer: 0, free: 200 * GB)
equal(sliver.transcriber, R.minimumShare, "a tiny model still shows")
let squeezed = R.storageShares(transcriber: 10 * GB, writer: 10 * GB, free: 0)
check(abs(squeezed.transcriber + squeezed.writer - 1) < 1e-9, "a full phone fills the bar")
equal(R.storageShares(transcriber: 0, writer: 0, free: 0).transcriber, 0, "empty everything: no division by zero")

// Resume data.
let plist: [String: Any] = ["NSURLSessionResumeBytesReceived": 123_456]
let blob = try! PropertyListSerialization.data(fromPropertyList: plist, format: .binary, options: 0)
equal(R.resumedBytes(in: blob), 123_456, "bytes read from resume data")
check(R.resumedBytes(in: Data("nope".utf8)) == nil, "not a plist: nil")

// Sizes.
equal(R.formatBytes(547 * MB), "547 MB", "MB"); equal(R.formatBytes(1221 * MB), "1.2 GB", "GB")
equal(R.progressLabel(done: 312 * MB, total: 740 * MB), "312 of 740 MB", "progress label")

print(failures == 0 ? "rules: ok" : "rules: \(failures) FAILED")
exit(failures == 0 ? 0 : 1)
