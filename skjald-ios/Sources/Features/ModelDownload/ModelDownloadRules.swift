import Foundation

/// The rules of a model download, with nothing but Foundation in them so `scripts/test-model-download.sh` can run
/// them on the Mac: when a transfer waits for Wi-Fi, how much free space it needs, which models a device can run,
/// and the shares of the Models page's storage bar. `BackgroundModelDownloader` applies them; `ModelsPage` shows them.
enum ModelDownloadRules {
    // MARK: Product values (DECISIONS.md, "Product to confirm")

    /// `models.cellular.maxMBWithoutAsk`: off Wi-Fi, a transfer larger than this never starts without a tap.
    // TODO(product): 200 MB is the placeholder from the design handoff; confirm.
    static let cellularMaxBytesWithoutAsk: UInt64 = 200 * 1024 * 1024

    /// `models.freeSpaceFactor`: a download needs this many times its size free before it starts (the file lands
    /// in the system's temporary store and is then moved into place, and the phone needs room to keep working).
    // TODO(product): 2x is the placeholder from the design handoff; confirm.
    static let freeSpaceFactor: Double = 2

    // MARK: Network

    /// What the phone is on, as far as a download cares: Wi-Fi (or wired), cellular (or any path iOS calls expensive),
    /// or nothing.
    enum Network: Equatable { case wifi, cellular, none }

    /// Whether a transfer of `bytes` must wait for Wi-Fi. `wifiOnly` is the Settings switch; `allowedOnCellular` is the
    /// person's "Download now" tap for this one transfer, which overrides both the switch and the cap. With neither,
    /// anything over the cap waits. An unknown size (0) is treated as small.
    static func needsWiFi(wifiOnly: Bool, bytes: UInt64, allowedOnCellular: Bool) -> Bool {
        if allowedOnCellular { return false }
        if wifiOnly { return true }
        return bytes > cellularMaxBytesWithoutAsk
    }

    /// Whether a transfer that needs Wi-Fi is waiting right now: it is, unless the phone is on Wi-Fi.
    static func isWaitingForWiFi(needsWiFi: Bool, network: Network) -> Bool {
        needsWiFi && network != .wifi
    }

    // MARK: Disk

    /// The free space a download of `bytes` needs before it starts.
    static func spaceNeeded(bytes: UInt64) -> UInt64 {
        UInt64((Double(bytes) * freeSpaceFactor).rounded(.up))
    }

    /// Whether `free` bytes is enough to start a download of `bytes`. An unknown size (0) is never refused.
    static func enoughSpace(free: UInt64, bytes: UInt64) -> Bool {
        bytes == 0 || free >= spaceNeeded(bytes: bytes)
    }

    /// The marker at the front of the error a download throws when the disk is too full, so a screen can tell it
    /// from a network failure and offer Storage instead of Retry.
    static let noSpacePrefix = "NO_SPACE:"

    static func noSpaceMessage(bytes: UInt64, free: UInt64) -> String {
        "\(noSpacePrefix) Needs \(formatBytes(spaceNeeded(bytes: bytes))) free, \(formatBytes(free)) is free"
    }

    // MARK: RAM

    /// "8" for a tier the core states as 7 GiB, "6" for 5 GiB, "4" for 3 GiB: devices report less than their marketed
    /// RAM (a "6 GB" iPhone has about 5.6 GiB), so the core's thresholds sit one gigabyte under the marketed size.
    static func marketedGb(thresholdMib: UInt64) -> UInt64 {
        thresholdMib / 1024 + 1
    }

    /// The marketed size of this device's RAM: what it reports, rounded up to the next whole gigabyte (5.6 GiB -> 6).
    static func deviceGb(reportedMib: UInt64) -> UInt64 {
        (reportedMib + 1023) / 1024
    }

    /// Whether a model whose floor is `minMib` (nil: none) is offered on a device reporting `deviceMib`.
    static func runs(minMib: UInt64?, deviceMib: UInt64) -> Bool {
        minMib.map { deviceMib >= $0 } ?? true
    }

    /// "Needs 8 GB RAM · this iPhone has 6", or nil when the model runs here. The numbers are the recommendation's
    /// tiers (the core's `ios_min_ram_mib`), said as marketed sizes.
    static func wontRunReason(minMib: UInt64?, deviceMib: UInt64, deviceName: String) -> String? {
        guard let minMib, !runs(minMib: minMib, deviceMib: deviceMib) else { return nil }
        return "Needs \(marketedGb(thresholdMib: minMib)) GB RAM \u{00B7} this \(deviceName) has \(deviceGb(reportedMib: deviceMib))"
    }

    // MARK: Storage bar

    /// The transcriber's and the Writer's share of the bar, as fractions of what is downloaded plus what is free, so the
    /// bar says how much of the phone the models take. A model that is there but tiny next to the free space still
    /// gets a sliver (`minimumShare`), so it is seen. Nothing downloaded: both zero.
    static let minimumShare = 0.03

    static func storageShares(transcriber: UInt64, writer: UInt64, free: UInt64) -> (transcriber: Double, writer: Double) {
        let total = Double(transcriber + writer + free)
        guard total > 0 else { return (0, 0) }
        func share(_ bytes: UInt64) -> Double {
            bytes == 0 ? 0 : max(minimumShare, Double(bytes) / total)
        }
        let t = share(transcriber), w = share(writer)
        // Two slivers never add up past the bar.
        let sum = t + w
        return sum > 1 ? (t / sum, w / sum) : (t, w)
    }

    // MARK: Resume data

    /// The bytes a paused transfer had received, read from the resume data `URLSession` hands back
    /// (`NSURLSessionResumeBytesReceived`); nil when the blob is not a resume plist.
    static func resumedBytes(in resumeData: Data) -> UInt64? {
        guard let plist = try? PropertyListSerialization.propertyList(from: resumeData, options: [], format: nil),
              let dict = plist as? [String: Any] else { return nil }
        if let n = dict["NSURLSessionResumeBytesReceived"] as? UInt64 { return n }
        if let n = dict["NSURLSessionResumeBytesReceived"] as? Int, n >= 0 { return UInt64(n) }
        return nil
    }

    // MARK: Sizes

    /// "547 MB", "1.2 GB": the way the Models page says a size (binary units, like iOS Storage).
    static func formatBytes(_ bytes: UInt64) -> String {
        let gb = Double(1 << 30)
        if Double(bytes) >= gb { return String(format: "%.1f GB", Double(bytes) / gb) }
        return "\(max(1, Int((Double(bytes) / Double(1 << 20)).rounded()))) MB"
    }

    /// "312 of 740 MB": progress in whole megabytes.
    static func progressLabel(done: UInt64, total: UInt64) -> String {
        let mb = { (b: UInt64) in Int((Double(b) / Double(1 << 20)).rounded()) }
        return "\(mb(done)) of \(mb(total)) MB"
    }
}
