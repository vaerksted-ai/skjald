import Foundation

/// The product values the Skjald Cloud screens depend on, in one place so they are easy to change
/// (design handoff DECISIONS.md, "Product to confirm"). Every number here is a placeholder from the mocks
/// until product confirms it. No StoreKit and no UIKit: `scripts/test-plans.sh` compiles this file.
///
/// Prices are not here: they come from StoreKit (`displayPrice`), so the sheet never shows a price the store
/// would not charge.
enum PlanConfig {
    /// Hours of audio each Cloud plan includes per month. The service counts words (`CloudAccountStatus.usageLimitWords`);
    /// the hours are shown to people and derived from the words with [`wordsPerAudioMinute`]: Cloud 39 is 54 000 words
    /// (6 h) and Cloud 79 is 126 000 words (14 h) at 150 words a minute (the ladder Sebastian decided on 26 Dec 2026). The
    /// service has the same limits (migration 211 in cloud/).
    /// If the words per tier change in the service, change these with them.
    static let cloud39Hours = 6
    static let cloud79Hours = 14

    /// Cloud Unlimited's fair-use line, in hours a month: 540 000 words at 150 words a minute (migration 210 in cloud/). It is in
    /// the terms and enforced by the service, and shown nowhere in the app: the plan reads as unlimited. Past it processing falls
    /// back to the device, as it does at any plan's cap (Sebastian, 17 Dec 2026; raised from 30 hours the same day).
    static let cloudUnlimitedFairUseHours = 60

    /// Whether the plan sheet sells Cloud 39 and Cloud 79. **Off** for 1.1, as the CTO set it on 27 Dec 2026: Apple products
    /// 3005 to 3008 have no metadata in App Store Connect, so no plan can be bought or reviewed. Off shows the closed sheet and
    /// hides "See plans". Switch on only once the products read Ready to Submit. On-device use stays free with no meeting limit
    /// (Sebastian, 10 Dec 2026); what the plans add is Cloud processing, webhooks and integrations.
    static let sheetSellsPlans = false

    /// Whether first run offers the "Skjald Cloud only" card and the Cloud lines that go with it. **Off**, as the CTO set it
    /// on 10 Dec 2026: first run offers only "On this phone". Selling the plans on the sheet does not turn this on.
    static let cloudPlansForSale = false

    /// Whether Home offers the 3 hour Cloud trial on a phone with little memory (`PlanLogic.offersTrialCard`). The trial itself
    /// is the service's (`trial` tier, 27,000 words, once per Sign in with Apple account) and is off there until `TRIAL_WORDS`
    /// is set empty, so ship a build with this on only once that is done. Off: no card. **Off** for 1.1, as the CTO set it on
    /// 27 Dec 2026: the Cloud card stays hidden until Cloud plans are for sale (like `cloudPlansForSale`).
    static let trialCardOn = false

    /// The trial's length as the card says it, in hours (27,000 words at `wordsPerAudioMinute`).
    static let trialHours = 3

    /// How many words one minute of audio counts as, the same number the service uses for its tiers
    /// (`WORDS_PER_AUDIO_MINUTE` in cloud/). Hours left are the words left divided by this and by 60.
    // TODO(product): confirm 150 with the service owner; if the service changes it, change it here too.
    static let wordsPerAudioMinute = 150

    /// How long the server keeps a Cloud result, as the sheet and the offer card say it. The app deletes the
    /// result as soon as it has stored it; this is the server's own expiry (`RESULT_TTL_HOURS` in cloud/).
    // TODO(product): 24 h in the mocks (3a, 3b).
    static let retentionHours = 24

    /// "Ask each time" offers Cloud for a meeting longer than this many minutes (`cloud.suggest.minMinutes`).
    // TODO(product): 45 min in the mocks (3a).
    static let suggestMinMinutes = 45

    /// "Ask each time" also offers Cloud on a phone with less memory than this, in MiB: the 4B Writer is what
    /// `recommend_ios_summary_model` picks from 7 GiB up, so below it the Writer is a smaller, slower one.
    // TODO(product): "4B Writer needs 8 GB" per the mock; the core's own threshold is 7 GiB reported.
    static let suggestBelowRamMib: UInt64 = 7 * 1024

    /// The top-up: a consumable In-App Purchase of a pack of extra Cloud hours (App Store Connect product id, as in
    /// `Skjald.storekit`; the service names it in `APPLE_TOPUP_PRODUCT_ID`, and the pack is `APPLE_TOPUP_HOURS` there). The
    /// price is the store's own: 70 kr, the Danish price tier Sebastian picked on 26 Dec 2026, VAT included.
    static let topupProductID = "3008"
    static let topupHours = 10

    static func hours(for tier: SkjaldTier) -> Int {
        switch tier {
        case .cloud39: return cloud39Hours
        case .cloud79: return cloud79Hours
        case .cloudUnlimited: return cloudUnlimitedFairUseHours
        }
    }

    /// The App Store's page where a person cancels a subscription: the Cloud sheet's cancel line links to it, and the system's own
    /// sheet falls back to it.
    static let subscriptionsURL = "https://apps.apple.com/account/subscriptions"

    /// "24 h".
    static var retentionLabel: String { "\(retentionHours) h" }
    /// "24 hours".
    static var retentionWords: String { "\(retentionHours) hours" }
}
