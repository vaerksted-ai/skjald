import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

// MARK: Poll rules

func body(_ json: String) -> Data { Data(json.utf8) }
check(CloudJobPollLogic.jobState(httpStatus: 200, body: body(#"{"status":"done"}"#)) == .done, "done")
check(CloudJobPollLogic.jobState(httpStatus: 200, body: body(#"{"status":"running"}"#)) == .pending, "running")
check(CloudJobPollLogic.jobState(httpStatus: 200, body: body(#"{"status":"failed"}"#)) == .gone, "failed is gone")
check(CloudJobPollLogic.jobState(httpStatus: 200, body: body(#"{"status":"cancelled"}"#)) == .gone, "cancelled is gone")
check(CloudJobPollLogic.jobState(httpStatus: 200, body: body("not json")) == .retryLater, "garbled body")
check(CloudJobPollLogic.jobState(httpStatus: 200, body: nil) == .retryLater, "no body")
check(CloudJobPollLogic.jobState(httpStatus: 401, body: nil) == .unauthorized, "401")
check(CloudJobPollLogic.jobState(httpStatus: 403, body: nil) == .unauthorized, "403")
check(CloudJobPollLogic.jobState(httpStatus: 404, body: nil) == .gone, "404")
check(CloudJobPollLogic.jobState(httpStatus: 410, body: nil) == .gone, "410")
check(CloudJobPollLogic.jobState(httpStatus: 503, body: nil) == .retryLater, "503")
check(CloudJobPollLogic.idsToPoll(pending: ["a", "b", "a", "c"], notified: ["b"]) == ["a", "c"], "dedupe and skip notified")

// MARK: Upload rules

var entry = CloudUploadEntry(key: "k", audioPath: "/a.m4a", bodyPath: "/b")
check(CloudUploadRules.outcome(of: nil) == .lost, "nothing says it arrived")
check(CloudUploadRules.outcome(of: entry) == .stillUploading, "uploading")
entry.state = .finished; entry.httpStatus = 202; entry.responseBody = #"{"jobId":"j1"}"#
check(CloudUploadRules.outcome(of: entry) == .finished(status: 202, body: #"{"jobId":"j1"}"#), "finished keeps status and body")
entry.httpStatus = nil
check(CloudUploadRules.outcome(of: entry) == .failed(message: CloudUploadRules.failed), "finished with no status is a failure")
entry.state = .failed; entry.error = "offline"
check(CloudUploadRules.outcome(of: entry) == .failed(message: "offline"), "failed keeps its sentence")
entry.error = nil
check(CloudUploadRules.outcome(of: entry) == .failed(message: CloudUploadRules.failed), "failed without a sentence")

let live = CloudUploadEntry(key: "k", audioPath: "/a.m4a", bodyPath: "/b")
var dead = live; dead.state = .failed
var done = live; done.state = .finished
check(CloudUploadRules.attaches(existing: live, audioPath: "/a.m4a"), "a live upload is attached to")
check(CloudUploadRules.attaches(existing: done, audioPath: "/a.m4a"), "a finished one is read, not restarted")
check(!CloudUploadRules.attaches(existing: dead, audioPath: "/a.m4a"), "a failed one starts again")
check(!CloudUploadRules.attaches(existing: live, audioPath: "/other.m4a"), "another recording starts again")
check(!CloudUploadRules.attaches(existing: nil, audioPath: "/a.m4a"), "no entry")

let cancelled = CloudUploadRules.failure(code: NSURLErrorCancelled, localized: "cancelled")
check(cancelled.retryable && cancelled.message == CloudUploadRules.interrupted, "iOS cancelling is retryable")
let offline = CloudUploadRules.failure(code: NSURLErrorNotConnectedToInternet, localized: "The Internet connection appears to be offline.")
check(!offline.retryable && offline.message.contains("offline"), "other errors carry their own sentence")
check(CloudUploadRules.failure(code: nil, localized: nil).message == CloudUploadRules.failed, "no detail")

let encoded = try JSONEncoder().encode(["k": live])
check((try JSONDecoder().decode([String: CloudUploadEntry].self, from: encoded))["k"] == live, "state.json round trip")

// MARK: Multipart body: the bytes the service parses (contract-v2: metadata first, then audio, Content-Length)

let work = FileManager.default.temporaryDirectory.appendingPathComponent("skjald-upload-test-\(UUID().uuidString)")
try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
defer { try? FileManager.default.removeItem(at: work) }
var audio = Data((0..<(3 * 1024 * 1024 + 517)).map { _ in UInt8.random(in: 0...255) })   // spans several 1 MiB reads
audio.append(Data("\r\n--b\r\n".utf8))                                                     // boundary-ish bytes inside
let audioURL = work.appendingPathComponent("audio.m4a"), bodyURL = work.appendingPathComponent("body")
try audio.write(to: audioURL)
let meta = #"{"language":"auto","vocabulary":["Skjald","Æblegrød"],"markersMs":[1000,2000],"source":"iphone"}"#
let boundary = "skjald-test-boundary"
let length = try CloudMultipartBody.build(boundary: boundary, metadataJSON: meta, audioURL: audioURL, bodyURL: bodyURL)

var expected = Data()
expected.append(Data("--\(boundary)\r\nContent-Disposition: form-data; name=\"metadata\"\r\nContent-Type: application/json\r\n\r\n\(meta)\r\n".utf8))
expected.append(Data("--\(boundary)\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"audio\"\r\nContent-Type: application/octet-stream\r\n\r\n".utf8))
expected.append(audio)
expected.append(Data("\r\n--\(boundary)--\r\n".utf8))
let actual = try Data(contentsOf: bodyURL)
check(actual == expected, "body bytes")
check(length == UInt64(expected.count), "Content-Length")
check(CloudMultipartBody.makeBoundary().hasPrefix("skjald-"), "boundary")

do {
    _ = try CloudMultipartBody.build(boundary: boundary, metadataJSON: meta, audioURL: work.appendingPathComponent("missing"), bodyURL: bodyURL)
    check(false, "a missing recording must throw")
} catch let error as CloudMultipartBody.BuildError {
    check(error.description.hasPrefix("Could not read the recording"), "missing recording is named")
}

if failures == 0 { print("cloud upload: all passed") }
exit(failures == 0 ? 0 : 1)
