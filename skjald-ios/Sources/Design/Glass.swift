import SwiftUI

/// Liquid Glass (README "Glass recipe", globals.css `.glass` / `.glass-sheet`): every floating
/// thing is glass (sheets, popovers, the segmented control, the Ask bar, round icon buttons);
/// text on the page is flat.
///
/// `.glass` = fill `--glass` over a 24 pt blur at 160 % saturation, a 0.5 pt `--glass-border` edge
/// and a 1 pt inner top highlight (`--glass-shadow`, inset 0 1px 0 sheen). `.glass-sheet` = the
/// `--sheet` fill and a heavier 40 pt blur. SwiftUI has no `blur(24px) saturate(160%)`, so the blur
/// is an iOS material (GUESSED: ultraThin for glass, regular for sheets). With Reduce Transparency
/// on, the blur is dropped and the fill goes to alpha .92 (README), like the web's media query.
struct GlassBackground<S: InsettableShape>: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    let shape: S
    let sheet: Bool

    func body(content: Content) -> some View {
        content
            .background {
                if reduceTransparency {
                    shape.fill(sheet ? Theme.sheetOpaque : Theme.glassOpaque)
                } else {
                    ZStack {
                        // An iOS material is far brighter than the web's blur of a dark ground, so
                        // plain glass keeps only a trace of it: the 8 % fill then reads as drawn
                        // (#2A283C on the night ground, not a grey slab).
                        if sheet { shape.fill(.regularMaterial) } else { shape.fill(.ultraThinMaterial).opacity(0.3) }
                        shape.fill(sheet ? Theme.sheet : Theme.glass)
                    }
                }
            }
            .overlay { shape.strokeBorder(Theme.glassBorder, lineWidth: Theme.halfHairline) }
            .overlay {
                // inset 0 1px 0 var(--sheen): a highlight along the top edge only.
                shape
                    .strokeBorder(
                        LinearGradient(
                            stops: [.init(color: Theme.sheen, location: 0), .init(color: .clear, location: 0.35)],
                            startPoint: .top, endPoint: .bottom),
                        lineWidth: 1
                    )
                    .allowsHitTesting(false)
            }
            .clipShape(shape)
    }
}

extension View {
    /// `.glass`: a pill by default; pass a radius for `rounded-*` (e.g. `Theme.Radius.cardLg`).
    func glass(radius: CGFloat? = nil) -> some View {
        modifier(GlassBackground(shape: GlassShape(radius: radius), sheet: false))
    }

    /// `.glass-sheet`: sheets and popovers.
    func glassSheet(radius: CGFloat = Theme.Radius.sheetTailwind) -> some View {
        modifier(GlassBackground(shape: GlassShape(radius: radius), sheet: true))
    }

    /// `.glass` on any shape (a circle, a capsule, a rounded rectangle with a continuous corner).
    func glass<S: InsettableShape>(_ shape: S) -> some View {
        modifier(GlassBackground(shape: shape, sheet: false))
    }

    /// `.glass-sheet` on any shape (the recording screen's top-rounded notes sheet).
    func glassSheet<S: InsettableShape>(_ shape: S) -> some View {
        modifier(GlassBackground(shape: shape, sheet: true))
    }

    /// `.frosted-card`: 0.5 pt `--border-a`, 18 pt radius, `--surface` at .66, inset sheen.
    func frostedCard(radius: CGFloat = 18) -> some View {
        modifier(FrostedCard(radius: radius))
    }

    /// `bg-sunset`.
    func sunsetBackground() -> some View { background(Theme.sunset) }
}

/// A pill (radius nil) or a rounded rectangle, as one type so the modifier stays generic-free.
struct GlassShape: InsettableShape {
    var radius: CGFloat?
    var inset: CGFloat = 0

    func path(in rect: CGRect) -> Path {
        let r = rect.insetBy(dx: inset, dy: inset)
        let corner = radius.map { min($0, min(r.width, r.height) / 2) } ?? min(r.width, r.height) / 2
        return RoundedRectangle(cornerRadius: corner, style: .continuous).path(in: r)
    }

    func inset(by amount: CGFloat) -> GlassShape {
        var copy = self
        copy.inset += amount
        return copy
    }
}

private struct FrostedCard: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    let radius: CGFloat

    func body(content: Content) -> some View {
        let shape = GlassShape(radius: radius)
        content
            .background {
                ZStack {
                    if !reduceTransparency { shape.fill(.ultraThinMaterial) }
                    shape.fill(Theme.surface.opacity(reduceTransparency ? 0.92 : 0.66))
                }
            }
            .overlay { shape.strokeBorder(Theme.border, lineWidth: Theme.halfHairline) }
            .overlay {
                shape.strokeBorder(
                    LinearGradient(
                        stops: [.init(color: Theme.sheen, location: 0), .init(color: .clear, location: 0.35)],
                        startPoint: .top, endPoint: .bottom),
                    lineWidth: 1
                ).allowsHitTesting(false)
            }
            .clipShape(shape)
    }
}

/// The scroll-edge fade (`.scroll-edge-top` / `.scroll-edge-bottom`): `--bg-a` at 40 % to `--bg-0`.
/// Put it behind a floating header (`.top`) or dock (`.bottom`) that a list scrolls under.
struct ScrollEdgeFade: View {
    enum Edge { case top, bottom }
    var edge: Edge = .top

    var body: some View {
        LinearGradient(
            stops: [.init(color: Theme.bgA, location: 0.4), .init(color: Theme.bg0, location: 1)],
            startPoint: edge == .top ? .top : .bottom,
            endPoint: edge == .top ? .bottom : .top
        )
        .allowsHitTesting(false)
    }
}

/// The violet-pink light under Home (`.ambient-glow`): 420 pt tall, bottom centre,
/// `radial-gradient(ellipse at 50% 100%, pink-fill-2 0%, rgba(122,75,255,.14) 40%, bg-0 72%)`.
struct AmbientGlow: View {
    var body: some View {
        GeometryReader { proxy in
            RadialGradient(
                stops: [
                    .init(color: Theme.pinkFill2, location: 0),
                    .init(color: Color(hex: 0x7A4BFF, alpha: 0.14), location: 0.4),
                    .init(color: Theme.bg0, location: 0.72),
                ],
                center: .bottom, startRadius: 0, endRadius: proxy.size.width * 0.9
            )
            .frame(height: 420)
            .scaleEffect(x: 1.0, y: 1.0, anchor: .bottom)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            .offset(y: 200)
        }
        .allowsHitTesting(false)
    }
}
