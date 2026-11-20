import AVFoundation
import Foundation
import UIKit
import WatchConnectivity

/// The phone's end of Apple Watch capture (a port of `tauri-plugin-watch-capture`'s Swift).
///
/// The watch sends a recording as AAC chunks, one file each (watchOS cannot join them), each one as soon
/// as its chunk is closed, so most of a recording is here before Stop is tapped. Each chunk
/// is moved out of WatchConnectivity's temporary inbox at once (the system deletes it when the
/// delegate callback returns) into `Application Support/WatchInbox/<id>.chunks/`. When Stop is tapped
/// the watch sends a `recording_finished` message naming the chunks; once that and every chunk it names
/// are here they are joined into `<id>.m4a`, and the core imports that
/// (`SkjaldCore.watchIngest`: the session, its markers and its consent record are stored, and only
/// then does the core call `acknowledge` here, which tells the watch it may delete its copy). A
/// file stays in the inbox until then; if the app dies in between, the next launch offers it again.
/// Re-sent files are harmless: once acknowledged an id leaves a `.done` marker, and a repeat
/// transfer is answered without being imported.
///
/// What the app does with the rest of the conversation: it sends the watch its settings (application
/// context), shows the participant card when the watch asks for one, answers "n of m agreed", and
/// tells the watch when a watch session's write-up is finished.
///
/// NOT verified on a paired watch: this has been compiled and its pure rules run on the Mac, nothing more.
final class WatchConnection: NSObject, WCSessionDelegate, @unchecked Sendable {
    static let shared = WatchConnection()

    /// The app's one core. Set by `WatchHost` before `start()`.
    private var coreProvider: (@Sendable () async throws -> SkjaldCore)?
    /// Called on the main actor when the watch asks the phone to show something.
    var onConsentRequested: (@MainActor (String) -> Void)?
    var onConsentCancelled: (@MainActor (String) -> Void)?
    var onOpenSession: (@MainActor (String) -> Void)?
    var onStatusChanged: (@MainActor (WatchRules.Status) -> Void)?
    var onSessionImported: (@MainActor (String) -> Void)?

    private let lock = NSLock()
    private var started = false
    private var assembling = Set<String>()
    private var ingesting = Set<String>()
    private var writingUp = false
    private var context: [String: Any] = [:]
    private var eventTask: Task<Void, Never>?

    var supported: Bool { WCSession.isSupported() }

    // MARK: Start

    func start(core: @escaping @Sendable () async throws -> SkjaldCore) {
        lock.lock()
        coreProvider = core
        let already = started
        started = true
        lock.unlock()
        guard !already, WCSession.isSupported() else { return }
        let session = WCSession.default
        session.delegate = self
        session.activate()
        offerPendingFiles()
        Task { await writeUpPending() }
        // Write-up finished -> "Ready on iPhone" on the watch, for watch sessions.
        eventTask = Task { [weak self] in
            for await event in CoreEvents.shared.stream() where event.name == "outcome-written" {
                struct Payload: Decodable { let meetingId: String }
                if let id = event.decode(Payload.self)?.meetingId { await self?.notifyOutcomeReady(meetingId: id) }
            }
        }
    }

    private func core() async throws -> SkjaldCore {
        guard let provider = coreProvider else { throw SkjaldError.Failed(message: "The core is not open yet") }
        return try await provider()
    }

    // MARK: Inbox

    private static var inbox: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let dir = base.appendingPathComponent("WatchInbox", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    private static func audioURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).m4a") }
    private static func chunksURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).chunks", isDirectory: true) }
    private static func metaURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).json") }
    private static func doneURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).done") }
    /// An imported recording whose write-up has not been made yet: the session's id, then the attempts so far.
    private static func writeupURL(_ id: String) -> URL { inbox.appendingPathComponent("\(id).writeup") }

    private func readMeta(_ id: String) -> [String: Any] {
        (try? Data(contentsOf: Self.metaURL(id)))
            .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:]
    }

    /// Chunks arrive one at a time while the watch is still recording, and the "finished" message
    /// arrives on its own: each adds its keys to what is already known, never replaces it.
    private func mergeMeta(_ id: String, _ new: [String: Any]) throws {
        lock.lock(); defer { lock.unlock() }
        var merged = readMeta(id)
        for (key, value) in new { merged[key] = value }
        try JSONSerialization.data(withJSONObject: merged).write(to: Self.metaURL(id), options: .atomic)
    }

    private func recording(id: String, meta: [String: Any]) -> WatchRecordingRecord {
        WatchRecordingRecord(
            id: id,
            path: Self.audioURL(id).path,
            startedAtMs: (meta[WatchPhoneWire.startedAtMs] as? Double) ?? 0,
            durationSeconds: (meta[WatchPhoneWire.durationSeconds] as? Double) ?? 0,
            markersSeconds: (meta[WatchPhoneWire.markersSeconds] as? [Double]) ?? [],
            consentRequestId: (meta[WatchPhoneWire.consentRequestId] as? String) ?? "",
            announcedAtMs: (meta[WatchPhoneWire.announcedAtMs] as? Double) ?? 0,
            announceLine: (meta[WatchPhoneWire.announceLine] as? String) ?? ""
        )
    }

    /// Anything received before the last exit and never imported.
    private func offerPendingFiles() {
        DispatchQueue.global(qos: .utility).async { [self] in
            let fm = FileManager.default
            let names = (try? fm.contentsOfDirectory(atPath: Self.inbox.path)) ?? []
            for id in WatchRules.pendingIDs(inbox: names) {
                if fm.fileExists(atPath: Self.audioURL(id).path) {
                    ingest(id: id)
                } else {
                    // Every chunk arrived but the app died before they were joined.
                    assembleIfComplete(id)
                }
            }
        }
    }

    private func finishedAssembling(_ id: String) {
        lock.lock(); assembling.remove(id); lock.unlock()
    }

    /// Joins the chunks into `<id>.m4a` once all of them are here, then hands the recording to the core.
    private func assembleIfComplete(_ id: String) {
        let fm = FileManager.default
        let meta = readMeta(id)
        // Known only once the watch has said the recording stopped (its "finished" message, or the
        // chunk count an older watch build put on every chunk).
        let indices = WatchRules.expectedIndices(
            list: (meta[WatchPhoneWire.chunkIndices] as? [NSNumber])?.map(\.intValue),
            count: meta[WatchPhoneWire.chunkCount] as? Int)
        let names = ((try? fm.contentsOfDirectory(atPath: Self.chunksURL(id).path)) ?? [])
        guard let indices, WatchRules.isComplete(chunkNames: names, indices: indices) else { return }
        let chunks = WatchRules.joinOrder(names, indices: indices).map { Self.chunksURL(id).appendingPathComponent($0) }

        lock.lock()
        let first = assembling.insert(id).inserted
        lock.unlock()
        guard first else { return }

        Task { [self] in
            defer { finishedAssembling(id) }
            let composition = AVMutableComposition()
            guard let track = composition.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) else { return }
            var cursor = CMTime.zero
            for chunk in chunks {
                let asset = AVURLAsset(url: chunk)
                guard let source = try? await asset.loadTracks(withMediaType: .audio).first,
                      let length = try? await asset.load(.duration)
                else { return }
                do { try track.insertTimeRange(CMTimeRange(start: .zero, duration: length), of: source, at: cursor) } catch { return }
                cursor = cursor + length
            }
            let output = Self.audioURL(id)
            try? fm.removeItem(at: output)
            guard let export = AVAssetExportSession(asset: composition, presetName: AVAssetExportPresetPassthrough) else { return }
            export.outputURL = output
            export.outputFileType = .m4a
            await export.export()
            guard export.status == .completed else {
                try? fm.removeItem(at: output)  // a later launch tries again from the chunks
                return
            }
            try? fm.removeItem(at: Self.chunksURL(id))
            ingest(id: id)
        }
    }

    /// The app came to the front: finish what had to wait for it (a recording that arrived while the phone was
    /// locked, and the write-up of any recording already imported).
    func resumeWhenInFront() {
        Task { @MainActor in SystemNotifications.clearWatchWaiting() }
        offerPendingFiles()
        Task { await writeUpPending() }
    }

    private static func appIsInFront() async -> Bool {
        await MainActor.run { UIApplication.shared.applicationState == .active }
    }

    /// Hands one joined recording to the core, which imports it once and calls back to acknowledge, then
    /// writes it up. The import transcribes on the GPU, which iOS refuses an app behind the lock screen, so
    /// with the app out of sight the recording waits (and the person is told) until it is opened.
    /// A failure leaves the file where it is for the next launch.
    private func ingest(id: String) {
        lock.lock()
        let first = ingesting.insert(id).inserted
        lock.unlock()
        guard first else { return }
        let record = recording(id: id, meta: readMeta(id))
        // Woken in the background, the app gets seconds, not minutes: ask for more time so the import and
        // the acknowledgement can finish. If time runs out the file stays and is offered at the next launch.
        let app = UIApplication.shared
        var task = UIBackgroundTaskIdentifier.invalid
        task = app.beginBackgroundTask(withName: "watch-ingest") {
            app.endBackgroundTask(task)
            task = .invalid
        }
        Task { [self] in
            defer {
                lock.lock(); ingesting.remove(id); lock.unlock()
                if task != .invalid { app.endBackgroundTask(task) }
            }
            guard await Self.appIsInFront() else {
                await SystemNotifications.postWatchRecordingWaiting()
                return
            }
            do {
                let core = try await core()
                let meetingId = try await core.watchIngest(recording: record, acknowledger: WatchAcknowledgerBridge(connection: self))
                // A recording from the watch is a meeting: it counts once it is saved here, even past the limit
                // (it was made before the watch knew), and it is never refused.
                await MeetingAllowance.shared.countSaved()
                if let handler = onSessionImported { await handler(meetingId) }
                // The summary is what the watch is waiting for ("Ready on iPhone"): nothing else writes it
                // for a recording that did not start on the phone. Remembered on disk until it is done.
                try? Data(meetingId.utf8).write(to: Self.writeupURL(id), options: .atomic)
                await refreshStatus()
                await writeUpPending()
            } catch {
                // Not acknowledged: the file stays in the inbox and is offered again at the next launch.
                NSLog("watch: import of \(id) failed: \(error)")
            }
        }
    }

    /// Writes up every imported watch recording that has no write-up yet. The core holds the write-up back
    /// while the app is out of sight (the on-device model needs the GPU) and does it when the app is in front.
    /// Three failures in a row and the recording is left alone ("Write it up again" is still on its screen).
    func writeUpPending() async {
        lock.lock()
        if writingUp { lock.unlock(); return }
        writingUp = true
        lock.unlock()
        defer { lock.lock(); writingUp = false; lock.unlock() }
        let names = (try? FileManager.default.contentsOfDirectory(atPath: Self.inbox.path)) ?? []
        for name in names where name.hasSuffix(".writeup") {
            let id = String(name.dropLast(".writeup".count))
            guard WatchRules.isSafeID(id) else { continue }
            let url = Self.writeupURL(id)
            let lines = ((try? String(contentsOf: url, encoding: .utf8)) ?? "").split(separator: "\n").map(String.init)
            guard let meetingId = lines.first, !meetingId.isEmpty else {
                try? FileManager.default.removeItem(at: url)
                continue
            }
            let attempts = lines.count > 1 ? (Int(lines[1]) ?? 0) : 0
            do {
                try await OutcomeActions.current.writeOutcome(meetingId, nil)
                try? FileManager.default.removeItem(at: url)
            } catch {
                NSLog("watch: write-up of \(meetingId) failed: \(error)")
                if attempts + 1 >= 3 {
                    try? FileManager.default.removeItem(at: url)
                } else {
                    try? Data("\(meetingId)\n\(attempts + 1)".utf8).write(to: url, options: .atomic)
                }
            }
        }
    }

    /// The recording is imported: remember it, free the space, and tell the watch it may delete its
    /// copy. `transferUserInfo` is queued, so this works while the watch is out of reach.
    func acknowledge(_ id: String) throws {
        guard WatchRules.isSafeID(id) else { throw SkjaldError.Failed(message: "Invalid recording id") }
        let fm = FileManager.default
        fm.createFile(atPath: Self.doneURL(id).path, contents: Data())
        try? fm.removeItem(at: Self.audioURL(id))
        try? fm.removeItem(at: Self.chunksURL(id))
        try? fm.removeItem(at: Self.metaURL(id))
        sendAcknowledgement(id)
    }

    private func sendAcknowledgement(_ id: String) {
        guard WCSession.isSupported(), WCSession.default.activationState == .activated else { return }
        WCSession.default.transferUserInfo([WatchPhoneWire.acknowledged: id])
    }

    // MARK: Status (Settings > Apple Watch)

    /// What `WCSession` says, with the queue the watch last reported plus what waits here.
    func status() -> WatchRules.Status {
        guard WCSession.isSupported() else { return .none }
        let session = WCSession.default
        let received = session.receivedApplicationContext
        let names = (try? FileManager.default.contentsOfDirectory(atPath: Self.inbox.path)) ?? []
        return WatchRules.Status(
            supported: true,
            paired: session.isPaired,
            installed: session.isWatchAppInstalled,
            reachable: session.isReachable,
            queueCount: ((received[WatchPhoneWire.queueCount] as? Int) ?? 0) + WatchRules.pendingIDs(inbox: names).count,
            queueBytes: (received[WatchPhoneWire.queueBytes] as? Int) ?? 0
        )
    }

    private func refreshStatus() async {
        let value = status()
        if let handler = onStatusChanged { await handler(value) }
    }

    // MARK: Settings and the next meeting (phone -> watch)

    /// Reads the settings (and the next calendar meeting) and sends them as the application context.
    /// Only the latest matters, so the watch gets one dictionary, never a backlog.
    func pushContext() async {
        guard WCSession.isSupported() else { return }
        guard let core = try? await core() else { return }
        await syncNextMeeting(core)
        let c = await core.watchContext()
        // The meeting gate: the watch records on its own, so it is told whether the phone would let the next meeting start.
        let meetingsOpen = await MeetingAllowance.shared.check().isOpen
        lock.lock()
        context[WatchPhoneWire.ctxMeetingsOpen] = meetingsOpen
        if let v = c.announce { context[WatchPhoneWire.ctxAnnounce] = v }
        if let v = c.strict { context[WatchPhoneWire.ctxStrict] = v }
        if let v = c.announceLine { context[WatchPhoneWire.ctxAnnounceLine] = v }
        if let v = c.showReminders { context[WatchPhoneWire.ctxShowReminders] = v }
        if let v = c.uploadFromWatch { context[WatchPhoneWire.ctxUploadFromWatch] = v }
        if let v = c.processOn { context[WatchPhoneWire.ctxProcessOn] = v }
        if let title = c.nextTitle {
            context[WatchPhoneWire.ctxNextTitle] = title
            context[WatchPhoneWire.ctxNextStartMs] = c.nextStartMs ?? 0
            context[WatchPhoneWire.ctxNextPlace] = c.nextPlace ?? ""
        }
        lock.unlock()
        sendContext()
    }

    /// The next meeting in the next day, from the calendars on the device, for the complication.
    private func syncNextMeeting(_ core: SkjaldCore) async {
        let now = Date()
        let next = await MainActor.run {
            AppleCalendarReader().events(from: now, to: now.addingTimeInterval(24 * 3600), limit: 1).first
        }
        do {
            if let next {
                try await core.watchSyncState(
                    announceLine: nil,
                    nextMeeting: WatchNextMeeting(title: next.title, startMs: next.start.timeIntervalSince1970 * 1000, place: ""),
                    clearNextMeeting: false)
            } else {
                try await core.watchSyncState(announceLine: nil, nextMeeting: nil, clearNextMeeting: true)
            }
        } catch {
            NSLog("watch: could not record the next meeting: \(error)")
        }
    }

    private func sendContext() {
        guard WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isPaired else { return }
        lock.lock()
        let snapshot = context
        lock.unlock()
        try? WCSession.default.updateApplicationContext(snapshot)
    }

    // MARK: The participant card (watch asks, phone answers)

    /// "n of m agreed" for the watch's consent screen. Sent as a message for immediacy and kept in
    /// the context so a watch that was not listening reads it when it wakes.
    func sendConsentProgress(requestId: String, agreed: Int, total: Int) {
        let progress: [String: Any] = [
            WatchPhoneWire.requestId: requestId, WatchPhoneWire.agreed: agreed, WatchPhoneWire.total: total,
        ]
        lock.lock()
        context[WatchPhoneWire.ctxConsent] = progress
        lock.unlock()
        sendContext()
        if WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isReachable {
            var message = progress
            message[WatchPhoneWire.kind] = WatchPhoneWire.kindConsentProgress
            WCSession.default.sendMessage(message, replyHandler: nil, errorHandler: nil)
        }
    }

    /// The write-up of a watch recording is finished: the watch shows "Ready on iPhone". Not a watch
    /// session: nothing to do.
    private func notifyOutcomeReady(meetingId: String) async {
        guard let core = try? await core(), let target = await core.watchOutcomeTarget(meetingId: meetingId) else { return }
        guard WatchRules.isSafeID(target.watchId) else { return }
        guard WCSession.isSupported(), WCSession.default.activationState == .activated, WCSession.default.isPaired else { return }
        WCSession.default.transferUserInfo([
            WatchPhoneWire.outcomeReady: target.watchId,
            WatchPhoneWire.meetingId: meetingId,
            WatchPhoneWire.title: target.title,
        ])
    }

    // MARK: WCSessionDelegate

    func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
        guard state == .activated else { return }
        Task { await pushContext(); await refreshStatus() }
        // Acknowledgements sent before the session was active were dropped. Say it again for every
        // recording already imported: the watch ignores an id it no longer has.
        let names = (try? FileManager.default.contentsOfDirectory(atPath: Self.inbox.path)) ?? []
        for name in names where name.hasSuffix(".done") {
            let id = String(name.dropLast(".done".count))
            if WatchRules.isSafeID(id) { sendAcknowledgement(id) }
        }
    }

    func sessionReachabilityDidChange(_ session: WCSession) { Task { await refreshStatus() } }
    func sessionWatchStateDidChange(_ session: WCSession) { Task { await refreshStatus() } }
    /// The watch's queue changed.
    func session(_ session: WCSession, didReceiveApplicationContext applicationContext: [String: Any]) {
        Task { await refreshStatus() }
    }

    /// The watch stopped recording: which chunks make it up, how long it was and where its markers are.
    /// Sent by `transferUserInfo`, so it arrives (and wakes the app) even when the phone was out of reach.
    func session(_ session: WCSession, didReceiveUserInfo userInfo: [String: Any] = [:]) {
        guard userInfo[WatchPhoneWire.kind] as? String == WatchPhoneWire.kindRecordingFinished,
              let id = userInfo[WatchPhoneWire.id] as? String, WatchRules.isSafeID(id)
        else { return }
        if FileManager.default.fileExists(atPath: Self.doneURL(id).path) {
            sendAcknowledgement(id)
            return
        }
        if FileManager.default.fileExists(atPath: Self.audioURL(id).path) { return }  // joined, awaiting import
        try? FileManager.default.createDirectory(at: Self.chunksURL(id), withIntermediateDirectories: true)
        do { try mergeMeta(id, userInfo) } catch { return }
        assembleIfComplete(id)
    }

    /// Watch -> phone messages: a consent card request or cancel, and "open this session".
    func session(_ session: WCSession, didReceiveMessage message: [String: Any]) {
        switch message[WatchPhoneWire.kind] as? String {
        case WatchPhoneWire.kindConsentRequest:
            guard let id = message[WatchPhoneWire.requestId] as? String, WatchRules.isSafeID(id) else { return }
            Task { if let handler = onConsentRequested { await handler(id) } }
        case WatchPhoneWire.kindConsentCancel:
            guard let id = message[WatchPhoneWire.requestId] as? String, WatchRules.isSafeID(id) else { return }
            Task { if let handler = onConsentCancelled { await handler(id) } }
        case WatchPhoneWire.kindOpenSession:
            if let id = message[WatchPhoneWire.meetingId] as? String {
                Task { if let handler = onOpenSession { await handler(id) } }
            }
        default:
            break
        }
    }

    func sessionDidBecomeInactive(_ session: WCSession) {}
    func sessionDidDeactivate(_ session: WCSession) { session.activate() }

    /// Runs on a background queue. The file at `file.fileURL` is deleted by the system as soon as
    /// this returns, so it is moved before anything else happens.
    func session(_ session: WCSession, didReceive file: WCSessionFile) {
        let meta = file.metadata ?? [:]
        guard let id = meta[WatchPhoneWire.id] as? String, WatchRules.isSafeID(id),
              let index = meta[WatchPhoneWire.chunkIndex] as? Int, WatchRules.isValidChunkIndex(index)
        else { return }
        let fm = FileManager.default

        if fm.fileExists(atPath: Self.doneURL(id).path) {
            // Already imported; the watch evidently missed the acknowledgement.
            sendAcknowledgement(id)
            return
        }
        if fm.fileExists(atPath: Self.audioURL(id).path) { return }  // joined, awaiting import

        // A repeat chunk while the others are being joined: the joined file is built from what is
        // already here, and replacing a chunk under the export would corrupt it.
        lock.lock()
        let joining = assembling.contains(id)
        lock.unlock()
        if joining { return }

        do {
            try fm.createDirectory(at: Self.chunksURL(id), withIntermediateDirectories: true)
            // The metadata first: the recording's start and consent come with its chunks.
            try mergeMeta(id, meta)
            let destination = Self.chunksURL(id).appendingPathComponent(
                WatchRules.chunkFileName(index: index, pathExtension: file.fileURL.pathExtension))
            if fm.fileExists(atPath: destination.path) { try fm.removeItem(at: destination) }
            try fm.moveItem(at: file.fileURL, to: destination)
        } catch {
            return
        }
        assembleIfComplete(id)
    }
}

/// Lets the core call back into Swift to acknowledge: it does so only once the session, its markers
/// and its consent record are stored. Throwing leaves the recording in the inbox.
private final class WatchAcknowledgerBridge: WatchAcknowledger, @unchecked Sendable {
    private let connection: WatchConnection
    init(connection: WatchConnection) { self.connection = connection }

    func acknowledge(watchId: String) throws {
        try connection.acknowledge(watchId)
    }
}
