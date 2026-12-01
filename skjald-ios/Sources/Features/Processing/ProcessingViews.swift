import SwiftUI
import UIKit

/// One reel: a dashed ring with a small ring at its hub, turning (`h-14 w-14`, 2 px dashed border).
struct Reel: View {
    enum Tone { case pink, cyan }
    let tone: Tone
    /// Seconds per turn.
    let seconds: Double
    @State private var turned = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var color: Color { tone == .pink ? Theme.pink : Theme.cyan }

    var body: some View {
        ZStack {
            Circle()
                .strokeBorder(color, style: StrokeStyle(lineWidth: 2, dash: [3.2, 3.2]))
            Circle()
                .strokeBorder(color, lineWidth: 2)
                .frame(width: 16, height: 16)
        }
        .frame(width: 56, height: 56)
        .rotationEffect(.degrees(turned ? 360 : 0))
        .onAppear {
            guard !reduceMotion else { return }
            withAnimation(.linear(duration: seconds).repeatForever(autoreverses: false)) { turned = true }
        }
        .accessibilityHidden(true)
    }
}

/// Five pink bars waving (`wv`: 4 pt wide, 16 to 36 pt tall, 1.4 s, staggered). Under Reduce Motion they stand still.
struct WriteWave: View {
    @State private var up = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(alignment: .center, spacing: 6) {
            ForEach(0..<5, id: \.self) { i in
                Capsule()
                    .fill(Theme.pink)
                    .frame(width: 4, height: reduceMotion ? 26 : (up ? 36 : 16))
                    .animation(
                        reduceMotion ? nil : .easeInOut(duration: 0.7).repeatForever(autoreverses: true).delay(Double(i) * 0.14),
                        value: up
                    )
            }
        }
        .frame(height: 36)
        .onAppear { if !reduceMotion { up = true } }
        .accessibilityHidden(true)
    }
}

/// Writing up (design prototype): five pink bars waving; under them one italic serif line and the
/// mono caption (length, where it is written). No checklist.
struct ProcessingReels<Actions: View>: View {
    /// Index into `ProcessingRules.writeUpLines`.
    let line: Int
    /// The meeting's length as a clock ("48:12").
    let length: String
    /// Where the write-up is made; shapes the caption.
    var place: WritePlace = .device
    /// iPad: the line is 30 px instead of 26.
    var large = false
    /// Under the caption: a way out (skip, write it again).
    @ViewBuilder var actions: () -> Actions

    var body: some View {
        let lines = ProcessingRules.writeUpLines
        let text = lines[min(max(line, 0), lines.count - 1)]
        // The web pads by the safe-area inset; here the content already sits inside it.
        VStack(spacing: 24) {
                WriteWave()
                Text(text)
                    .font(Theme.serifItalic(large ? 30 : 26))
                    // leading-[1.4]; Source Serif 4's own line is ~1.37 em.
                    .lineSpacing((large ? 30 : 26) * 0.03)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Theme.foreground)
                    .frame(minHeight: 76)
                    .accessibilityAddTraits(.updatesFrequently)
                EyebrowText(
                    text: ProcessingRules.caption(clock: length, device: RecordingDevice.now, place: place),
                    color: Theme.dim,
                    tracking: 12 * 0.1
                )
                actions()
            }
            .padding(40)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background.ignoresSafeArea())
        .transition(.opacity)
    }
}

extension ProcessingReels where Actions == EmptyView {
    init(line: Int, length: String, large: Bool = false, place: WritePlace = .device) {
        self.init(line: line, length: length, place: place, large: large) { EmptyView() }
    }
}

/// A quiet text button under the caption ("Skip transcription").
struct ReelsAction: View {
    let label: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(Theme.body(15, weight: .semibold))
                .foregroundStyle(Theme.foreground)
                .padding(.horizontal, 20)
                .frame(minHeight: 44)
                .recordingGlass(Capsule())
        }
        .buttonStyle(PressScaleStyle())
    }
}

/// The inline page shared by Unfinished and a failed write-up (design handoff v5): a pink eyebrow,
/// the title, a serif line, and the two actions. The phone fills the width.
struct ProcessingPage<Actions: View>: View {
    let eyebrow: String
    let title: String
    let message: String
    /// What went wrong just now (a retry that failed), under the body.
    var problem: String?
    @ViewBuilder var actions: () -> Actions

    var body: some View {
        GeometryReader { geo in
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    EyebrowText(text: eyebrow)
                    Text(title)
                        .font(Theme.body(28, weight: .bold))
                        .tracking(-0.03 * 28)
                        // leading-[1.15]; Schibsted Grotesk's own line is ~1.24 em.
                        .lineSpacing(28 * (1.15 - 1.24))
                        .foregroundStyle(Theme.foreground)
                        .fixedSize(horizontal: false, vertical: true)
                    Text(message)
                        .font(Theme.serif(17))
                        // leading-[1.5]
                        .lineSpacing(17 * 0.13)
                        .foregroundStyle(Theme.muted)
                        .fixedSize(horizontal: false, vertical: true)
                    if let problem {
                        Text(problem)
                            .font(Theme.body(14))
                            .lineSpacing(14 * 0.25)
                            .foregroundStyle(Theme.pink)
                            .accessibilityAddTraits(.isStaticText)
                    }
                    HStack(spacing: 10) { actions() }
                        .padding(.top, 2)
                }
                .padding(.horizontal, 32)
                .padding(.top, 60)
                .padding(.bottom, 48)
                .frame(maxWidth: .infinity, minHeight: geo.size.height, alignment: .leading)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Theme.background.ignoresSafeArea())
        .transition(.opacity)
    }
}
