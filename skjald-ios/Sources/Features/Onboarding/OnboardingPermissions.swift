import AVFoundation
import EventKit
import Foundation
import UserNotifications

/// The three system permissions first run asks for, each only after Skjald has explained why
/// (README: "Skjald explains first, then the system dialog"). Native counterparts of the web's
/// `trigger_microphone_permission`, `start_notification_system` and `eventkit_request_access`.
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

    /// Raises the system prompt for reminders. The answer is not needed here: a refusal just means
    /// there are no reminders, and recording still works.
    @discardableResult
    static func requestNotifications() async -> Bool {
        do {
            return try await UNUserNotificationCenter.current()
                .requestAuthorization(options: [.alert, .sound, .badge])
        } catch {
            return false
        }
    }

    // MARK: Calendar (the device's own calendars)

    enum CalendarState: Equatable {
        case authorized, denied, restricted, writeOnly, notDetermined
    }

    static func calendarState() -> CalendarState {
        switch EKEventStore.authorizationStatus(for: .event) {
        case .notDetermined: return .notDetermined
        case .restricted: return .restricted
        case .denied: return .denied
        case .authorized: return .authorized
        default:
            if #available(iOS 17.0, *) {
                if EKEventStore.authorizationStatus(for: .event) == .fullAccess { return .authorized }
                if EKEventStore.authorizationStatus(for: .event) == .writeOnly { return .writeOnly }
            }
            return .denied
        }
    }

    /// One system prompt for full read access to events, then the resulting state.
    static func requestCalendar() async -> CalendarState {
        let store = EKEventStore()
        do {
            if #available(iOS 17.0, *) {
                _ = try await store.requestFullAccessToEvents()
            } else {
                _ = try await store.requestAccess(to: .event)
            }
        } catch {
            // The state below carries the answer.
        }
        return calendarState()
    }

    /// `appleCalendarProblem` in frontend/src/services/appleCalendarService.ts, for the phone and iPad.
    static func calendarProblem(_ state: CalendarState, device: FirstRun.OnboardingDevice) -> String? {
        let place = "Settings \u{203A} Skjald \u{203A} Calendars"
        switch state {
        case .denied: return "Calendar access is off. Turn it on in \(place)."
        case .restricted: return "Calendar access is restricted on this \(device.word)."
        case .writeOnly: return "Skjald can add events but not read them. Allow full access in \(place)."
        default: return nil
        }
    }
}
