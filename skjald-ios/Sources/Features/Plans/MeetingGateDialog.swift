import SwiftUI

/// The dialog the meeting gate shows when a take is started with no meeting left (paywall_free_over after the free meetings,
/// paywall_month_over after the entry plan's month), in `PlanCopy`'s words. Never shown during a recording: the gate only
/// speaks before a take starts. "View plans" (or "Upgrade to Personal") opens the plan sheet; "Not now" just closes it.
///
/// `gate` is the closed gate that was found, or nil. `onViewPlans` runs first when that button is tapped; `onDismiss` runs
/// whenever the dialog closes, whichever button closed it, so a screen that leaves on "Not now" leaves on both.
private struct MeetingGateDialog: ViewModifier {
    let gate: MeetingGate?
    let onViewPlans: (MeetingGate.Reason) -> Void
    let onDismiss: () -> Void

    private var block: (reason: MeetingGate.Reason, resets: Date?)? {
        guard case .blocked(let reason, let resets)? = gate else { return nil }
        return (reason, resets)
    }

    func body(content: Content) -> some View {
        let reason = block?.reason ?? .freeUsed
        content.alert(
            PlanCopy.paywallTitle(reason),
            isPresented: Binding(get: { block != nil }, set: { shown in if !shown { onDismiss() } }),
            actions: {
                Button(PlanCopy.paywallAction(reason)) { onViewPlans(reason) }
                Button(PlanCopy.notNow(), role: .cancel) {}
            },
            message: { Text(PlanCopy.paywallBody(reason, resets: block?.resets)) }
        )
    }
}

extension View {
    func meetingGateDialog(gate: MeetingGate?, onViewPlans: @escaping (MeetingGate.Reason) -> Void, onDismiss: @escaping () -> Void) -> some View {
        modifier(MeetingGateDialog(gate: gate, onViewPlans: onViewPlans, onDismiss: onDismiss))
    }
}
