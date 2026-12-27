import SwiftUI

/// The timestamp column shared by the Transcript and Notes tabs: cyan mono, 44 wide, 3 down.
struct SessionStamp: View {
    let text: String
    var body: some View {
        Text(text)
            .font(Theme.mono(12))
            .foregroundStyle(Theme.cyan)
            .frame(width: 44, alignment: .leading)
            .padding(.top, 3)
    }
}

/// The Transcript tab (TranscriptTab.tsx, design handoff v5): a cyan mono timestamp column, the
/// speaker's name over each line, sans 16. Tap a line to hear it; hold it, or use Check/Edit, to
/// correct a word or the speaker. Gaps ("Gap · 1 min 40 · call") sit where they happened.
struct TranscriptTab: View {
    @ObservedObject var model: SessionModel
    @ObservedObject var audio: SessionAudio
    let session: SessionView

    var body: some View {
        let rows = SessionLogic.transcriptRows(lines: session.lines, gaps: session.gaps)
        let listening = audio.playing || audio.current > 0

        VStack(alignment: .leading, spacing: 0) {
            SessionEyebrow(text: "Transcript \u{00B7} \(session.title)")

            if audio.available { player.padding(.top, 16) }

            VStack(spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    switch row {
                    case .gap(_, let label):
                        VStack(spacing: 0) {
                            SessionRule()
                            HStack {
                                SessionEyebrow(text: label, tracking: 0.1)
                                Spacer(minLength: 0)
                            }
                            .padding(.vertical, 14)
                        }
                    case .line(let line, let next):
                        let active = listening && line.t != nil && audio.current >= line.t!
                            && (next == nil || audio.current < next!)
                        TranscriptLine(
                            line: line,
                            highlighted: active || line.id == model.focusLine,
                            quoted: model.quotes.contains { $0.text == line.text && $0.startSeconds == (line.t ?? 0) },
                            onTap: { if let t = line.t { audio.playFrom(t) } },
                            onEdit: {
                                audio.pause()
                                model.editing = SessionEditTarget(line)
                            },
                            onQuote: { Task { await model.saveQuote(line, end: next) } }
                        )
                        .id(line.id)
                    }
                }
                if rows.isEmpty {
                    Text("Nothing was transcribed in this meeting.")
                        .font(Theme.serif(18)).leading(18, 1.5)
                        .foregroundStyle(Theme.lede)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.top, 16)
                }
            }
            .padding(.top, 16)

            if !rows.isEmpty {
                Text("Tap a line to hear it. Hold it to fix a word or the speaker.")
                    .font(Theme.body(13)).leading(13, 1.5)
                    .foregroundStyle(Theme.dim)
                    .padding(.top, 16)
            }

            if let corrected = SessionLogic.correctedWordsLine(session.correctedWords) {
                Text(corrected)
                    .font(Theme.body(13)).leading(13, 1.5)
                    .foregroundStyle(Theme.dim)
                    .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .transition(.opacity)
    }

    private var player: some View {
        let pct = audio.duration > 0 ? min(1, audio.current / audio.duration) : 0
        return HStack(spacing: 12) {
            Button { audio.toggle() } label: {
                Image(systemName: audio.playing ? "pause.fill" : "play.fill")
                    .font(.system(size: 13))
                    .foregroundStyle(Theme.page)
                    .offset(x: audio.playing ? 0 : 1)
                    .frame(width: 36, height: 36)
                    .background(Theme.foreground, in: Circle())
                    .contentShape(Circle().inset(by: -4))
            }
            .sessionPress()
            .accessibilityLabel(audio.playing ? "Pause" : "Play")

            VStack(spacing: 7) {
                GeometryReader { proxy in
                    ZStack(alignment: .leading) {
                        Capsule().fill(SessionStyle.track)
                        Capsule().fill(Theme.cyan).frame(width: proxy.size.width * pct)
                            .animation(.linear(duration: 0.3), value: pct)
                    }
                }
                .frame(height: 4)
                HStack {
                    Text(SessionLogic.formatMoment(audio.current).nonEmpty ?? "00:00")
                    Spacer()
                    Text(SessionLogic.formatMoment(audio.duration).nonEmpty ?? "00:00")
                }
                .font(Theme.mono(12).monospacedDigit())
                .foregroundStyle(Theme.dim)
            }
        }
    }
}

private extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
}

/// One transcript row. The main area plays (tap) or corrects (hold 450 ms); the trailing Check/Edit
/// button corrects.
private struct TranscriptLine: View {
    let line: SessionLine
    let highlighted: Bool
    /// This line is already saved as a quote.
    let quoted: Bool
    let onTap: () -> Void
    let onEdit: () -> Void
    let onQuote: () -> Void

    var body: some View {
        let marker = SessionLogic.lineMarker(line)
        let label = [line.speakerName, marker].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")

        VStack(spacing: 0) {
            SessionRule()
            HStack(alignment: .top, spacing: 4) {
                HStack(alignment: .top, spacing: 12) {
                    SessionStamp(text: SessionLogic.formatMoment(line.t))
                    VStack(alignment: .leading, spacing: 3) {
                        if !label.isEmpty {
                            Text(label).font(Theme.body(12.5, weight: .semibold)).foregroundStyle(Theme.dim)
                        }
                        Text(line.text)
                            .font(Theme.body(16)).leading(16, 1.5)
                            .foregroundStyle(Theme.foreground)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(Rectangle())
                .onTapGesture(perform: onTap)
                .onLongPressGesture(minimumDuration: 0.45) {
                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                    onEdit()
                }
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction(named: SessionLogic.lineAction(line), onEdit)

                Button(action: onQuote) {
                    Image(systemName: "quote.opening")
                        .font(.system(size: 13))
                        .foregroundStyle(quoted ? Theme.cyan : Theme.dim)
                        .frame(width: 36, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(quoted)
                .accessibilityLabel(quoted ? "Saved as a quote" : "Save as a quote")

                Button(action: onEdit) {
                    Text(SessionLogic.lineAction(line).uppercased())
                        .font(Theme.mono(12))
                        .tracking(SessionStyle.tracking(0.08, size: 12))
                        .foregroundStyle(Theme.dim)
                        .padding(.horizontal, 6).padding(.vertical, 4)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .padding(.vertical, 14)
        }
        .background(highlighted ? SessionStyle.hover : (SessionLogic.isFlagged(line) ? SessionStyle.pinkRow : .clear))
    }
}
