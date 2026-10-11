import AVFoundation
import Foundation
import UserNotifications

/// The system permissions first run and Home ask for, each only after Skjald has explained why. First run
/// asks for the microphone and nothing else; reminders are asked right after a calendar connects
/// (`ConnectCalendarSheet`), and the calendar from Home's "Connect calendar" card.
enum OnboardingPermissions {
    // MARK: Microphone

    /// What the system says right now, without asking.
    static func microphoneStatus() -> FirstRun.MicrophoneStatus {
        if #available(iOS 17.0, *) {
            switch AVAudioApplication.shared.recordPermission {
            case .granted: return .authorized
            case .denied: return .denied
            default: return .notDetermined
            }
        } else {
            switch AVAudioSession.sharedInstance().recordPermission {
            case .granted: return .authorized
            case .denied: return .denied
            default: return .notDetermined
            }
        }
    }

    /// Asks (the system prompt appears only the first time; afterwards this answers at once with
    /// the stored choice, which is what "Check again" relies on).
    static func requestMicrophone() async -> Bool {
        if #available(iOS 17.0, *) {
            return await AVAudioApplication.requestRecordPermission()
        } else {
            return await withCheckedContinuation { continuation in
                AVAudioSession.sharedInstance().requestRecordPermission { granted in
                    continuation.resume(returning: granted)
                }
            }
        }
    }

    // MARK: Notifications

    /// Raises the system prompt for reminders (asked after a calendar connects). The answer is not needed:
    /// a refusal just means there are no reminders, and recording still works.
    @discardableResult
    static func requestNotifications() async -> Bool {
        do {
            return try await UNUserNotificationCenter.current()
                .requestAuthorization(options: [.alert, .sound, .badge])
        } catch {
            return false
        }
    }
}
