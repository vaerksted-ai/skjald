import SwiftUI

/// The top of the Home list while an import runs (frontend/src/components/ImportAudio/ImportProgressRow.tsx):
/// file name, the current step, a bar and Cancel; afterwards the cyan italic "is written up" line.
/// Renders nothing otherwise. Home places it first in its list.
struct ImportProgressRow: View {
    var compact = false
    @ObservedObject private var store = ImportJobStore.shared

    /// `--track` in globals.css.
    private static let track = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.12, lightAlpha: 0.10)

    var body: some View {
        if let job = store.job {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Importing \(job.name)")
                            .font(Theme.body(compact ? 14 : 15, weight: .semibold))
                            .foregroundStyle(Theme.foreground)
                            .lineLimit(1)
                        Text(job.step)
                            .font(Theme.mono(12))
                            .foregroundStyle(Theme.dim)
                            .lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    // 30 pt as drawn; the content shape lifts the hit area to 44.
                    Button { store.cancel() } label: {
                        Text("Cancel")
                            .font(Theme.body(12.5, weight: .semibold))
                            .foregroundStyle(Theme.muted)
                            .padding(.horizontal, 12)
                            .frame(height: 30)
                            .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                            .padding(.vertical, 7)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Self.track)
                        Capsule()
                            .fill(LinearGradient(
                                colors: [Color(hex: 0xFF8A5B), Color(hex: 0xFF4FA3), Color(hex: 0x7A4BFF)],
                                startPoint: .leading, endPoint: .trailing))
                            .frame(width: geo.size.width * CGFloat(job.percent) / 100)
                            .animation(.linear(duration: 0.6), value: job.percent)
                    }
                }
                .frame(height: 3)
                .padding(.top, 10)
                .accessibilityElement()
                .accessibilityLabel("Import progress")
                .accessibilityValue("\(job.percent) percent")
            }
            .padding(.vertical, 14)
            .overlay(alignment: .top) { Rectangle().fill(Theme.rule).frame(height: 1) }
            .accessibilityElement(children: .contain)
            .transition(.opacity.combined(with: .move(edge: .top)))
        } else if let line = store.doneLine {
            Text(line)
                .font(Theme.serif(16).italic())
                .foregroundStyle(Theme.cyan)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 14)
                .overlay(alignment: .top) { Rectangle().fill(Theme.rule).frame(height: 1) }
                .transition(.opacity.combined(with: .move(edge: .top)))
        } else if let notice = store.notice {
            // The web app shows these as toasts; native has no toast, so the row says it.
            VStack(alignment: .leading, spacing: 3) {
                Text(notice.title)
                    .font(Theme.body(compact ? 14 : 15, weight: .semibold))
                    .foregroundStyle(Theme.foreground)
                if let detail = notice.detail {
                    Text(detail).font(Theme.body(12.5)).foregroundStyle(Theme.dim)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 14)
            .overlay(alignment: .top) { Rectangle().fill(Theme.rule).frame(height: 1) }
            .accessibilityElement(children: .combine)
        }
    }
}
