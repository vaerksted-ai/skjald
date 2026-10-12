import SwiftUI

/// The Notes tab (NotesTab.tsx, design handoff v5): the transcript's layout, with "You" as the
/// speaker. Notes typed during the recording carry their moment; one added afterwards has none. The
/// field at the foot adds a note to the meeting.
struct NotesTab: View {
    @ObservedObject var model: SessionModel
    let session: SessionView

    @State private var draft = ""
    @FocusState private var focused: Bool

    /// Headers and dense rows stop growing at accessibility2 (T-04).
    var body: some View { baseBody.denseTypeSize() }
    @ViewBuilder private var baseBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            SessionEyebrow(text: "Notes \u{00B7} \(session.title)")

            VStack(spacing: 0) {
                ForEach(Array(session.notes.enumerated()), id: \.offset) { _, note in
                    VStack(spacing: 0) {
                        SessionRule()
                        HStack(alignment: .top, spacing: 12) {
                            SessionStamp(text: SessionLogic.formatMoment(note.t))
                            VStack(alignment: .leading, spacing: 3) {
                                Text("You").font(Theme.body(12.5, weight: .semibold)).foregroundStyle(Theme.dim)
                                Text(note.text)
                                    .font(Theme.body(16)).leading(16, 1.5)
                                    .foregroundStyle(Theme.foreground)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .padding(.vertical, 14)
                    }
                }
                if session.notes.isEmpty {
                    VStack(spacing: 0) {
                        SessionRule()
                        Text("No notes on this one. Next time, tap the lines icon while recording.")
                            .font(Theme.serif(18)).leading(18, 1.5)
                            .foregroundStyle(Theme.lede)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.top, 16)
                    }
                }
            }
            .padding(.top, 16)

            VStack(spacing: 0) {
                SessionRule()
                AdaptiveStack(spacing: 8) {
                    TextField("", text: $draft, prompt: Text("Add a note").foregroundColor(Theme.dim))
                        .focused($focused)
                        .submitLabel(.done)
                        .onSubmit { add() }
                        .font(Theme.body(16))
                        .foregroundStyle(Theme.foreground)
                        .accessibilityLabel("Add a note")
                    Button(action: add) {
                        Image(systemName: "arrow.right")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Theme.cyan)
                            .frame(width: 32, height: 32)
                            .overlay(Circle().strokeBorder(Theme.border, lineWidth: 0.5))
                            .contentShape(Circle().inset(by: -6))
                    }
                    .sessionPress()
                    .disabled(draft.trimmingCharacters(in: .whitespaces).isEmpty)
                    .opacity(draft.trimmingCharacters(in: .whitespaces).isEmpty ? 0.4 : 1)
                    .accessibilityLabel("Save the note")
                }
                .frame(minHeight: 44)
                .padding(.top, 12)
            }
            .padding(.top, 16)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .transition(.opacity)
    }

    private func add() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        Task {
            if await model.addNote(text) { draft = "" }
        }
    }
}
