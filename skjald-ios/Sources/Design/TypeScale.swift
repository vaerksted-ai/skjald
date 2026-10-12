import SwiftUI

/// T-04 Dynamic Type: which system text style a design size scales with. The design is in points
/// (the 17 pt body, the 12 pt mono labels...); `Font.custom(name, size:, relativeTo:)` scales that
/// size by the same factor the chosen style scales by, so a 12 pt label grows like `.caption`
/// and a 34 pt title like `.largeTitle`. Pure (no UIKit), so scripts/test-type-scale.sh runs it on the host.
enum TypeScale {
    /// The text style for a design size in points.
    static func style(forSize size: CGFloat) -> Font.TextStyle {
        switch size {
        case 34...: return .largeTitle
        case 28..<34: return .title
        case 22..<28: return .title2
        case 20..<22: return .title3
        case 17..<20: return .body
        case 16..<17: return .callout
        case 15..<16: return .subheadline
        case 13..<15: return .footnote
        case 11..<13: return .caption
        default: return .caption2
        }
    }

    /// The largest size headers and dense rows grow to (T-04).
    static let denseCap: DynamicTypeSize = .accessibility2
}

extension View {
    /// Headers, rows and other dense containers stop growing at `.accessibility2`; running prose is left uncapped.
    func denseTypeSize() -> some View { dynamicTypeSize(...TypeScale.denseCap) }
}
