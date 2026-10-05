import BackgroundTasks
import Foundation
import Security
import UIKit
import UserNotifications

/// The locked-phone case: a cloud job finishes while the app is suspended and no push arrives (no
/// APNs key on the service, no paid-team capability, Low Power Mode...). The core hands over (through `CloudUploader.configurePoll`) what the
/// poll needs; a `BGAppRefreshTask` asks `GET /v1/jobs/{id}` for each pending job and posts ONE local
/// notification, "Your meeting is ready", with no meeting text, per finished job.
///
/// HONESTLY: iOS decides if and when a refresh task runs (a few times a day at best; not with Low
/// Power Mode, Background App Refresh off, or after a force quit). We ask for the earliest start
/// 15 minutes out. A push is the prompt path; this narrows the gap when there is none. UNVERIFIED
/// on a device.
///
/// Storage: the session token is in the Keychain (`kSecAttrAccessibleAfterFirstUnlock`, so the
/// task can read it while the phone is locked after the first unlock), never in UserDefaults. The
/// base URL, the client header, the pending job ids and the already-notified ids are not secret and
/// live in UserDefaults.
enum CloudBackgroundPoll {
    static let taskIdentifier = "skjald.vaerksted.ai.native.cloudpoll"  // also in Resources/Info.plist BGTaskSchedulerPermittedIdentifiers
    private static let service = "skjald.vaerksted.ai.native.cloud"
    private static let account = "session-token"
    private static let baseKey = "skjald.native.cloud.poll.baseUrl"
    private static let clientKey = "skjald.native.cloud.poll.client"
    private static let jobsKey = "skjald.native.cloud.poll.jobs"
    private static let notifiedKey = "skjald.native.cloud.poll.notified"
    private static let interval: TimeInterval = 15 * 60

    private static var registered = false
    private static let lock = NSLock()

    // MARK: Keychain

    static func saveToken(_ token: String) {
        let base: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account]
        SecItemDelete(base as CFDictionary)
        guard !token.isEmpty else { return }
        var add = base
        add[kSecValueData as String] = Data(token.utf8)
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        let status = SecItemAdd(add as CFDictionary, nil)
        if status != errSecSuccess { NSLog("[skjald-cloud-poll] keychain save failed: \(status)") }
    }

    static func loadToken() -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account,
            kSecReturnData as String: true, kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var out: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess, let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    // MARK: Configuration

    /// Replaces what the background task works from. An empty token or no pending ids switches the
    /// task off (and an empty token forgets the account's secrets, e.g. after sign-out).
    static func configure(baseURL: String, token: String, jobIds: [String], clientHeader: String) {
        let d = UserDefaults.standard
        lock.lock()
        saveToken(token)
        d.set(baseURL, forKey: baseKey)
        d.set(clientHeader, forKey: clientKey)
        d.set(jobIds, forKey: jobsKey)
        if token.isEmpty { d.removeObject(forKey: notifiedKey) }
        lock.unlock()
        scheduleNext()
    }

    static func markNotified(_ jobId: String) {
        lock.lock()
        defer { lock.unlock() }
        var set = UserDefaults.standard.stringArray(forKey: notifiedKey) ?? []
        if !set.contains(jobId) { set.append(jobId) }
        UserDefaults.standard.set(Array(set.suffix(200)), forKey: notifiedKey)
    }

    private static func notified() -> Set<String> {
        lock.lock()
        defer { lock.unlock() }
        return Set(UserDefaults.standard.stringArray(forKey: notifiedKey) ?? [])
    }

    private static func hasWork() -> Bool {
        let d = UserDefaults.standard
        guard loadToken() != nil, d.string(forKey: baseKey) != nil else { return false }
        return !CloudJobPollLogic.idsToPoll(pending: d.stringArray(forKey: jobsKey) ?? [], notified: notified()).isEmpty
    }

    // MARK: Scheduling

    /// Before the app finishes launching (`App.init`): BGTaskScheduler requires it.
    static func register() {
        lock.lock()
        if registered { lock.unlock(); return }
        registered = true
        lock.unlock()
        let ok = BGTaskScheduler.shared.register(forTaskWithIdentifier: taskIdentifier, using: nil) { task in
            guard let task = task as? BGAppRefreshTask else { task.setTaskCompleted(success: false); return }
            handle(task)
        }
        if !ok { NSLog("[skjald-cloud-poll] BGTaskScheduler.register refused \(taskIdentifier)") }
        NotificationCenter.default.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil) { _ in scheduleNext() }
    }

    static func scheduleNext() {
        guard hasWork() else {
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: taskIdentifier)
            return
        }
        let request = BGAppRefreshTaskRequest(identifier: taskIdentifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow: interval)
        do { try BGTaskScheduler.shared.submit(request) } catch {
            // Expected on the Simulator, with Background App Refresh off, or too many pending requests.
            NSLog("[skjald-cloud-poll] could not schedule: \(error)")
        }
    }

    private static func handle(_ task: BGAppRefreshTask) {
        scheduleNext()  // chain first so an expiry does not end the series
        let session = URLSession(configuration: .ephemeral)
        task.expirationHandler = { session.invalidateAndCancel() }
        DispatchQueue.global(qos: .utility).async {
            pollOnce(session: session)
            session.finishTasksAndInvalidate()
            task.setTaskCompleted(success: true)
        }
    }

    // MARK: Poll

    /// Asks the service about each pending job (blocking; call off the main thread), notifies for
    /// done ones once, and drops finished or vanished ids from the pending list.
    static func pollOnce(session: URLSession) {
        let d = UserDefaults.standard
        guard let token = loadToken(), let base = d.string(forKey: baseKey) else { return }
        let client = d.string(forKey: clientKey) ?? ""
        var pending = d.stringArray(forKey: jobsKey) ?? []
        var changed = false
        for id in CloudJobPollLogic.idsToPoll(pending: pending, notified: notified()) {
            guard let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed),
                let url = URL(string: base.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + "/v1/jobs/" + encoded)
            else { continue }
            var request = URLRequest(url: url, timeoutInterval: 20)
            request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            if !client.isEmpty { request.setValue(client, forHTTPHeaderField: "X-Skjald-Client") }
            let sem = DispatchSemaphore(value: 0)
            var status = 0
            var body: Data?
            session.dataTask(with: request) { data, response, _ in
                status = (response as? HTTPURLResponse)?.statusCode ?? 0
                body = data
                sem.signal()
            }.resume()
            sem.wait()
            switch CloudJobPollLogic.jobState(httpStatus: status, body: body) {
            case .done:
                notifyReady(jobId: id)
                markNotified(id)
                pending.removeAll { $0 == id }
                changed = true
            case .gone:
                pending.removeAll { $0 == id }
                changed = true
            case .unauthorized:
                return  // signed out elsewhere: the app clears this on its next sign-in/out
            case .pending, .retryLater:
                break
            }
        }
        if changed { d.set(pending, forKey: jobsKey) }
    }

    /// ONE local notification, no meeting text.
    private static func notifyReady(jobId: String) {
        let content = UNMutableNotificationContent()
        content.title = "Your meeting is ready"
        content.sound = .default
        content.threadIdentifier = "skjald.cloud.ready"
        content.userInfo = ["jobId": jobId]
        // Same identifier per job: iOS replaces rather than stacks if it were ever posted twice.
        let request = UNNotificationRequest(identifier: "skjald.cloud.ready.\(jobId)", content: content, trigger: nil)
        let sem = DispatchSemaphore(value: 0)
        UNUserNotificationCenter.current().add(request) { error in
            if let error { NSLog("[skjald-cloud-poll] notification failed: \(error)") }
            sem.signal()
        }
        sem.wait()
    }
}
