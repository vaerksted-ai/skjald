import SwiftUI

/// Text on the watch follows the text size in Settings (the phone's T-04 rule). `.system(size:)` is
/// fixed, so this scales the prototype's point size with a text style through `@ScaledMetric`.
/// The timer and the wave are graphics and keep `.system(size:)`.
private struct ScaledFont: ViewModifier {
  @ScaledMetric private var size: CGFloat
  private let weight: Font.Weight
  private let design: Font.Design

  init(size: CGFloat, weight: Font.Weight, design: Font.Design, relativeTo style: Font.TextStyle) {
    _size = ScaledMetric(wrappedValue: size, relativeTo: style)
    self.weight = weight
    self.design = design
  }

  func body(content: Content) -> some View {
    content.font(.system(size: size, weight: weight, design: design))
  }
}

extension View {
  /// The prototype's size, scaled with the person's text size. Sizes up to 12 scale like a caption,
  /// titles (20) like a title; everything else like body text.
  func scaledFont(_ size: CGFloat, weight: Font.Weight = .regular, design: Font.Design = .default) -> some View {
    modifier(ScaledFont(size: size, weight: weight, design: design, relativeTo: size <= 12 ? .caption : (size >= 20 ? .title3 : .body)))
  }
}

/// A screen that fills the display when its content fits (so a `Spacer` still pushes the buttons to
/// the foot) and scrolls, by crown or finger, when a larger text size makes it taller: nothing is
/// clipped at the largest size.
struct FitOrScroll<Content: View>: View {
  @ViewBuilder let content: () -> Content

  var body: some View {
    GeometryReader { proxy in
      ScrollView {
        content().frame(minHeight: proxy.size.height)
      }
    }
  }
}
