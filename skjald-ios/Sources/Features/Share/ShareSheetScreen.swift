import SwiftUI

extension ShareDestination: DestinationInfo {
    var sendFailed: Bool { lastResult.map { !$0.ok } ?? false }
}

/// Send (design handoff v5, "Send popover"; frontend/src/components/session/ShareContent.tsx and
/// ShareSheet.tsx). What it holds is the same on every device: Mail, the person's own destinations
/// by name, PDF, Word and Copy. One tap sends and closes; the answer arrives as a toast
/// (`ShareToastCenter`, shown by `.shareToastHost()` at the app root). Notion and Slack are not
/// built in: they show up here only as webhook destinations the person named so, and otherwise the
/// last row leads to where destinations are added.
///
/// Presented by `AppRouter.Sheet.share(sessionId:)`. On iPhone it is a bottom sheet sized to its rows,
/// within reach of the thumb (the web's top-right popover was the farthest point from it). On iPad it
/// is the centred 300 pt card (`card: true`, drawn by `DeskRouterSheets`).
///
/// A row for a destination does not send at once: the toast offers Undo for five seconds first
/// (`ShareActions`). Mail, PDF, Word and Copy are immediate.
struct ShareSheetScreen: View {
    let sessionId: String
    /// Sends straight to this destination once the rows have loaded (the desktop's ⌘↩ "send to default").
    var sendTo: String? = nil
    /// True when the iPad desk draws it as a centred 300 pt glass card. False is the bottom sheet
    /// (`SheetContent`).
    var card = false

    @EnvironmentObject private var router: AppRouter
    @EnvironmentObject private var store: TimelineStore

    /// The enabled destinations; nil while loading.
    @State private var destinations: [ShareDestination]?
    @State private var hasConsent = false
    /// Professional use is on and the write-up is still a Draft: a send asks once first.
    @State private var needsReview = false
    @State private var askedAbout: SendRow?
    @State private var measured = Measured(height: 0, width: 0)

    private var rows: [SendRow]? {
        destinations.map { ShareRows.sendRows($0, hasConsent: hasConsent) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let rows {
                // `role="group" aria-label="Send to"`
                ForEach(rows) { row in
                    SendRowButton(label: row.label, sub: row.sub, subMaxWidth: measured.width * 0.45) { press(row) }
                }
                // Always offered: it says what can be added, since Notion and Slack are not built in.
                SendRowButton(label: ShareRows.addDestinationLabel, sub: "", subMaxWidth: 0, tint: Theme.cyan) { addDestination() }
            } else {
                Text("One moment…")
                    .font(Theme.body(13))
                    .foregroundStyle(Theme.dim)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 12)
            }
        }
        .padding(8) // `p-2`
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            GeometryReader { proxy in
                Color.clear.preference(
                    key: MeasuredKey.self,
                    value: Measured(height: proxy.size.height + proxy.safeAreaInsets.bottom, width: proxy.size.width - 16))
            }
        )
        .onPreferenceChange(MeasuredKey.self) { measured = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Send to")
        .modifier(ShareSurface(card: card, detent: max(measured.height + 12 + 12, 120)))
        .task { await load() }
        .alert("This write-up is still a draft", isPresented: Binding(get: { askedAbout != nil }, set: { if !$0 { askedAbout = nil } }), presenting: askedAbout) { row in
            Button("Send anyway") { send(row) }
            Button("Mark reviewed and send") {
                Task {
                    _ = try? await store.coreHandle().setMeetingReviewed(meetingId: sessionId, reviewed: true)
                    send(row)
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("Nobody has marked it as reviewed yet. Send it as it is?")
        }
    }

    // MARK: Actions

    private func load() async {
        let core: SkjaldCore
        do {
            core = try await store.coreHandle()
        } catch {
            diagNote(category: "share", message: "the destinations could not be loaded: \(ShareActions.message(of: error))")
            ShareToastCenter.shared.show("The destinations could not be loaded\(FailureText.after(ShareActions.message(of: error)))", .problem)
            destinations = []
            return
        }
        var enabled: [ShareDestination] = []
        do {
            enabled = try await core.shareListDestinations().filter(\.enabled)
        } catch {
            diagNote(category: "share", message: "the destinations could not be loaded: \(ShareActions.message(of: error))")
            ShareToastCenter.shared.show("The destinations could not be loaded\(FailureText.after(ShareActions.message(of: error)))", .problem)
        }
        hasConsent = (try? await core.shareHasConsent(meetingId: sessionId)) ?? false
        needsReview = await core.meetingNeedsReview(meetingId: sessionId)
        // Webhooks and integrations need a Cloud plan: without one the destinations are not rows. Mail, PDF, Word and Copy stay.
        if !(await CloudAccess.hasPlan(core: core)) { enabled = [] }
        destinations = enabled

        if let direct = enabled.first(where: { $0.id == sendTo }) {
            press(ShareRows.destinationRow(direct))
        }
    }

    /// A press asks once if the write-up is a Draft (Professional use); otherwise it sends.
    private func press(_ row: SendRow) {
        if needsReview {
            askedAbout = row
        } else {
            send(row)
        }
    }

    /// Closes the sheet and sends (a destination after its Undo window); the toast carries the answer.
    private func send(_ row: SendRow) {
        UISelectionFeedbackGenerator().selectionChanged()
        router.presentedSheet = nil
        let store = store
        ShareActions.shared.press(row, meetingId: sessionId) { try await store.coreHandle() }
    }

    /// `router.push('/settings/destinations')` after closing.
    private func addDestination() {
        router.presentedSheet = nil
        router.push(.settingsPage("destinations"))
    }
}

private struct Measured: Equatable {
    var height: CGFloat
    var width: CGFloat
}

private struct MeasuredKey: PreferenceKey {
    static var defaultValue = Measured(height: 0, width: 0)
    static func reduce(value: inout Measured, nextValue: () -> Measured) { value = nextValue() }
}

/// One row (`rowClass` in ShareContent.tsx): min 44 pt tall, 12 x 11 padding, radius 14, 14.5 semibold,
/// the note in mono 12 with .06em tracking at most 45% of the row; pressed it takes the hover fill and
/// shrinks to .97 (`press`, off under Reduce Motion).
private struct SendRowButton: View {
    let label: String
    let sub: String
    let subMaxWidth: CGFloat
    var tint: Color = Theme.foreground
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Text(label)
                    .font(Theme.body(14.5, weight: .semibold))
                    .foregroundStyle(tint)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if !sub.isEmpty {
                    Text(sub)
                        .font(Theme.mono(12))
                        .tracking(0.72) // .06em at 12 pt
                        .foregroundStyle(sub == ShareRows.failedNote ? Theme.pink : Theme.dim)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(maxWidth: subMaxWidth > 0 ? subMaxWidth : nil, alignment: .trailing)
                }
            }
        }
        .buttonStyle(SendRowStyle())
        .accessibilityLabel(sub.isEmpty ? label : "\(label), \(sub)")
    }
}

private struct SendRowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Pressable(configuration: configuration)
    }

    private struct Pressable: View {
        let configuration: Configuration
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
            configuration.label
                .padding(.horizontal, 12)
                .padding(.vertical, 11)
                .frame(minHeight: 44)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(shape.fill(configuration.isPressed ? ShareStyle.hover : Color.clear))
                .contentShape(shape)
                .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
                .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
        }
    }
}

/// The sheet's presentation (grabber, detent, glass) or, on iPad, the card itself.
private struct ShareSurface: ViewModifier {
    let card: Bool
    let detent: CGFloat

    func body(content: Content) -> some View {
        if card {
            content
                .frame(width: 300) // ShareSheet.tsx `card`
                .glassSheet(radius: 22)
                .shadow(color: .black.opacity(0.25), radius: 20, x: 0, y: 10)
        } else {
            // A floating card: inset 12 pt left, right and bottom, radius 22; the system sheet behind it is clear.
            content
                .glassSheet(radius: 22)
                .shadow(color: .black.opacity(0.25), radius: 20, x: 0, y: 10)
                .padding(.horizontal, 12)
                .padding(.bottom, 12)
                .frame(maxHeight: .infinity, alignment: .bottom)
                .presentationDetents([.height(detent)])
                .presentationDragIndicator(.hidden)
                .presentationCornerRadius(22)
                .presentationBackground(Color.clear)
        }
    }
}
