import Foundation

/// On-device use is free with no meeting limit (10 Dec 2026), so the free-meeting and monthly-cap strings below (paywall_free_over,
/// paywall_month_over, record_left_*) are not shown: `MeetingRules.gate()` never closes. The Cloud plans task replaces the plan
/// card strings and removes the rest.
///
/// Every word the paid plans' meeting caps and the free-meeting gate show, in one file, in English, Danish and Swedish. The
/// strings are Product Marketing's ("Skjald plan paywall copy"), word for word. Numbers, plan names and dates are never typed
/// into a sentence: {n} meetings left, {date} the next reset, {price} from StoreKit, {limit} meetings a month and {next_plan}
/// the plan one step up are filled in from `PlanConfig`, `SkjaldTier` and the ledger, so a change of terms is a config change
/// and no copy change. Singular and plural are separate strings; zero uses the plural. The language is the phone's (Danish,
/// Swedish, English for everything else). No StoreKit and no UIKit: `scripts/test-plans.sh` compiles this file.
enum PlanCopy {
    enum Language: String, CaseIterable, Equatable { case en, da, sv }

    /// The copy language for a list of preferred languages (`Locale.preferredLanguages`): the first one that is Danish,
    /// Swedish or English; English when none is.
    static func language(preferred: [String]) -> Language {
        for tag in preferred {
            let code = tag.lowercased().split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? ""
            if let known = Language(rawValue: code) { return known }
        }
        return .en
    }

    static var current: Language { language(preferred: Locale.preferredLanguages) }

    // MARK: The plan

    /// The plan's name, the same in all three languages like Standard and Business. Sebastian named it Minimum on 20 Nov 2026.
    static let entryName = "Minimum"

    /// plan_card_allowance: the card's short allowance line (under the price), uppercase: "7 MEETINGS / MONTH". The full card
    /// line is `cardLine`.
    static func meetingsLabel(_ count: Int, language: Language = current) -> String {
        fill(table[language]!.allowance, ["limit": "\(count)"])
    }

    /// plan_card_allowance_a11y: what VoiceOver reads for that line. It is the card line's wording ("7 meetings a month").
    static func meetingsSpoken(_ count: Int, language: Language = current) -> String {
        fill(table[language]!.cardLine, ["limit": "\(count)"])
    }

    /// plan_card_minimum, plan_card_standard and plan_card_business: "7 meetings a month", the tier's own number. It names the
    /// meetings only, because Cloud is off in the shipped build (the copy adds the Cloud hours when it is switched on).
    static func cardLine(for tier: SkjaldTier = .entry, language: Language = current) -> String {
        fill(table[language]!.cardLine, ["limit": "\(PlanConfig.meetingsPerMonth(for: tier))"])
    }

    /// The plan cards' price line: "{price}/month", with the store's own price.
    static func cardPrice(_ price: String, language: Language = current) -> String {
        fill(table[language]!.cardPrice, ["price": price])
    }

    // MARK: Meetings left (the record screen)

    /// record_left_free and record_left_paid. Nil for a plan with no meeting limit (and for a gate that is closed).
    static func meetingsLeftLine(_ gate: MeetingGate, language: Language = current, timeZone: TimeZone = .current) -> String? {
        guard case .open(let left?, let resets) = gate else { return nil }
        let strings = table[language]!
        if let resets {
            let template = left == 1 ? strings.leftPaidOne : strings.leftPaidMany
            return fill(template, ["n": "\(left)", "date": dateLabel(resets, language: language, timeZone: timeZone)])
        }
        return fill(left == 1 ? strings.leftFreeOne : strings.leftFreeMany, ["n": "\(left)"])
    }

    // MARK: The paywalls (shown when a take is started, never during one)

    /// paywall_free_over and paywall_month_over: the dialog's title.
    static func paywallTitle(_ reason: MeetingGate.Reason, language: Language = current) -> String {
        let strings = table[language]!
        return reason == .freeUsed ? strings.freeOverTitle : strings.monthOverTitle
    }

    /// The dialog's text. The month one says when the count resets, and counts the cap of the plan that is used up (`tier`;
    /// Minimum when none is given).
    static func paywallBody(_ reason: MeetingGate.Reason, resets: Date?, tier: SkjaldTier? = nil, language: Language = current, timeZone: TimeZone = .current) -> String {
        let strings = table[language]!
        guard reason == .periodUsed else { return strings.freeOverBody }
        let date = resets.map { dateLabel($0, language: language, timeZone: timeZone) } ?? ""
        return fill(strings.monthOverBody, ["limit": "\(PlanConfig.meetingsPerMonth(for: tier ?? .entry))", "date": date])
    }

    /// Whether the dialog has a button that leads to a plan: after the free meetings and after Minimum's or Standard's month it
    /// does. Business is the top, so its dialog shows only the reset date and "OK".
    static func offersUpgrade(_ reason: MeetingGate.Reason, tier: SkjaldTier?) -> Bool {
        reason == .freeUsed || (tier ?? .entry).next != nil
    }

    /// "View plans" after the free meetings, "Upgrade to Standard" (the plan one step up) after the month's meetings, "OK" for
    /// Business, which has nothing above it.
    static func paywallAction(_ reason: MeetingGate.Reason, tier: SkjaldTier? = nil, language: Language = current) -> String {
        let strings = table[language]!
        if reason == .freeUsed { return strings.viewPlans }
        guard let next = (tier ?? .entry).next else { return strings.ok }
        return fill(strings.upgrade, ["next_plan": next.name])
    }

    static func notNow(language: Language = current) -> String { table[language]!.notNow }

    // MARK: Cloud hours used up

    /// cloud_used_up: "This meeting is processed on your device. Cloud is back {date}." Not shown yet: the service has to
    /// say when the Cloud hours come back before the app can print the date.
    static func cloudUsedUp(resets: Date, language: Language = current, timeZone: TimeZone = .current) -> String {
        fill(table[language]!.cloudUsedUp, ["date": dateLabel(resets, language: language, timeZone: timeZone)])
    }

    // MARK: Dates

    /// {date}: the day and the month, in the person's own day: "14 Dec", "14. dec.", "14 dec.". The Danish lines say
    /// "igen den {date}", which reads right with this form.
    static func dateLabel(_ date: Date, language: Language = current, timeZone: TimeZone = .current) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let parts = calendar.dateComponents([.day, .month], from: date)
        let day = parts.day ?? 1, month = min(12, max(1, parts.month ?? 1)) - 1
        switch language {
        case .en:
            return "\(day) \(["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][month])"
        case .da:
            return "\(day). \(["jan.", "feb.", "mar.", "apr.", "maj", "jun.", "jul.", "aug.", "sep.", "okt.", "nov.", "dec."][month])"
        case .sv:
            return "\(day) \(["jan.", "feb.", "mars", "apr.", "maj", "juni", "juli", "aug.", "sep.", "okt.", "nov.", "dec."][month])"
        }
    }

    // MARK: The strings

    private struct Strings {
        var leftFreeOne, leftFreeMany: String
        var leftPaidOne, leftPaidMany: String
        var freeOverTitle, freeOverBody, viewPlans: String
        var monthOverTitle, monthOverBody, upgrade: String
        var notNow, ok: String
        var cloudUsedUp: String
        var cardLine, cardPrice, allowance: String
    }

    private static let table: [Language: Strings] = [
        .en: Strings(
            leftFreeOne: "{n} free meeting left", leftFreeMany: "{n} free meetings left",
            leftPaidOne: "{n} meeting left \u{B7} resets {date}", leftPaidMany: "{n} meetings left \u{B7} resets {date}",
            freeOverTitle: "You\u{2019}ve used your free meetings",
            freeOverBody: "A plan is needed to record again. Earlier recordings and transcripts stay available to view and export.",
            viewPlans: "View plans",
            monthOverTitle: "You\u{2019}ve reached this month\u{2019}s limit",
            monthOverBody: "Your {limit}-meeting count resets {date}.",
            upgrade: "Upgrade to {next_plan}",
            notNow: "Not now", ok: "OK",
            cloudUsedUp: "This meeting is processed on your device. Cloud is back {date}.",
            cardLine: "{limit} meetings a month", cardPrice: "{price}/month",
            allowance: "{limit} MEETINGS / MONTH"),
        .da: Strings(
            leftFreeOne: "{n} gratis m\u{F8}de tilbage", leftFreeMany: "{n} gratis m\u{F8}der tilbage",
            leftPaidOne: "{n} m\u{F8}de tilbage \u{B7} nulstilles {date}", leftPaidMany: "{n} m\u{F8}der tilbage \u{B7} nulstilles {date}",
            freeOverTitle: "Du har brugt dine gratis m\u{F8}der",
            freeOverBody: "Du skal have et abonnement for at optage igen. Tidligere optagelser og transskriptioner kan stadig ses og eksporteres.",
            viewPlans: "Se abonnementer",
            monthOverTitle: "Du har n\u{E5}et m\u{E5}nedens gr\u{E6}nse",
            monthOverBody: "Din gr\u{E6}nse p\u{E5} {limit} m\u{F8}der nulstilles {date}.",
            upgrade: "Opgrader til {next_plan}",
            notNow: "Ikke nu", ok: "OK",
            cloudUsedUp: "Dette m\u{F8}de behandles p\u{E5} din enhed. Cloud er tilg\u{E6}ngelig igen den {date}.",
            cardLine: "{limit} m\u{F8}der om m\u{E5}neden", cardPrice: "{price}/m\u{E5}ned",
            allowance: "{limit} M\u{D8}DER / M\u{C5}NED"),
        .sv: Strings(
            leftFreeOne: "{n} gratis m\u{F6}te kvar", leftFreeMany: "{n} gratis m\u{F6}ten kvar",
            leftPaidOne: "{n} m\u{F6}te kvar \u{B7} \u{E5}terst\u{E4}lls {date}", leftPaidMany: "{n} m\u{F6}ten kvar \u{B7} \u{E5}terst\u{E4}lls {date}",
            freeOverTitle: "Du har anv\u{E4}nt dina gratis m\u{F6}ten",
            freeOverBody: "Du beh\u{F6}ver en prenumeration f\u{F6}r att spela in igen. Tidigare inspelningar och transkriptioner kan fortfarande visas och exporteras.",
            viewPlans: "Visa prenumerationer",
            monthOverTitle: "Du har n\u{E5}tt m\u{E5}nadens gr\u{E4}ns",
            monthOverBody: "Din gr\u{E4}ns p\u{E5} {limit} m\u{F6}ten \u{E5}terst\u{E4}lls {date}.",
            upgrade: "Uppgradera till {next_plan}",
            notNow: "Inte nu", ok: "OK",
            cloudUsedUp: "M\u{F6}tet behandlas p\u{E5} din enhet. Cloud \u{E4}r tillg\u{E4}ngligt igen {date}.",
            cardLine: "{limit} m\u{F6}ten i m\u{E5}naden", cardPrice: "{price}/m\u{E5}nad",
            allowance: "{limit} M\u{D6}TEN / M\u{C5}NAD"),
    ]

    /// `template` with each {key} replaced. A value that ends in a full stop ("14. dec.") takes the sentence's own full
    /// stop from the template, so the line never ends in "dec..".
    static func fill(_ template: String, _ values: [String: String]) -> String {
        values.reduce(template) { text, pair in
            var text = text
            if pair.value.hasSuffix(".") { text = text.replacingOccurrences(of: "{\(pair.key)}.", with: "{\(pair.key)}") }
            return text.replacingOccurrences(of: "{\(pair.key)}", with: pair.value)
        }
    }
}
