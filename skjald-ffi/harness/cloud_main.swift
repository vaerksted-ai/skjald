import Foundation

// Exercises Skjald Cloud from Swift against the Rust core, a temporary database and a stand-in service
// (skjald-ffi/harness/cloud_mock_server.py). Driven by scripts/test-swift-cloud.sh; not part of any app.
// Prints "ok <name>" per check and exits 1 on the first failure.
//
// What it proves: the account calls, Process on, a cloud import end to end (upload, transcript, outcome,
// events) once through the in-process uploader and once through a Swift CloudUploader (the seam the iPhone's
// background URLSession will use), and that the request carried the app version Swift set.
let dbPath = CommandLine.arguments[1]
let base = CommandLine.arguments[2]
let wavPath = CommandLine.arguments[3]

func check(_ name: String, _ condition: Bool) {
    if condition { print("ok \(name)") } else { print("FAIL \(name)"); exit(1) }
}

final class Recorder: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var names: [String] = []
    func onEvent(name: String, payloadJson: String) { lock.lock(); names.append(name); lock.unlock() }
    var seen: [String] { lock.lock(); defer { lock.unlock() }; return names }
}

/// What the iPhone's background URLSession will be: it reports the service's answer.
final class SwiftUploader: CloudUploader, @unchecked Sendable {
    private let lock = NSLock()
    private(set) var uploads: [(key: String, base: String, client: String, hasMetadata: Bool)] = []
    func upload(key: String, baseUrl: String, token: String, clientHeader: String, audioPath: String, requestJson: String) async throws -> CloudUploadAnswer {
        record(key, baseUrl, clientHeader, requestJson.contains("\"language\""))
        return CloudUploadAnswer(status: 202, body: "{\"jobId\":\"job-swift\"}")
    }
    private func record(_ key: String, _ base: String, _ client: String, _ hasMetadata: Bool) {
        lock.lock(); uploads.append((key, base, client, hasMetadata)); lock.unlock()
    }
    var count: Int { lock.lock(); defer { lock.unlock() }; return uploads.count }
    func cancel(key: String) {}
    func adopt(key: String) async -> CloudAdoption { .lost }
    func configurePoll(baseUrl: String, sessionToken: String, jobIds: [String]) {}
}

func seen() throws -> [[String: Any]] {
    let data = try Data(contentsOf: URL(string: base + "/__seen")!)
    return (try JSONSerialization.jsonObject(with: data) as? [[String: Any]]) ?? []
}

do {
    let core = try await openCore(dbPath: dbPath)
    let recorder = Recorder()
    core.setEventListener(listener: recorder)
    cloudSetClientVersion(version: "9.9.9")

    // Signed out, nothing connected.
    var status = await core.cloudStatus()
    check("starts signed out", !status.signedIn && status.tokenKind == nil)
    var on = await core.cloudProcessOn()
    check("process on is device and cloud is not available", on.chosen == "device" && on.effective == "device" && !on.available)
    do { _ = try await core.cloudSetProcessOn(mode: "cloud"); check("cloud is refused without a connection", false) } catch { check("cloud is refused without a connection", true) }
    do { _ = try await core.cloudSetProcessOn(mode: "ask"); check("ask each time is refused without a connection", false) } catch { check("ask each time is refused without a connection", true) }
    do { _ = try await core.cloudSetProcessOn(mode: "nonsense"); check("an unknown mode is refused", false) } catch { check("an unknown mode is refused", true) }
    on = try await core.cloudSetProcessOn(mode: "cloud_only")
    check("cloud only can be chosen before signing in, and waits on the device", on.chosen == "cloud_only" && on.effective == "device" && !on.available)
    _ = try await core.cloudSetProcessOn(mode: "device")
    do { _ = try await core.cloudConnect(url: "http://example.com", token: "k"); check("a plain http address is refused", false) } catch { check("a plain http address is refused", true) }
    check("no cloud take is armed while not connected", await core.cloudArmRecording() == false)

    // A pasted beta key.
    status = try await core.cloudConnect(url: base, token: "beta-key")
    check("a beta key connects", status.signedIn && status.tokenKind == "static" && status.serviceUrl == base)
    on = try await core.cloudSetProcessOn(mode: "cloud")
    check("cloud can be chosen once connected", on.chosen == "cloud" && on.effective == "cloud" && on.available)
    check("the next take is a cloud take", await core.cloudArmRecording() == true)
    check("the estimate grows with the audio", cloudEstimateSeconds(audioSeconds: 600) > cloudEstimateSeconds(audioSeconds: 60))
    check("the events a job emits are named", cloudEventNames().contains("outcome-written"))

    // A cloud import through the in-process uploader.
    let first = try await core.importStart(request: ImportStart(sourcePath: wavPath, title: "In process", language: nil, model: nil, provider: nil, tag: nil, date: nil))
    check("the import stored the cloud's lines", first.segmentsCount == 2)
    var session = try await core.session(meetingId: first.meetingId)
    check("the lines are stored", session.lines.count == 2 && session.lines[0].text.hasPrefix("Vi aftaler"))
    check("the outcome is stored", session.outcome.status == "completed" && session.outcome.summary.contains("launch plan"))
    check("the actions keep their owner", session.outcome.actions.first?.owner == "Anna")
    check("the title came from the outcome or the import", !session.title.isEmpty)
    check("outcome-written was emitted", recorder.seen.contains("outcome-written"))
    check("a meeting the cloud wrote is counted this month", await core.cloudMeetingsThisMonth() == 1)
    check("a meeting has no answer until asked", await core.cloudMeetingChoice(meetingId: first.meetingId) == nil)
    try await core.cloudSetMeetingChoice(meetingId: first.meetingId, cloud: true)
    check("the answer is stored on the meeting", await core.cloudMeetingChoice(meetingId: first.meetingId) == true)
    on = try await core.cloudSetProcessOn(mode: "ask")
    check("ask each time can be chosen once connected and is the phone for an unanswered meeting", on.chosen == "ask" && on.effective == "device" && on.available)
    check("ask each time arms no cloud take", await core.cloudArmRecording() == false)
    on = try await core.cloudSetProcessOn(mode: "cloud")

    // The request carried the app version, the token and the metadata part.
    var log = try seen()
    let post = log.first { ($0["method"] as? String) == "POST" && ($0["path"] as? String) == "/v1/jobs" }
    check("the upload was a multipart POST with metadata", (post?["metadata"] as? Bool) == true)
    check("the upload carried the version Swift set", ((post?["client"] as? String) ?? "").hasSuffix("/9.9.9"))
    check("the upload carried the key", (post?["auth"] as? String) == "Bearer beta-key")
    check("the service's copy was deleted", log.contains { ($0["method"] as? String) == "DELETE" })

    // The same through a Swift uploader (the iPhone's background URLSession).
    let uploader = SwiftUploader()
    cloudSetUploader(uploader: uploader)
    let second = try await core.importStart(request: ImportStart(sourcePath: wavPath, title: "Through Swift", language: nil, model: nil, provider: nil, tag: nil, date: nil))
    check("the import through Swift stored its lines", second.segmentsCount == 2)
    check("Swift's uploader was used once", uploader.count == 1)
    check("Swift was given the metadata and the version header", uploader.uploads[0].hasMetadata && uploader.uploads[0].client.hasSuffix("/9.9.9") && uploader.uploads[0].base == base)
    log = try seen()
    check("no second POST reached the service", log.filter { ($0["method"] as? String) == "POST" }.count == 1)
    check("the job Swift reported was asked about", log.contains { ($0["path"] as? String) == "/v1/jobs/job-swift" })
    session = try await core.session(meetingId: second.meetingId)
    check("its outcome is stored", session.outcome.status == "completed")
    cloudSetUploader(uploader: nil)

    // The Processing screen's view of a finished cloud meeting.
    let progress = await core.cloudPollJob(meetingId: second.meetingId)
    check("nothing runs or waits any more", !progress.running && !progress.sent)
    let info = try await core.processingInfo(meetingId: second.meetingId)
    check("processing info says it was not deferred", !info.deferred)

    // Leaving: the connection goes, Cloud resolves to Device again.
    try await core.cloudDisconnect()
    status = await core.cloudStatus()
    on = await core.cloudProcessOn()
    check("disconnecting signs out", !status.signedIn)
    check("cloud resolves to device again", on.effective == "device" && !on.available)
    // Cloud stays chosen and this harness has no speech engine: the take is recorded only and waits (cloud::waiting).
    check("with no engine a cloud choice still records only", await core.cloudArmRecording() == true)
    let resume = await core.cloudResumePending()
    check("nothing is pending", resume.pending == 0)
    print("DONE")
} catch {
    print("FAIL \(error)")
    exit(1)
}
