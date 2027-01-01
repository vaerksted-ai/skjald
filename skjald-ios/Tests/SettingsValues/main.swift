import Foundation

// The Settings list's values (SettingsValues). Run with scripts/test-settings-values.sh.
var failures = 0
func equal<T: Equatable>(_ a: T, _ b: T, _ what: String, line: Int = #line) {
    if a != b { failures += 1; print("FAIL (line \(line)): \(what)\n  got:      \(a)\n  expected: \(b)") }
}
typealias V = SettingsValues

equal(V.speechName(provider: "localWhisper", model: "large-v3-turbo-q5_0"), "Whisper large", "large Whisper")
equal(V.speechName(provider: "localWhisper", model: "small-q5_1"), "Whisper small", "small Whisper")
equal(V.speechName(provider: "localWhisper", model: "medium-q5_0"), "Whisper medium-q5_0", "other Whisper keeps its name")
equal(V.speechName(provider: "parakeet", model: "parakeet-tdt-0.6b-v3-int8"), "Parakeet", "Parakeet")
equal(V.speechName(provider: "hviske", model: "x"), "Hviske", "hviske")
equal(V.speechName(provider: nil, model: nil), nil, "nothing chosen")

equal(V.writerName(displayName: "Qwen 3.5 2B (Balanced)"), "Qwen 3.5 2B", "tag dropped")
equal(V.writerName(displayName: "Gemma 3 1B (Fast)"), "Gemma 3 1B", "tag dropped, gemma")
equal(V.writerName(displayName: "Plain"), "Plain", "no tag")
equal(V.writerName(displayName: nil), nil, "none")

equal(V.modelsValue(speech: "Whisper large", writer: "Qwen 3.5 2B", cloudOnly: false), "Whisper large \u{00B7} Qwen 3.5 2B", "both")
equal(V.modelsValue(speech: "Whisper small", writer: nil, cloudOnly: false), "Whisper small", "speech only")
equal(V.modelsValue(speech: nil, writer: nil, cloudOnly: false), "None yet", "nothing yet")
equal(V.modelsValue(speech: nil, writer: nil, cloudOnly: true), "None needed", "cloud only needs none")
equal(V.modelsValue(speech: "Whisper large", writer: "Gemma 3 1B", cloudOnly: false, bytes: 1_717_986_918), "Whisper large \u{00B7} Gemma 3 1B \u{00B7} 1.6 GB", "models and size")
equal(V.modelsValue(speech: nil, writer: nil, cloudOnly: false, bytes: 1_717_986_918), "None yet", "size alone says nothing")

equal(V.writeUpValue(chosen: "device", deviceWord: "phone"), "On this phone", "device")
equal(V.writeUpValue(chosen: "device", deviceWord: "iPad"), "On this iPad", "device word follows")
equal(V.writeUpValue(chosen: "ask", deviceWord: "phone"), "Ask each time", "ask")
equal(V.writeUpValue(chosen: "cloud", deviceWord: "phone"), "Skjald Cloud", "cloud")
equal(V.writeUpValue(chosen: "cloud_only", deviceWord: "phone"), "Skjald Cloud only", "cloud only")
equal(V.writeUpValue(chosen: "something_new", deviceWord: "phone"), "Set in Skjald Cloud", "unknown values are neutral")

equal(V.storageValue(bytes: 0), "None", "no models")
equal(V.storageValue(bytes: 1_932_735_283), "1.8 GB", "1.8 GB")
equal(V.storageValue(bytes: 573_571_072), "547 MB", "547 MB")
equal(V.remindersValue("off"), "Off", "off"); equal(V.remindersValue("5"), "5 min before", "5 min")
equal(V.correctedNote(0), nil, "never corrected shows nothing"); equal(V.correctedNote(3), "3\u{00D7}", "corrected three times")
equal(V.wordSpoken(term: "Bergman", corrected: 1), "Bergman, corrected 1 time", "spoken once")
equal(V.wordSpoken(term: "Bergman", corrected: 3), "Bergman, corrected 3 times", "spoken thrice")
equal(V.wordSpoken(term: "Bergman", corrected: 0), "Bergman", "spoken never corrected")
equal(V.speakersValue(named: 0), "None", "no speakers"); equal(V.speakersValue(named: 6), "6 saved", "six")
equal(V.diagnosticsValue(entries: 0), "Empty", "empty log"); equal(V.diagnosticsValue(entries: 1), "1 entry", "one")
equal(V.diagnosticsValue(entries: 12), "12 entries", "twelve")

print(failures == 0 ? "settings values: ok" : "settings values: \(failures) FAILED")
exit(failures == 0 ? 0 : 1)
