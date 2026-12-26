import Foundation

/// On-device use is free with no meeting limit (10 Dec 2026), so the free-meeting and monthly-cap strings below (paywall_free_over,
/// paywall_month_over, record_left_*) are not shown: `MeetingRules.gate()` never closes.
///
/// Every word the Cloud sheet and the paywall dialogs show, in one file, in English, Danish and Swedish. Numbers, plan names and
/// dates are never typed into a sentence: {hours} from `PlanConfig`, {plan} from `SkjaldTier`, {price} from StoreKit and {date}
/// from the ledger, so a change of terms is a config change and no copy change. The language is the phone's (Danish, Swedish,
/// English for everything else). No StoreKit and no UIKit: `scripts/test-plans.sh` compiles this file.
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

    // MARK: The Cloud sheet

    /// The sheet's headline: what Cloud does.
    static func sheetTitle(language: Language = current) -> String { table[language]!.sheetTitle }

    /// The three ruled points under the headline.
    static func sheetPoints(language: Language = current) -> [String] {
        let strings = table[language]!
        return [strings.point1, fill(strings.point2, ["hours": "\(PlanConfig.retentionHours)"]), strings.point3]
    }

    /// plan_row_hours: "4 hours a month", the one unit on every row.
    /// Cloud Unlimited has no hours on its row: it says "Unlimited".
    static func hoursLine(_ tier: SkjaldTier, language: Language = current) -> String {
        if tier.isUnlimited { return table[language]!.unlimited }
        return fill(table[language]!.hours, ["hours": "\(PlanConfig.hours(for: tier))"])
    }

    /// plan_row_price: the store's own price with VAT said, "29,00 kr./month incl. VAT" in the store's form.
    static func priceLine(_ price: String, language: Language = current) -> String {
        fill(table[language]!.priceLine, ["price": price])
    }

    /// What a row reads aloud: "Cloud 29, 29,00 kr. a month incl. VAT, 4 hours a month".
    static func rowSpoken(_ tier: SkjaldTier, price: String?, language: Language = current) -> String {
        let cost = price.map { priceLine($0, language: language) } ?? table[language]!.notForSale
        return "\(tier.name), \(cost), \(hoursLine(tier, language: language))"
    }

    /// The one line on how to cancel, as Markdown: its link is the App Store's subscription settings.
    static func cancelLine(language: Language = current) -> String {
        fill(table[language]!.cancel, ["url": PlanConfig.subscriptionsURL])
    }

    /// The auto-renewal disclosure App Review asks for on a subscription's screen (3.1.2), quiet and below the plans. The
    /// line on how to cancel is `cancelLine`.
    static func disclosure(language: Language = current) -> [String] { table[language]!.disclosure }

    /// The purchase button's wording once signed in, or after a failed purchase.
    static func subscribeTitle(failed: Bool, language: Language = current) -> String {
        failed ? table[language]!.tryAgain : table[language]!.subscribe
    }

    /// The line under the button. `price` nil (the store does not know the plan) says it is not for sale.
    static func continueLine(_ tier: SkjaldTier, price: String?, signedIn: Bool, language: Language = current) -> String {
        let strings = table[language]!
        guard let price else { return strings.notForSale }
        return fill(signedIn ? strings.subscribesLine : strings.signsInLine, ["plan": tier.name, "price": price])
    }

    /// The row's price line while the store does not know the plan.
    static func notForSale(language: Language = current) -> String { table[language]!.notForSale }

    static func restore(language: Language = current) -> String { table[language]!.restore }
    static func terms(language: Language = current) -> String { table[language]!.terms }
    static func privacy(language: Language = current) -> String { table[language]!.privacy }
    static func close(language: Language = current) -> String { table[language]!.close }

    // MARK: Webhooks and integrations need a plan

    /// The note where webhooks and integrations are added, and in the Send sheet, while the account has no Cloud plan.
    static func gateTitle(language: Language = current) -> String { table[language]!.gateTitle }
    static func gateBody(language: Language = current) -> String { table[language]!.gateBody }
    static func seePlans(language: Language = current) -> String { table[language]!.seePlans }
    /// The toast when a send to a destination is stopped for want of a plan.
    static func gateSendNotice(language: Language = current) -> String { table[language]!.gateSend }

    // MARK: Purchase notices

    static func conflictNotice(language: Language = current) -> String { table[language]!.conflict }
    static func registerFailedNotice(language: Language = current) -> String { table[language]!.registerFailed }
    static func signInNotice(language: Language = current) -> String { table[language]!.signIn }
    static func pendingNotice(language: Language = current) -> String { table[language]!.pending }
    static func unverifiedNotice(language: Language = current) -> String { table[language]!.unverified }
    static func unavailableNotice(language: Language = current) -> String { table[language]!.unavailable }
    static func nothingToRestoreNotice(language: Language = current) -> String { table[language]!.nothingToRestore }

    // MARK: Top-up (a pack of extra Cloud hours, a consumable)

    static func topupTitle(language: Language = current) -> String { table[language]!.topupTitle }

    /// "10 extra hours, 60,00 kr., incl. VAT. They carry over and are used once your plan's hours are gone."
    static func topupLine(price: String, language: Language = current) -> String {
        fill(table[language]!.topupLine, ["hours": "\(PlanConfig.topupHours)", "price": price])
    }

    static func topupBuy(language: Language = current) -> String {
        fill(table[language]!.topupBuy, ["hours": "\(PlanConfig.topupHours)"])
    }

    static func topupDone(language: Language = current) -> String {
        fill(table[language]!.topupDone, ["hours": "\(PlanConfig.topupHours)"])
    }

    static func topupRegisterFailed(language: Language = current) -> String { table[language]!.topupRegisterFailed }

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
    static func paywallTitle(_ reason: MeetingGate.Reason, tier: SkjaldTier? = nil, language: Language = current) -> String {
        let strings = table[language]!
        if reason == .freeUsed { return strings.freeOverTitle }
        return tier?.isUnlimited == true ? strings.monthOverTitleUnlimited : strings.monthOverTitle
    }

    /// The dialog's text. The month one says when the count resets, and names the Cloud hours of the plan that is used up (`tier`;
    /// Cloud 29 when none is given). Not shown: the gate never closes.
    static func paywallBody(_ reason: MeetingGate.Reason, resets: Date?, tier: SkjaldTier? = nil, language: Language = current, timeZone: TimeZone = .current) -> String {
        let strings = table[language]!
        guard reason == .periodUsed else { return strings.freeOverBody }
        let date = resets.map { dateLabel($0, language: language, timeZone: timeZone) } ?? ""
        // Cloud Unlimited reads as unlimited: no hour count, no bigger plan, only when Cloud is back.
        if tier?.isUnlimited == true { return fill(strings.monthOverBodyUnlimited, ["date": date]) }
        return fill(strings.monthOverBody, ["limit": "\(PlanConfig.hours(for: tier ?? .cloud29))", "date": date])
    }

    /// Whether the dialog has a button that leads to a plan: after the free meetings and after Cloud 29's or Cloud 59's month it
    /// does. Cloud Unlimited is the top, so its dialog shows only the reset date and "OK".
    static func offersUpgrade(_ reason: MeetingGate.Reason, tier: SkjaldTier?) -> Bool {
        reason == .freeUsed || (tier ?? .cloud29).next != nil
    }

    /// "View plans" after the free meetings, "Upgrade to Cloud 59" (the plan one step up), "OK" for
    /// Cloud Unlimited, which has nothing above it.
    static func paywallAction(_ reason: MeetingGate.Reason, tier: SkjaldTier? = nil, language: Language = current) -> String {
        let strings = table[language]!
        if reason == .freeUsed { return strings.viewPlans }
        guard let next = (tier ?? .cloud29).next else { return strings.ok }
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
        var monthOverTitle, monthOverBody, monthOverTitleUnlimited, monthOverBodyUnlimited, upgrade: String
        var notNow, ok: String
        var cloudUsedUp: String
        var sheetTitle, point1, point2, point3: String
        var hours, unlimited, priceLine, notForSale, cancel: String
        var disclosure: [String]
        var subscribe, tryAgain, subscribesLine, signsInLine: String
        var restore, terms, privacy, close: String
        var gateTitle, gateBody, seePlans, gateSend: String
        var conflict, registerFailed, signIn, pending, unverified, unavailable, nothingToRestore: String
        var topupTitle, topupLine, topupBuy, topupDone, topupRegisterFailed: String
    }

    private static let table: [Language: Strings] = [
        .en: Strings(
            leftFreeOne: "{n} free meeting left", leftFreeMany: "{n} free meetings left",
            leftPaidOne: "{n} meeting left \u{B7} resets {date}", leftPaidMany: "{n} meetings left \u{B7} resets {date}",
            freeOverTitle: "You\u{2019}ve used your free meetings",
            freeOverBody: "A plan is needed to record again. Earlier recordings and transcripts stay available to view and export.",
            viewPlans: "View plans",
            monthOverTitle: "You\u{2019}ve reached this month\u{2019}s limit",
            monthOverBody: "Your {limit} hours of Cloud come back {date}.",
            monthOverTitleUnlimited: "Cloud is paused for now",
            monthOverBodyUnlimited: "Cloud is back {date}. Until then your meetings are processed on your device.",
            upgrade: "Upgrade to {next_plan}",
            notNow: "Not now", ok: "OK",
            cloudUsedUp: "This meeting is processed on your device. Cloud is back {date}.",
            sheetTitle: "Processing, webhooks and integrations in Skjald Cloud.",
            point1: "Write-ups in about a minute, on any phone",
            point2: "Audio is deleted after transcription, and results expire in {hours} hours",
            point3: "Recording and write-ups on your phone need no plan and have no limit",
            hours: "{hours} hours a month", unlimited: "Unlimited hours", priceLine: "{price} a month, incl. VAT",
            notForSale: "This plan is not for sale yet.",
            cancel: "Cancel any time in [your subscription settings]({url}).",
            disclosure: [
                "Skjald Cloud is an auto-renewing monthly subscription.",
                "Payment is charged to your Apple ID account when you confirm the purchase.",
                "The subscription renews automatically unless it is cancelled at least 24 hours before the end of the current period. Your account is charged for the renewal within 24 hours before the period ends.",
            ],
            subscribe: "Subscribe", tryAgain: "Try again",
            subscribesLine: "Subscribes to {plan}: {price} a month.", signsInLine: "Signs you in and subscribes to {plan}: {price} a month.",
            restore: "Restore", terms: "Terms", privacy: "Privacy", close: "Close",
            gateTitle: "Webhooks and integrations need a Cloud plan",
            gateBody: "Recording and write-ups on your phone need no plan. Earlier recordings stay viewable and exportable.",
            seePlans: "See Cloud plans",
            gateSend: "Sending to a destination needs a Cloud plan.",
            conflict: "This purchase is already used by another Skjald account. Sign in to that account, or contact support.",
            registerFailed: "The purchase went through, but Skjald Cloud could not be told about it yet. Try Restore purchases.",
            signIn: "Sign in to Skjald Cloud first. A purchase belongs to your account.",
            pending: "Waiting for approval. Skjald Cloud turns on when the purchase is approved.",
            unverified: "The App Store could not confirm the purchase, so nothing was bought.",
            unavailable: "In-App Purchase is not available on this device.",
            nothingToRestore: "There is no Skjald Cloud subscription to restore on this Apple ID.",
            topupTitle: "Extra hours",
            topupLine: "{hours} extra hours, {price}, incl. VAT. They carry over and are used once your plan\u{2019}s hours are gone.",
            topupBuy: "Buy {hours} hours",
            topupDone: "{hours} hours added to Skjald Cloud.",
            topupRegisterFailed: "The purchase went through, but Skjald Cloud could not add the hours yet. They are added the next time the app opens."),
        .da: Strings(
            leftFreeOne: "{n} gratis m\u{F8}de tilbage", leftFreeMany: "{n} gratis m\u{F8}der tilbage",
            leftPaidOne: "{n} m\u{F8}de tilbage \u{B7} nulstilles {date}", leftPaidMany: "{n} m\u{F8}der tilbage \u{B7} nulstilles {date}",
            freeOverTitle: "Du har brugt dine gratis m\u{F8}der",
            freeOverBody: "Du skal have et abonnement for at optage igen. Tidligere optagelser og transskriptioner kan stadig ses og eksporteres.",
            viewPlans: "Se abonnementer",
            monthOverTitle: "Du har n\u{E5}et m\u{E5}nedens gr\u{E6}nse",
            monthOverBody: "Dine {limit} timers Cloud er tilbage {date}.",
            monthOverTitleUnlimited: "Cloud er sat p\u{E5} pause",
            monthOverBodyUnlimited: "Cloud er tilbage {date}. Indtil da behandles dine m\u{F8}der p\u{E5} din enhed.",
            upgrade: "Opgrader til {next_plan}",
            notNow: "Ikke nu", ok: "OK",
            cloudUsedUp: "Dette m\u{F8}de behandles p\u{E5} din enhed. Cloud er tilg\u{E6}ngelig igen den {date}.",
            sheetTitle: "Behandling, webhooks og integrationer i Skjald Cloud.",
            point1: "Referater p\u{E5} cirka et minut, p\u{E5} enhver telefon",
            point2: "Lyden slettes efter transskription, og resultater udl\u{F8}ber efter {hours} timer",
            point3: "Optagelse og referater p\u{E5} din telefon kr\u{E6}ver intet abonnement og har ingen gr\u{E6}nse",
            hours: "{hours} timer om m\u{E5}neden", unlimited: "Ubegr\u{E6}nsede timer", priceLine: "{price} om m\u{E5}neden, inkl. moms",
            notForSale: "Dette abonnement kan ikke k\u{F8}bes endnu.",
            cancel: "Opsig n\u{E5}r som helst i [dine abonnementsindstillinger]({url}).",
            disclosure: [
                "Skjald Cloud er et abonnement, der fornyes automatisk hver m\u{E5}ned.",
                "Betalingen tr\u{E6}kkes p\u{E5} din Apple-konto, n\u{E5}r du bekr\u{E6}fter k\u{F8}bet.",
                "Abonnementet fornyes automatisk, medmindre det opsiges mindst 24 timer f\u{F8}r udgangen af den igangv\u{E6}rende periode. Din konto debiteres for fornyelsen inden for 24 timer f\u{F8}r perioden udl\u{F8}ber.",
            ],
            subscribe: "Abonn\u{E9}r", tryAgain: "Pr\u{F8}v igen",
            subscribesLine: "Abonnerer p\u{E5} {plan}: {price} om m\u{E5}neden.", signsInLine: "Logger dig ind og abonnerer p\u{E5} {plan}: {price} om m\u{E5}neden.",
            restore: "Gendan k\u{F8}b", terms: "Vilk\u{E5}r", privacy: "Privatliv", close: "Luk",
            gateTitle: "Webhooks og integrationer kr\u{E6}ver et Cloud-abonnement",
            gateBody: "Optagelse og referater p\u{E5} din telefon kr\u{E6}ver intet abonnement. Tidligere optagelser kan stadig ses og eksporteres.",
            seePlans: "Se Cloud-abonnementer",
            gateSend: "At sende til en destination kr\u{E6}ver et Cloud-abonnement.",
            conflict: "Dette k\u{F8}b bruges allerede af en anden Skjald-konto. Log ind p\u{E5} den konto, eller kontakt support.",
            registerFailed: "K\u{F8}bet gik igennem, men Skjald Cloud har ikke f\u{E5}et besked endnu. Pr\u{F8}v Gendan k\u{F8}b.",
            signIn: "Log ind p\u{E5} Skjald Cloud f\u{F8}rst. Et k\u{F8}b h\u{F8}rer til din konto.",
            pending: "Venter p\u{E5} godkendelse. Skjald Cloud sl\u{E5}s til, n\u{E5}r k\u{F8}bet er godkendt.",
            unverified: "App Store kunne ikke bekr\u{E6}fte k\u{F8}bet, s\u{E5} der blev ikke k\u{F8}bt noget.",
            unavailable: "K\u{F8}b i appen er ikke tilg\u{E6}ngelige p\u{E5} denne enhed.",
            nothingToRestore: "Der er intet Skjald Cloud-abonnement at gendanne p\u{E5} dette Apple-ID.",
            topupTitle: "Ekstra timer",
            topupLine: "{hours} ekstra timer, {price}, inkl. moms. De overf\u{F8}res og bruges, n\u{E5}r timerne i dit abonnement er brugt.",
            topupBuy: "K\u{F8}b {hours} timer",
            topupDone: "{hours} timer er lagt til Skjald Cloud.",
            topupRegisterFailed: "K\u{F8}bet gik igennem, men Skjald Cloud kunne ikke tilf\u{F8}je timerne endnu. De tilf\u{F8}jes, n\u{E6}ste gang appen \u{E5}bnes."),
        .sv: Strings(
            leftFreeOne: "{n} gratis m\u{F6}te kvar", leftFreeMany: "{n} gratis m\u{F6}ten kvar",
            leftPaidOne: "{n} m\u{F6}te kvar \u{B7} \u{E5}terst\u{E4}lls {date}", leftPaidMany: "{n} m\u{F6}ten kvar \u{B7} \u{E5}terst\u{E4}lls {date}",
            freeOverTitle: "Du har anv\u{E4}nt dina gratis m\u{F6}ten",
            freeOverBody: "Du beh\u{F6}ver en prenumeration f\u{F6}r att spela in igen. Tidigare inspelningar och transkriptioner kan fortfarande visas och exporteras.",
            viewPlans: "Visa prenumerationer",
            monthOverTitle: "Du har n\u{E5}tt m\u{E5}nadens gr\u{E4}ns",
            monthOverBody: "Dina {limit} timmar Cloud \u{E4}r tillbaka {date}.",
            monthOverTitleUnlimited: "Cloud \u{E4}r pausat just nu",
            monthOverBodyUnlimited: "Cloud \u{E4}r tillbaka {date}. Tills dess behandlas dina m\u{F6}ten p\u{E5} din enhet.",
            upgrade: "Uppgradera till {next_plan}",
            notNow: "Inte nu", ok: "OK",
            cloudUsedUp: "M\u{F6}tet behandlas p\u{E5} din enhet. Cloud \u{E4}r tillg\u{E4}ngligt igen {date}.",
            sheetTitle: "Bearbetning, webhooks och integrationer i Skjald Cloud.",
            point1: "Sammanfattningar p\u{E5} ungef\u{E4}r en minut, p\u{E5} vilken telefon som helst",
            point2: "Ljudet raderas efter transkription, och resultat g\u{E5}r ut efter {hours} timmar",
            point3: "Inspelning och sammanfattningar p\u{E5} din telefon kr\u{E4}ver ingen prenumeration och har ingen gr\u{E4}ns",
            hours: "{hours} timmar i m\u{E5}naden", unlimited: "Obegr\u{E4}nsat antal timmar", priceLine: "{price} i m\u{E5}naden, inkl. moms",
            notForSale: "Den h\u{E4}r prenumerationen kan inte k\u{F6}pas \u{E4}nnu.",
            cancel: "Avsluta n\u{E4}r som helst i [dina prenumerationsinst\u{E4}llningar]({url}).",
            disclosure: [
                "Skjald Cloud \u{E4}r en prenumeration som f\u{F6}rnyas automatiskt varje m\u{E5}nad.",
                "Betalningen debiteras ditt Apple-konto n\u{E4}r du bekr\u{E4}ftar k\u{F6}pet.",
                "Prenumerationen f\u{F6}rnyas automatiskt om den inte avslutas minst 24 timmar f\u{F6}re slutet av den p\u{E5}g\u{E5}ende perioden. Ditt konto debiteras f\u{F6}r f\u{F6}rnyelsen inom 24 timmar innan perioden g\u{E5}r ut.",
            ],
            subscribe: "Prenumerera", tryAgain: "F\u{F6}rs\u{F6}k igen",
            subscribesLine: "Prenumererar p\u{E5} {plan}: {price} i m\u{E5}naden.", signsInLine: "Loggar in dig och prenumererar p\u{E5} {plan}: {price} i m\u{E5}naden.",
            restore: "\u{C5}terst\u{E4}ll k\u{F6}p", terms: "Villkor", privacy: "Integritet", close: "St\u{E4}ng",
            gateTitle: "Webhooks och integrationer kr\u{E4}ver en Cloud-prenumeration",
            gateBody: "Inspelning och sammanfattningar p\u{E5} din telefon kr\u{E4}ver ingen prenumeration. Tidigare inspelningar kan fortfarande visas och exporteras.",
            seePlans: "Visa Cloud-prenumerationer",
            gateSend: "Att skicka till ett m\u{E5}l kr\u{E4}ver en Cloud-prenumeration.",
            conflict: "Det h\u{E4}r k\u{F6}pet anv\u{E4}nds redan av ett annat Skjald-konto. Logga in p\u{E5} det kontot eller kontakta supporten.",
            registerFailed: "K\u{F6}pet gick igenom, men Skjald Cloud har inte f\u{E5}tt besked \u{E4}nnu. F\u{F6}rs\u{F6}k med \u{C5}terst\u{E4}ll k\u{F6}p.",
            signIn: "Logga in p\u{E5} Skjald Cloud f\u{F6}rst. Ett k\u{F6}p h\u{F6}r till ditt konto.",
            pending: "V\u{E4}ntar p\u{E5} godk\u{E4}nnande. Skjald Cloud sl\u{E5}s p\u{E5} n\u{E4}r k\u{F6}pet har godk\u{E4}nts.",
            unverified: "App Store kunde inte bekr\u{E4}fta k\u{F6}pet, s\u{E5} inget k\u{F6}ptes.",
            unavailable: "K\u{F6}p i appen \u{E4}r inte tillg\u{E4}ngliga p\u{E5} den h\u{E4}r enheten.",
            nothingToRestore: "Det finns ingen Skjald Cloud-prenumeration att \u{E5}terst\u{E4}lla p\u{E5} detta Apple-ID.",
            topupTitle: "Extra timmar",
            topupLine: "{hours} extra timmar, {price}, inkl. moms. De f\u{F6}rs \u{F6}ver och anv\u{E4}nds n\u{E4}r timmarna i din prenumeration \u{E4}r slut.",
            topupBuy: "K\u{F6}p {hours} timmar",
            topupDone: "{hours} timmar har lagts till i Skjald Cloud.",
            topupRegisterFailed: "K\u{F6}pet gick igenom, men Skjald Cloud kunde inte l\u{E4}gga till timmarna \u{E4}nnu. De l\u{E4}ggs till n\u{E4}sta g\u{E5}ng appen \u{F6}ppnas."),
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
