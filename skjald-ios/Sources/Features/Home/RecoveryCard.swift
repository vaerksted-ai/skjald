import SwiftUI

/// "Your recording was recovered" (design handoff v5.1, Recovery > Crash; web: TranscriptRecovery.tsx).
/// Shown at the top of Home when a recording was cut short and its audio is still on disk: one next
/// step, "Write it up", and "Discard". With several, it handles the oldest and says how many more
/// wait. The copy is the web's, word for word. Added by the recording-completeness stream.
struct RecoveryCard: View {
    @ObservedObject var model: RecoveryModel
    @State private var confirmDiscard = false

    var body: some View {
        if let take = model.current {
            VStack(alignment: .leading, spacing: 0) {
                Eyebrow("Recovered", color: Theme.pink)
                Text("Your recording was recovered")
                    .font(Theme.body(22, weight: .bold)).tracking(-0.02 * 22).foregroundStyle(Theme.foreground)
                    .padding(.top, 12)
                Text(RecoveryModel.message(take, more: model.more))
                    .font(Theme.body(15)).lineSpacing(15 * 0.5).foregroundStyle(Theme.muted)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 8)
                if let error = model.error {
                    Text(error).font(Theme.body(14)).foregroundStyle(Theme.pink).padding(.top, 12)
                }
                HStack(spacing: 10) {
                    Button { Task { await model.writeItUp() } } label: {
                        Text(model.busy == .write ? "Writing it up…" : "Write it up")
                            .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.onSunset)
                            .frame(maxWidth: .infinity).frame(minHeight: 44)
                            .background(Theme.sunsetDeep, in: Capsule())
                            .sunsetRim()
                    }
                    .buttonStyle(PressStyle())
                    Button { confirmDiscard = true } label: {
                        Text("Discard")
                            .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                            .frame(maxWidth: .infinity).frame(minHeight: 44)
                            .overlay { Capsule().strokeBorder(Theme.rule, lineWidth: Theme.halfHairline) }
                    }
                    .buttonStyle(PressStyle())
                }
                .disabled(model.busy != nil)
                .opacity(model.busy != nil ? 0.5 : 1)
                .padding(.top, 20)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(22)
            .glass(radius: 22)
            .padding(.top, 16)
            .fadeInOnAppear()
            .accessibilityElement(children: .contain)
            .alert("Discard this recording? This cannot be undone.", isPresented: $confirmDiscard) {
                Button("Discard", role: .destructive) { Task { await model.discard() } }
                Button("Cancel", role: .cancel) {}
            }
        }
    }
}
