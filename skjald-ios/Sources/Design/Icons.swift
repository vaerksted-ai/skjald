import SwiftUI

/// Icon glyphs drawn on a 24 x 24 grid, the way the web draws them (lucide-react strokes plus the
/// prototype's own Settings glyph). Stroke them with `IconStroke` so width and caps match.
protocol Glyph: Shape {}

private func scaled(_ rect: CGRect) -> CGAffineTransform {
    let s = min(rect.width, rect.height) / 24
    return CGAffineTransform(translationX: rect.minX + (rect.width - 24 * s) / 2, y: rect.minY + (rect.height - 24 * s) / 2)
        .scaledBy(x: s, y: s)
}

/// `components/brand/SlidersIcon.tsx`: two sliders, not a cog.
struct SlidersGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 4, y: 7)); p.addLine(to: CGPoint(x: 14, y: 7))
        p.move(to: CGPoint(x: 18, y: 7)); p.addLine(to: CGPoint(x: 20, y: 7))
        p.move(to: CGPoint(x: 4, y: 17)); p.addLine(to: CGPoint(x: 6, y: 17))
        p.move(to: CGPoint(x: 10, y: 17)); p.addLine(to: CGPoint(x: 20, y: 17))
        p.addEllipse(in: CGRect(x: 16 - 2.2, y: 7 - 2.2, width: 4.4, height: 4.4))
        p.addEllipse(in: CGRect(x: 8 - 2.2, y: 17 - 2.2, width: 4.4, height: 4.4))
        return p.applying(scaled(rect))
    }
}

/// lucide `Search`.
struct SearchGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.addEllipse(in: CGRect(x: 3, y: 3, width: 16, height: 16))
        p.move(to: CGPoint(x: 21, y: 21)); p.addLine(to: CGPoint(x: 16.65, y: 16.65))
        return p.applying(scaled(rect))
    }
}

/// lucide `ChevronDown`.
struct ChevronDownGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 6, y: 9)); p.addLine(to: CGPoint(x: 12, y: 15)); p.addLine(to: CGPoint(x: 18, y: 9))
        return p.applying(scaled(rect))
    }
}

/// lucide `X`.
struct CloseGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 18, y: 6)); p.addLine(to: CGPoint(x: 6, y: 18))
        p.move(to: CGPoint(x: 6, y: 6)); p.addLine(to: CGPoint(x: 18, y: 18))
        return p.applying(scaled(rect))
    }
}

/// lucide `Upload`.
struct UploadGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 21, y: 15)); p.addLine(to: CGPoint(x: 21, y: 19))
        p.addQuadCurve(to: CGPoint(x: 19, y: 21), control: CGPoint(x: 21, y: 21))
        p.addLine(to: CGPoint(x: 5, y: 21))
        p.addQuadCurve(to: CGPoint(x: 3, y: 19), control: CGPoint(x: 3, y: 21))
        p.addLine(to: CGPoint(x: 3, y: 15))
        p.move(to: CGPoint(x: 17, y: 8)); p.addLine(to: CGPoint(x: 12, y: 3)); p.addLine(to: CGPoint(x: 7, y: 8))
        p.move(to: CGPoint(x: 12, y: 3)); p.addLine(to: CGPoint(x: 12, y: 15))
        return p.applying(scaled(rect))
    }
}

/// lucide `Pause` (filled bars; stroke as well for the rounded corners).
struct PauseGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.addRoundedRect(in: CGRect(x: 14, y: 4, width: 4, height: 16), cornerSize: CGSize(width: 1, height: 1))
        p.addRoundedRect(in: CGRect(x: 6, y: 4, width: 4, height: 16), cornerSize: CGSize(width: 1, height: 1))
        return p.applying(scaled(rect))
    }
}

/// lucide `Play`.
struct PlayGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 6, y: 3)); p.addLine(to: CGPoint(x: 20, y: 12)); p.addLine(to: CGPoint(x: 6, y: 21)); p.closeSubpath()
        return p.applying(scaled(rect))
    }
}

/// lucide `Square`.
struct SquareGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.addRoundedRect(in: CGRect(x: 3, y: 3, width: 18, height: 18), cornerSize: CGSize(width: 2, height: 2))
        return p.applying(scaled(rect))
    }
}

/// lucide `ChevronLeft`.
struct ChevronLeftGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 15, y: 18)); p.addLine(to: CGPoint(x: 9, y: 12)); p.addLine(to: CGPoint(x: 15, y: 6))
        return p.applying(scaled(rect))
    }
}

/// lucide `Check`.
struct CheckGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 20, y: 6)); p.addLine(to: CGPoint(x: 9, y: 17)); p.addLine(to: CGPoint(x: 4, y: 12))
        return p.applying(scaled(rect))
    }
}

/// lucide `ArrowUpRight`.
struct ArrowUpRightGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 7, y: 7)); p.addLine(to: CGPoint(x: 17, y: 7)); p.addLine(to: CGPoint(x: 17, y: 17))
        p.move(to: CGPoint(x: 7, y: 17)); p.addLine(to: CGPoint(x: 17, y: 7))
        return p.applying(scaled(rect))
    }
}

/// lucide `PanelLeft`: the sidebar toggle.
struct PanelLeftGlyph: Glyph {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.addRoundedRect(in: CGRect(x: 3, y: 3, width: 18, height: 18), cornerSize: CGSize(width: 2, height: 2), style: .continuous)
        p.move(to: CGPoint(x: 9, y: 3)); p.addLine(to: CGPoint(x: 9, y: 21))
        return p.applying(scaled(rect))
    }
}

/// An icon at `size` pt (lucide `h-4 w-4` = 16) stroked like lucide: round caps and joins.
struct Icon<G: Glyph>: View {
    let glyph: G
    var size: CGFloat = 16
    var strokeWidth: CGFloat = 2
    var filled = false

    init(_ glyph: G, size: CGFloat = 16, strokeWidth: CGFloat = 2, filled: Bool = false) {
        self.glyph = glyph; self.size = size; self.strokeWidth = strokeWidth; self.filled = filled
    }

    var body: some View {
        ZStack {
            if filled { glyph.fill(style: FillStyle(eoFill: false)) }
            // lucide's strokeWidth is in the 24-unit grid; scale it to the rendered size.
            glyph.stroke(style: StrokeStyle(lineWidth: strokeWidth * size / 24, lineCap: .round, lineJoin: .round))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
