import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

// plan_card_allowance: the small uppercase line on a plan card, the number from the caller (the config)
check(PlanCopy.meetingsLabel(7, language: .en) == "7 MEETINGS / MONTH", "plan_card_allowance en")
check(PlanCopy.meetingsLabel(7, language: .da) == "7 M\u{D8}DER / M\u{C5}NED", "plan_card_allowance da")
check(PlanCopy.meetingsLabel(7, language: .sv) == "7 M\u{D6}TEN / M\u{C5}NAD", "plan_card_allowance sv")
check(PlanCopy.meetingsLabel(PlanConfig.entryMeetingsPerMonth, language: .en) == "7 MEETINGS / MONTH", "Minimum's number comes from the config")

// plan_card_allowance_a11y: the text VoiceOver reads for that line
check(PlanCopy.meetingsSpoken(7, language: .en) == "7 meetings a month", "plan_card_allowance_a11y en")
check(PlanCopy.meetingsSpoken(7, language: .da) == "7 m\u{F8}der om m\u{E5}neden", "plan_card_allowance_a11y da")
check(PlanCopy.meetingsSpoken(7, language: .sv) == "7 m\u{F6}ten i m\u{E5}naden", "plan_card_allowance_a11y sv")
check(PlanCopy.meetingsSpoken(7, language: .en) == PlanCopy.cardLine(language: .en), "VoiceOver reads the card line")

// Every language fills its placeholder, and has no exclamation mark, full-stop pair or the word trial
for l in PlanCopy.Language.allCases {
    let text = PlanCopy.meetingsLabel(30, language: l) + " " + PlanCopy.meetingsSpoken(30, language: l)
    check(text.contains("30") && !text.contains("{") && !text.contains("!") && !text.contains(".."), "\(l): the allowance line is filled in")
    check(!text.lowercased().contains("trial"), "\(l): no trial in the allowance line")
}

if failures == 0 { print("plan allowance copy: all passed") }
exit(failures == 0 ? 0 : 1)
