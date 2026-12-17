import SwiftUI

/// The dialog the meeting gate shows when a take is started with no meeting left (paywall_free_over after the free meetings,
/// paywall_month_over after a paid plan's month), in `PlanCopy`'s words. Never shown during a recording: the gate only
/// speaks before a take starts. "View plans" (or "Upgrade to" the plan one step up) opens the plan sheet; "Not now" just closes
/// it. Cloud 59 has no plan above it, so its dialog says when the count resets and offers only "OK".
///
/// `gate` is the closed gate that was found, or nil. `onViewPlans` runs first when that button is tapped; `onDismiss` runs
/// whenever the dialog closes, whichever button closed it, so a screen that leaves on "Not now" leaves on both.
private struct MeetingGateDialog: ViewModifier {
    let gate: MeetingGate?
    let onViewPlans: (MeetingGate.Reason) -> Void
    let onDismiss: () -> Void

    private var block: (reason: MeetingGate.Reason, resets: Date?, tier: SkjaldTier?)? {
        guard case .blocked(let reason, let resets, let tier)? = gate else { return nil }
        return (reason, resets, tier)
    }

    func body(content: Content) -> some View {
        let reason = block?.reason ?? .freeUsed
        content.alert(
            PlanCopy.paywallTitle(reason, tier: block?.tier),
            isPresented: Binding(get: { block != nil }, set: { shown in if !shown { onDismiss() } }),
            actions: {
                if PlanCopy.offersUpgrade(reason, tier: block?.tier) {
                    Button(PlanCopy.paywallAction(reason, tier: block?.tier)) { onViewPlans(reason) }
                    Button(PlanCopy.notNow(), role: .cancel) {}
                } else {
                    Button(PlanCopy.paywallAction(reason, tier: block?.tier), role: .cancel) {}
                }
            },
            message: { Text(PlanCopy.paywallBody(reason, resets: block?.resets, tier: block?.tier)) }
        )
    }
}

extension View {
    func meetingGateDialog(gate: MeetingGate?, onViewPlans: @escaping (MeetingGate.Reason) -> Void, onDismiss: @escaping () -> Void) -> some View {
        modifier(MeetingGateDialog(gate: gate, onViewPlans: onViewPlans, onDismiss: onDismiss))
    }
}
