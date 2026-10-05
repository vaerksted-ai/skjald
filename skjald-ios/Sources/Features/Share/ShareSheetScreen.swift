import SwiftUI

extension ShareDestination: DestinationInfo {}

/// Send (design handoff v5, "Send popover"; frontend/src/components/session/ShareContent.tsx and
/// ShareSheet.tsx). What it holds is the same on every device: Mail, the person's own destinations
/// by name, PDF, Word and Copy. One tap sends and closes; the answer arrives as a toast
/// (`ShareToastCenter`, shown by `.shareToastHost()` at the app root). Notion and Slack are not
/// built in: they show up here only as webhook destinations the person named so, and otherwise the
/// last row leads to where destinations are added.
///
/// Presented by `AppRouter.Sheet.share(sessionId:)`. The web draws this as a 240 pt glass popover at
/// the top right of the phone; here it is a native sheet sized to its rows (Router presents sheets,
/// not popovers), with the same rows, copy and type.
struct ShareSheetScreen: View {
    let sessionId: String
    /// Sends straight to this destination once the rows have loaded (the desktop's ⌘↩ "send to default").
    var sendTo: String? = nil
    /// True when `SharePopoverHost` draws it: a 240 pt glass card at the top right with no scrim, as
    /// the web's ShareSheet does on iPhone. False keeps the bottom sheet (`SheetContent`).
    var popover = false

    @EnvironmentObject private var router: AppRouter
    @EnvironmentObject private var store: TimelineStore

    /// The enabled destinations; nil while loading.
    @State private var destinations: [ShareDestination]?
    @State private var hasConsent = false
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
                if let destinations, ShareRows.offersAddDestination(destinations) {
                    SendRowButton(label: "Add a destination", sub: "", subMaxWidth: 0, tint: Theme.cyan) { addDestination() }
                }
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
        .modifier(ShareSurface(popover: popover, detent: max(measured.height + 20 + 12, 120)))
        .task { await load() }
    }

    // MARK: Actions

    private func load() async {
        let core: SkjaldCore
        do {
            core = try await store.coreHandle()
        } catch {
            ShareToastCenter.shared.show("The destinations could not be loaded: \(ShareActions.message(of: error))", .problem)
            destinations = []
            return
        }
        var enabled: [ShareDestination] = []
        do {
            enabled = try await core.shareListDestinations().filter(\.enabled)
        } catch {
            ShareToastCenter.shared.show("The destinations could not be loaded: \(ShareActions.message(of: error))", .problem)
        }
        hasConsent = (try? await core.shareHasConsent(meetingId: sessionId)) ?? false
        destinations = enabled

        if let direct = enabled.first(where: { $0.id == sendTo }) {
            press(ShareRows.destinationRow(direct))
        }
    }

    /// Closes the sheet and sends; the toast carries the answer.
    private func press(_ row: SendRow) {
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
                        .foregroundStyle(Theme.dim)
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

/// The sheet's presentation (grabber, detent, glass) or, as a popover, the card itself.
private struct ShareSurface: ViewModifier {
    /// iPad draws Send as a centred 300 pt card (ShareSheet.tsx `card`), iPhone as the 240 pt popover.
    @Environment(\.deskPresentation) private var presentation
    let popover: Bool
    let detent: CGFloat

    func body(content: Content) -> some View {
        if popover {
            content
                .frame(width: presentation == .dialog ? 300 : 240) // `w-[240px]`, card `w-[300px]`
                .glassSheet(radius: 22)
                .shadow(color: .black.opacity(0.25), radius: 20, x: 0, y: 10)
        } else {
            content
                .frame(maxHeight: .infinity, alignment: .top)
                .padding(.top, 20) // room for the grabber
                .presentationDetents([.height(detent)])
                .presentationDragIndicator(.visible)
                .presentationCornerRadius(22) // `rounded-[22px]`, the Send surface's radius
                .presentationBackground {
                    ZStack {
                        Rectangle().fill(.regularMaterial)
                        ShareStyle.sheetFill
                    }
                }
        }
    }
}

/// Send on iPhone as the web draws it (ShareSheet.tsx): a glass popover at the top right (top
/// `max(108, safe top + 52)`, right 16) with no scrim; a tap anywhere else closes it. Mounted once
/// over the navigation stack in Home; `AppRouter.Sheet.share` drives it.
struct SharePopoverHost: ViewModifier {
    @EnvironmentObject private var router: AppRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var sessionId: String? {
        if case .share(let id) = router.presentedSheet { return id }
        return nil
    }

    func body(content: Content) -> some View {
        content.overlay {
            GeometryReader { geo in
                if let id = sessionId {
                    ZStack(alignment: .topTrailing) {
                        Color.black.opacity(0.001)
                            .ignoresSafeArea()
                            .onTapGesture { router.presentedSheet = nil }
                        ShareSheetScreen(sessionId: id, popover: true)
                            .padding(.trailing, 16)
                            .padding(.top, max(108, geo.safeAreaInsets.top + 52))
                            .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.96, anchor: .topTrailing)))
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                    .ignoresSafeArea()
                    .accessibilityAddTraits(.isModal)
                }
            }
            .animation(.easeOut(duration: 0.2), value: sessionId)
        }
    }
}

extension View {
    func sharePopoverHost() -> some View { modifier(SharePopoverHost()) }

    /// A sheet binding that leaves out Send, which `sharePopoverHost` draws.
    func sheetsExceptShare(_ item: Binding<AppRouter.Sheet?>) -> some View {
        sheet(item: Binding(
            get: { if case .share = item.wrappedValue { return nil } else { return item.wrappedValue } },
            set: { item.wrappedValue = $0 }
        )) { SheetContent(sheet: $0) }
    }
}
