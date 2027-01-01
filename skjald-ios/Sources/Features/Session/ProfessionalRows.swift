import SwiftUI

/// What Settings > Professional use adds under the title: the person or case the meeting is filed under, and
/// whether the write-up has been read through (Draft or Reviewed). Shown only while the switch is on.
struct ProfessionalRows: View {
    @ObservedObject var model: SessionModel
    let session: SessionView

    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: "folder")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(Theme.dim)
                    .accessibilityHidden(true)
                TextField("Person or case", text: $draft)
                    .font(Theme.body(15))
                    .foregroundStyle(Theme.foreground)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit { focused = false }
                    .onChange(of: focused) { isFocused in
                        if !isFocused { Task { await model.setSubject(draft) } }
                    }
                    .accessibilityLabel("Person or case")
            }
            .frame(minHeight: 44)
            reviewButton
            sensitiveButton
        }
        .onAppear { draft = session.subject ?? "" }
        // The field follows the stored value once it has been saved or the meeting is reloaded.
        .onChange(of: session.subject) { value in
            if !focused { draft = value ?? "" }
        }
    }

    private var reviewed: Bool { session.reviewedAt != nil }

    private var sensitive: Bool { session.sensitive }

    private var sensitiveButton: some View {
        Button {
            Task { await model.setSensitive(!sensitive) }
        } label: {
            HStack(spacing: 8) {
                Image(systemName: sensitive ? "lock.fill" : "lock.open")
                Text(sensitive ? "Sensitive" : "Not sensitive")
                    .font(Theme.body(14, weight: .semibold))
                Text(sensitive ? "Tap to show the title again" : "Tap to hide the title and ask for Face ID")
                    .font(Theme.body(13))
                    .foregroundStyle(Theme.dim)
                    .lineLimit(1)
            }
            .foregroundStyle(sensitive ? Theme.cyan : Theme.foreground)
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .sessionGlass(Capsule())
        }
        .sessionPress()
        .accessibilityLabel(sensitive ? "Sensitive. Show the title again" : "Not sensitive. Mark as sensitive")
    }

    private var reviewButton: some View {
        Button {
            Task { await model.setReviewed(!reviewed) }
        } label: {
            HStack(spacing: 8) {
                Image(systemName: reviewed ? "checkmark.circle.fill" : "circle.dashed")
                Text(reviewed ? "Reviewed" : "Draft")
                    .font(Theme.body(14, weight: .semibold))
                Text(reviewed ? "Tap to mark as draft" : "Tap when you have read it through")
                    .font(Theme.body(13))
                    .foregroundStyle(Theme.dim)
                    .lineLimit(1)
            }
            .foregroundStyle(reviewed ? Theme.cyan : Theme.foreground)
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .sessionGlass(Capsule())
        }
        .sessionPress()
        .accessibilityLabel(reviewed ? "Reviewed. Mark as draft" : "Draft. Mark as reviewed")
    }
}
