import Foundation

// T-08: the style tokens were folded into Design/Theme.swift. This proves the merge kept every value.
// Fixtures old-*.txt are the pre-merge SessionStyle / RecordingTokens / ShareStyle / Theme sources.
// For each old token the test reads its expression, finds the Theme token it became (the table below),
// and asserts the two expressions are equal once numbers are canonicalised (0.8 == 0.80, 0xf3eef6 == 0xF3EEF6).
// Every token already in the old Theme must also be unchanged.

@main
struct StyleTokensTests {
    static var failures = 0

    static func check(_ ok: Bool, _ message: String) {
        if !ok { failures += 1; print("FAIL: \(message)") }
    }

    /// `static let name = expr` lines inside the first `enum <enumName>` (or the whole file when nil).
    static func tokens(in source: String, enumName: String?) -> [String: String] {
        var text = source
        if let enumName, let r = text.range(of: "enum \(enumName) {") {
            text = String(text[r.upperBound...])
            if let end = text.range(of: "\n}\n") { text = String(text[..<end.lowerBound]) }
        }
        var out: [String: String] = [:]
        let re = try! NSRegularExpression(pattern: #"static (?:let|var) (\w+)(?::\s*[\w.]+)?\s*=\s*(.+)"#)
        for line in text.split(separator: "\n") {
            let l = String(line)
            // Only the enum's own members (4-space indent), not nested enums such as Theme.Radius.
            guard l.hasPrefix("    static"), !l.hasPrefix("     ") else { continue }
            guard let m = re.firstMatch(in: l, range: NSRange(l.startIndex..., in: l)) else { continue }
            let name = String(l[Range(m.range(at: 1), in: l)!])
            var expr = String(l[Range(m.range(at: 2), in: l)!])
            if let c = expr.range(of: " //") { expr = String(expr[..<c.lowerBound]) }
            out[name] = canonical(expr)
        }
        return out
    }

    static func canonical(_ expr: String) -> String {
        var s = expr.replacingOccurrences(of: "Theme.", with: "").replacingOccurrences(of: " ", with: "")
        let re = try! NSRegularExpression(pattern: #"0[xX][0-9A-Fa-f]+|\d+\.?\d*|\.\d+"#)
        let ns = s as NSString
        var result = ""
        var last = 0
        for m in re.matches(in: s, range: NSRange(location: 0, length: ns.length)) {
            result += ns.substring(with: NSRange(location: last, length: m.range.location - last))
            let t = ns.substring(with: m.range)
            if t.lowercased().hasPrefix("0x") { result += "0x" + t.dropFirst(2).uppercased() }
            else { result += String(Double(t) ?? 0) }
            last = m.range.location + m.range.length
        }
        result += ns.substring(from: last)
        s = result
        return s
    }

    static func read(_ path: String) -> String { try! String(contentsOfFile: path, encoding: .utf8) }

    static func main() {
        let args = CommandLine.arguments
        let theme = tokens(in: read(args[1]), enumName: "Theme")
        let dir = args[2]
        let oldTheme = tokens(in: read("\(dir)/old-Theme.swift.txt"), enumName: "Theme")
        let session = tokens(in: read("\(dir)/old-SessionStyle.swift.txt"), enumName: "SessionStyle")
        let recording = tokens(in: read("\(dir)/old-RecordingStyle.swift.txt"), enumName: "RecordingTokens")
        let share = tokens(in: read("\(dir)/old-ShareStyle.swift.txt"), enumName: "ShareStyle")

        // old name -> new Theme name
        let sessionMap: [String: String] = [
            "hover": "hover", "segOn": "segOn", "track": "track", "scrim": "scrim", "sheet": "sheet",
            "glassBorder": "glassBorder", "edgeOpaque": "bgA", "edgeClear": "bg0", "outline": "border",
            "onSunset": "onSunset", "violet": "violet", "pinkWash": "pinkWash", "pinkEdge": "pinkEdge",
            "pinkRow": "pinkRow", "lift": "liftField", "hairline": "hairlineSolid",
        ]
        let recordingMap: [String: String] = [
            "hairline": "hairlineSolidRecording", "segOn": "segOn", "sheetFill": "sheet", "onSunset": "onSunset",
            "pillShadow": "pillShadow", "eyebrowTracking": "eyebrowTracking",
        ]
        let shareMap: [String: String] = ["sheetFill": "sheet", "hover": "hover", "glassBorder": "glassBorder"]

        var compared = 0
        for (label, old, map) in [("SessionStyle", session, sessionMap), ("RecordingTokens", recording, recordingMap), ("ShareStyle", share, shareMap)] {
            check(Set(old.keys) == Set(map.keys) || label == "SessionStyle" && Set(old.keys).isSubset(of: map.keys),
                  "\(label): every old token is mapped (old: \(old.keys.sorted()))")
            for (name, target) in map {
                guard let was = old[name] else { continue }
                guard let now = theme[target] else { check(false, "\(label).\(name): Theme.\(target) is missing"); continue }
                check(was == now, "\(label).\(name) -> Theme.\(target): was \(was), now \(now)")
                compared += 1
            }
        }
        // Tokens that were in Theme before are untouched.
        for (name, was) in oldTheme {
            check(theme[name] == was, "Theme.\(name) changed: was \(was), now \(theme[name] ?? "missing")")
            compared += 1
        }
        // Colours that differ in value must stay separate names, not be merged.
        check(theme["hairlineSolid"] != theme["hairlineSolidRecording"], "the two shipped hairline values stay distinct")
        check(theme["lift"] != theme["liftField"], "lift (opaque) and liftField (.8) stay distinct")

        print("compared \(compared) tokens")
        if failures > 0 { print("\(failures) failure(s)"); exit(1) }
        print("style tokens OK")
    }
}
