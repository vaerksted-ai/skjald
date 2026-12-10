import Foundation

/// The product values the Skjald Cloud screens depend on, in one place so they are easy to change
/// (design handoff DECISIONS.md, "Product to confirm"). Every number here is a placeholder from the mocks
/// until product confirms it. No StoreKit and no UIKit: `scripts/test-plans.sh` compiles this file.
///
/// Prices are not here: they come from StoreKit (`displayPrice`), so the sheet never shows a price the store
/// would not charge.
enum PlanConfig {
    /// Hours of audio each tier includes per month. The service counts words (`CloudAccountStatus.usageLimitWords`);
    /// the hours are shown to people and derived from the words with [`wordsPerAudioMinute`].
    // Rounded down from what the service grants at 150 words a minute, so the sheet never promises more than
    // the tier covers: Standard (code name personal) 70 000 words (7.8 h), Business 170 000 words (18.9 h) (`tiers` in cloud/;
    // the CCO's final plan numbers, 20 Nov 2026). If the words per tier change in the service, change these with them.
    static let personalHours = 7
    static let businessHours = 18

    /// Whether the plan sheet sells the Minimum, Standard and Business plans below. **Off**: on-device use is free with no
    /// meeting limit (Sebastian, 10 Dec 2026), the new Cloud plans are not built yet, and the server refuses an Apple
    /// purchase of these products, so the sheet says Cloud is optional and in early access and offers nothing to buy.
    /// The Cloud plans task replaces the plans below and turns this back on.
    static let cloudPlansForSale = false

    // The old plan terms, kept only until the Cloud plans task replaces them (20 Nov 2026; the Cloud hours are still ASSUMED). The meeting caps below no longer limit anything on the phone.
    /// Meetings the entry plan covers in each monthly period (a period starts on the purchase date's day).
    static let entryMeetingsPerMonth = 7
    /// Hours of audio the entry plan includes in Skjald Cloud each month, inside its meetings. The service holds the
    /// ceiling in words (`tiers` in cloud/); shown like the other tiers, from the words per minute below.
    static let entryHours = 2
    /// Meetings Standard (49 kr, code name personal) and Business (119 kr) cover in each monthly period, counted like the entry
    /// plan's (CCO plan caps, 20 Nov 2026). Low on purpose: raising a cap later costs nothing.
    static let personalMeetingsPerMonth = 30
    static let businessMeetingsPerMonth = 100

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

    /// The meetings a paid tier covers in one monthly period.
    static func meetingsPerMonth(for tier: SkjaldTier) -> Int {
        switch tier {
        case .entry: return entryMeetingsPerMonth
        case .personal: return personalMeetingsPerMonth
        case .business: return businessMeetingsPerMonth
        }
    }

    static func hours(for tier: SkjaldTier) -> Int {
        switch tier {
        case .entry: return entryHours
        case .personal: return personalHours
        case .business: return businessHours
        }
    }

    /// "24 h".
    static var retentionLabel: String { "\(retentionHours) h" }
    /// "24 hours".
    static var retentionWords: String { "\(retentionHours) hours" }
}
