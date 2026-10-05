import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

let base = ImportModelOption(name: "base", sizeMB: 142)
let small = ImportModelOption(name: "small", sizeMB: 466)

check(base.label == "base (142 MB)", "label")
check(ImportModelChoice.showsModelPicker(parakeet: false, options: [base, small]), "two Whisper models show the picker")
check(!ImportModelChoice.showsModelPicker(parakeet: false, options: [base]), "one model is the default already")
check(!ImportModelChoice.showsModelPicker(parakeet: false, options: []), "none")
check(!ImportModelChoice.showsModelPicker(parakeet: true, options: [base, small]), "Parakeet ignores a model")

let w = ImportModelChoice.request(model: "small", parakeet: false, language: "da")
check(w.language == "da" && w.model == "small" && w.provider == "localWhisper", "Whisper model and language")
let d = ImportModelChoice.request(model: nil, parakeet: false, language: "auto")
check(d.language == nil && d.model == nil && d.provider == nil, "defaults send nothing")
let e = ImportModelChoice.request(model: "", parakeet: false, language: "en")
check(e.model == nil && e.provider == nil && e.language == "en", "empty model is the default")
let p = ImportModelChoice.request(model: "small", parakeet: true, language: "da")
check(p.language == nil && p.model == nil && p.provider == nil, "Parakeet sends no model or language")
let t = ImportModelChoice.request(model: nil, parakeet: false, language: "auto-translate")
check(t.language == "auto-translate", "translate is passed through")

check(ImportModelChoice.valid("small", in: [base, small]) == "small", "kept")
check(ImportModelChoice.valid("large", in: [base, small]) == nil, "gone falls back")
check(ImportModelChoice.valid(nil, in: [base]) == nil, "nil stays nil")

if failures == 0 { print("import model: all passed") }
exit(failures == 0 ? 0 : 1)
