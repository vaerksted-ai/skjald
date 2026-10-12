// Generated from WHISPER_LANGUAGES in frontend/src/components/LanguageSelection.tsx (same order, same names).

enum SessionLanguages {
    static let all: [(code: String, name: String)] = [
        ("auto", "Auto Detect (Original Language)"),
        ("auto-translate", "Auto Detect (Translate to English)"),
        ("en", "English"),
        ("zh", "Chinese"),
        ("de", "German"),
        ("es", "Spanish"),
        ("ru", "Russian"),
        ("ko", "Korean"),
        ("fr", "French"),
        ("ja", "Japanese"),
        ("pt", "Portuguese"),
        ("tr", "Turkish"),
        ("pl", "Polish"),
        ("ca", "Catalan"),
        ("nl", "Dutch"),
        ("ar", "Arabic"),
        ("sv", "Swedish"),
        ("it", "Italian"),
        ("id", "Indonesian"),
        ("hi", "Hindi"),
        ("fi", "Finnish"),
        ("vi", "Vietnamese"),
        ("he", "Hebrew"),
        ("uk", "Ukrainian"),
        ("el", "Greek"),
        ("ms", "Malay"),
        ("cs", "Czech"),
        ("ro", "Romanian"),
        ("da", "Danish"),
        ("hu", "Hungarian"),
        ("ta", "Tamil"),
        ("no", "Norwegian"),
        ("th", "Thai"),
        ("ur", "Urdu"),
        ("hr", "Croatian"),
        ("bg", "Bulgarian"),
        ("lt", "Lithuanian"),
        ("la", "Latin"),
        ("mi", "Maori"),
        ("ml", "Malayalam"),
        ("cy", "Welsh"),
        ("sk", "Slovak"),
        ("te", "Telugu"),
        ("fa", "Persian"),
        ("lv", "Latvian"),
        ("bn", "Bengali"),
        ("sr", "Serbian"),
        ("az", "Azerbaijani"),
        ("sl", "Slovenian"),
        ("kn", "Kannada"),
        ("et", "Estonian"),
        ("mk", "Macedonian"),
        ("br", "Breton"),
        ("eu", "Basque"),
        ("is", "Icelandic"),
        ("hy", "Armenian"),
        ("ne", "Nepali"),
        ("mn", "Mongolian"),
        ("bs", "Bosnian"),
        ("kk", "Kazakh"),
        ("sq", "Albanian"),
        ("sw", "Swahili"),
        ("gl", "Galician"),
        ("mr", "Marathi"),
        ("pa", "Punjabi"),
        ("si", "Sinhala"),
        ("km", "Khmer"),
        ("sn", "Shona"),
        ("yo", "Yoruba"),
        ("so", "Somali"),
        ("af", "Afrikaans"),
        ("oc", "Occitan"),
        ("ka", "Georgian"),
        ("be", "Belarusian"),
        ("tg", "Tajik"),
        ("sd", "Sindhi"),
        ("gu", "Gujarati"),
        ("am", "Amharic"),
        ("yi", "Yiddish"),
        ("lo", "Lao"),
        ("uz", "Uzbek"),
        ("fo", "Faroese"),
        ("ht", "Haitian Creole"),
        ("ps", "Pashto"),
        ("tk", "Turkmen"),
        ("nn", "Norwegian Nynorsk"),
        ("mt", "Maltese"),
        ("sa", "Sanskrit"),
        ("lb", "Luxembourgish"),
        ("my", "Myanmar"),
        ("bo", "Tibetan"),
        ("tl", "Tagalog"),
        ("mg", "Malagasy"),
        ("as", "Assamese"),
        ("tt", "Tatar"),
        ("haw", "Hawaiian"),
        ("ln", "Lingala"),
        ("ha", "Hausa"),
        ("ba", "Bashkir"),
        ("jw", "Javanese"),
        ("su", "Sundanese"),
    ]

    // MARK: Transcribe again

    /// The languages people most often pick here: shown right after the meeting's own and Auto, before the long list.
    static let common = ["da", "en", "de", "sv", "no"]

    /// The language "Transcribe again" starts on: the meeting's own when exactly one language was heard in it (Danish in a
    /// Danish meeting), else Auto. A choice made during the recording is what the transcript was read in, so it is what was heard.
    static func startingLanguage(heard: [String]) -> String {
        let known = Set(all.map(\.code))
        let codes = heard.map { $0.lowercased() }.filter { known.contains($0) && $0 != "auto" && $0 != "auto-translate" }
        var seen = Set<String>()
        let unique = codes.filter { seen.insert($0).inserted }
        return unique.count == 1 ? unique[0] : "auto"
    }

    /// The picker's order: the languages heard in the meeting, Auto, the common ones, then everything else alphabetically, so that
    /// Danish is not the 29th entry of a list of a hundred.
    static func options(heard: [String]) -> [(code: String, name: String)] {
        let byCode = Dictionary(uniqueKeysWithValues: all.map { ($0.code, $0) })
        var out: [(code: String, name: String)] = []
        var used = Set<String>()
        func add(_ code: String) {
            guard let entry = byCode[code], used.insert(code).inserted else { return }
            out.append(entry)
        }
        for code in heard.map({ $0.lowercased() }) { add(code) }
        add("auto")
        add("auto-translate")
        for code in common { add(code) }
        for entry in all.filter({ !used.contains($0.code) }).sorted(by: { $0.name < $1.name }) { add(entry.code) }
        return out
    }
}
