import Foundation

// The words and rules for a take that is waiting for Skjald Cloud (Foundation only, so scripts/test-cloud-waiting.sh
// checks them on the Mac). The core decides the reason (`skjald-core/src/cloud/waiting.rs`); this file says it.
//
// Honesty: every sentence says only that the recording is safe on this phone. None says the audio was or was not
// sent, because an upload that died halfway may have reached the service, and none says Cloud wrote anything.

/// Why a take waits, as the core reports it (`cloudWaitingMeetings`, `reason`).
enum CloudWaitReason: String, Equatable {
    case offline
    case noPlan = "no_plan"
    case quota
    case server
    case signIn = "sign_in"
    case unknown

    /// An unknown word is read as `unknown`: the take still waits and is still safe.
    init(word: String) { self = CloudWaitReason(rawValue: word) ?? .unknown }
}

enum CloudWaitCopy {
    /// The sentence every waiting screen carries.
    static let safe = "Your recording is safe on this phone."

    /// The Home row's state, drawn uppercase in the mono meta line.
    static func rowState(_ reason: CloudWaitReason) -> String {
        switch reason {
        case .offline: return "Waiting for connection"
        case .noPlan: return "Needs a Skjald Cloud plan"
        case .quota: return "Monthly hours used"
        case .server: return "Skjald Cloud had a problem, trying again"
        case .signIn: return "Sign in to Skjald Cloud"
        case .unknown: return "Waiting for Skjald Cloud"
        }
    }

    /// Pink when the person has something to do or Cloud is in trouble; dim while it simply waits for the network.
    static func needsAttention(_ reason: CloudWaitReason) -> Bool {
        switch reason {
        case .offline, .unknown: return false
        case .noPlan, .quota, .server, .signIn: return true
        }
    }

    /// Tapping the row opens the plan sheet (which is also where Sign in with Apple is) for these.
    static func opensPlanSheet(_ reason: CloudWaitReason) -> Bool {
        switch reason {
        case .noPlan, .signIn, .quota: return true
        case .offline, .server, .unknown: return false
        }
    }

    /// What VoiceOver says for the row's state.
    static func spoken(_ reason: CloudWaitReason) -> String { rowState(reason).lowercased() }

    /// "Download models to write it up on the phone (1.2 GB)"; without a known size, without the brackets.
    static func downloadAction(size: String?) -> String {
        let base = "Download models to write it up on the phone"
        guard let size, !size.isEmpty else { return base }
        return "\(base) (\(size))"
    }

    /// The Processing page for a waiting take. `unlimited`: the person holds Cloud Unlimited, whose page never counts hours.
    struct Page: Equatable {
        var eyebrow: String
        var title: String
        var message: String
        /// The label of the button that opens the plan sheet, when this reason has one.
        var planButton: String?
    }

    static func page(_ reason: CloudWaitReason, device: String, unlimited: Bool = false) -> Page {
        let safe = "Your recording is safe on this \(device)."
        switch reason {
        case .offline:
            return Page(eyebrow: "Waiting for Skjald Cloud", title: "Waiting for a connection.",
                        message: "\(safe) Skjald tries again by itself when the \(device) is online. Nothing is deleted.", planButton: nil)
        case .noPlan:
            return Page(eyebrow: "Waiting for Skjald Cloud", title: "Skjald Cloud needs a plan.",
                        message: "\(safe) It goes to Skjald Cloud once you have a plan. Nothing is deleted.", planButton: "See plans")
        case .quota where unlimited:
            // Cloud Unlimited reads as unlimited: no hours named, no bigger plan, no button to a plan.
            return Page(eyebrow: "Waiting for Skjald Cloud", title: "Skjald Cloud is paused for now.",
                        message: "\(safe) It goes to Skjald Cloud when it is back, or you can write it up on the \(device). Nothing is deleted.", planButton: nil)
        case .quota:
            return Page(eyebrow: "Waiting for Skjald Cloud", title: "This month's hours are used.",
                        message: "\(safe) It goes to Skjald Cloud when your hours start over, or sooner with a bigger plan. Nothing is deleted.",
                        planButton: "See plans")
        case .server:
            return Page(eyebrow: "Waiting for Skjald Cloud", title: "Skjald Cloud had a problem.",
                        message: "\(safe) Skjald is trying again by itself. Nothing is deleted.", planButton: nil)
        case .signIn:
            return Page(eyebrow: "Waiting for Skjald Cloud", title: "Sign in to use Skjald Cloud.",
                        message: "\(safe) It goes to Skjald Cloud once you are signed in with a plan. Nothing is deleted.", planButton: "Sign in")
        case .unknown:
            return Page(eyebrow: "Waiting for Skjald Cloud", title: "Waiting for Skjald Cloud.",
                        message: "\(safe) Skjald is trying again by itself. Nothing is deleted.", planButton: nil)
        }
    }

    /// What wakes the retry (the `trigger` words the core reads).
    enum Trigger: String {
        case launch, foreground, network, signedIn = "signed_in", planChanged = "plan_changed", manual
    }

    /// Whether the network coming back is worth a retry: only a move from "not satisfied" to "satisfied".
    static func networkRecovered(wasOnline: Bool?, isOnline: Bool) -> Bool { isOnline && wasOnline != true }
}
