import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}
typealias L = SessionLanguages

// Where a Danish meeting starts
check(L.startingLanguage(heard: ["da"]) == "da", "one language heard: start on it")
check(L.startingLanguage(heard: ["DA"]) == "da", "case is ignored")
check(L.startingLanguage(heard: ["da", "da"]) == "da", "the same language twice is one")
check(L.startingLanguage(heard: ["da", "en"]) == "auto", "two languages heard: auto")
check(L.startingLanguage(heard: []) == "auto", "nothing heard: auto")
check(L.startingLanguage(heard: ["xx"]) == "auto", "a code the list does not have: auto")

// The order of the picker
let opts = L.options(heard: ["da"]).map(\.code)
check(opts.first == "da", "the meeting's language is first")
check(opts.dropFirst().first == "auto", "then Auto")
check(Array(opts.prefix(6)) == ["da", "auto", "auto-translate", "en", "de", "sv"], "then the common ones (\(opts.prefix(6)))")
check(opts.filter { $0 == "da" }.count == 1, "Danish appears once")
check(opts.count == L.all.count && Set(opts) == Set(L.all.map(\.code)), "nothing is lost or invented")
let rest = L.options(heard: []).dropFirst(7).map(\.code)
let names = rest.compactMap { code in L.all.first { $0.code == code }?.name }
check(names == names.sorted(), "the rest is alphabetical")
check(L.options(heard: []).prefix(2).map(\.code) == ["auto", "auto-translate"], "no language heard: Auto first")
check(L.options(heard: ["da", "en"]).prefix(3).map(\.code) == ["da", "en", "auto"], "several heard: all of them lead")

if failures == 0 { print("session languages: all passed") }
exit(failures == 0 ? 0 : 1)
