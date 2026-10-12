import SwiftUI

@main
struct TypeScaleTests {
    static var failures = 0
    static func check(_ size: CGFloat, _ want: Font.TextStyle) {
        let got = TypeScale.style(forSize: size)
        if got != want { failures += 1; print("FAIL size \(size): got \(got), want \(want)") }
    }
    static func main() {
        check(60, .largeTitle); check(34, .largeTitle)
        check(32, .title); check(28, .title)
        check(23, .title2); check(22, .title2)
        check(21, .title3); check(20, .title3)
        check(17, .body); check(19, .body)
        check(16, .callout); check(15, .subheadline); check(14.5, .footnote)
        check(13, .footnote); check(12, .caption); check(11, .caption); check(10, .caption2)
        if TypeScale.denseCap != .accessibility2 { failures += 1; print("FAIL cap") }
        if failures > 0 { print("\(failures) failure(s)"); exit(1) }
        print("TypeScale: all checks passed")
    }
}
