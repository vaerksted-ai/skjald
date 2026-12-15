import Foundation

/// Whether this account may use what a Cloud plan opens: webhooks and integrations. On-device recording and write-ups never
/// ask. The rule is `PlanLogic.hasCloudPlan`; this reads the service's view of the account and the StoreKit plan.
enum CloudAccess {
    @MainActor
    static func hasPlan(core: SkjaldCore) async -> Bool {
        let status = await core.cloudStatus()
        let stored = await PlanModel.shared.currentPlan()
        return PlanLogic.hasCloudPlan(tierName: status.tierName, storePlan: stored, tokenKind: status.tokenKind)
    }
}
