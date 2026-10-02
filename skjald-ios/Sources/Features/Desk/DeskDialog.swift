import SwiftUI

/// Dialogs on iPad (components/ios/presentation.tsx, handoff 15: "Dialogs are centred cards 400-540 px
/// wide, radius 22-24", drawn inside the detail pane over a scrim). On iPhone (`deskPresentation ==
/// .sheet`) the same call is an ordinary `.sheet`, so each screen has one call site for both.
private struct DeskDialogModifier<Card: View>: ViewModifier {
    @Environment(\.deskPresentation) private var presentation
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Binding var isPresented: Bool
    let width: CGFloat
    let chrome: Bool
    let height: CGFloat?
    @ViewBuilder let card: () -> Card

    @ViewBuilder func body(content: Content) -> some View {
        if presentation == .sheet {
            content.sheet(isPresented: $isPresented, content: card)
        } else {
            content
                .overlay { layer }
                .animation(.easeOut(duration: 0.2), value: isPresented)
        }
    }

    @ViewBuilder private var layer: some View {
        if isPresented {
            GeometryReader { geo in
                ZStack {
                    SessionStyle.scrim.ignoresSafeArea().onTapGesture { isPresented = false }
                    Button("Close") { isPresented = false }
                        .keyboardShortcut(.cancelAction).frame(width: 0, height: 0).opacity(0)
                    cardBody(maxHeight: max(240, geo.size.height - 64))
                        .frame(maxWidth: min(width, geo.size.width - 32))
                        .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.97)))
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .accessibilityAddTraits(.isModal)
            .transition(.opacity)
        }
    }

    @ViewBuilder private func cardBody(maxHeight: CGFloat) -> some View {
        if chrome {
            // The sheets' bodies are scroll views, which take whatever height they are given: each
            // dialog says how tall it wants to be.
            card()
                .frame(height: min(maxHeight, height ?? 480))
                .glassSheet(radius: 22)
                .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
                .shadow(color: .black.opacity(0.3), radius: 30, x: 0, y: 20)
        } else {
            card()
        }
    }
}

extension View {
    /// A bottom sheet on iPhone, a centred card on iPad. `chrome: false` when the content draws its own
    /// card (Send does).
    func deskDialog<Card: View>(isPresented: Binding<Bool>, width: CGFloat = 540, height: CGFloat? = nil, chrome: Bool = true,
                                @ViewBuilder content: @escaping () -> Card) -> some View {
        modifier(DeskDialogModifier(isPresented: isPresented, width: width, chrome: chrome, height: height, card: content))
    }

    /// The item form of `deskDialog`.
    func deskDialog<Item: Identifiable, Card: View>(item: Binding<Item?>, width: CGFloat = 540, height: CGFloat? = nil,
                                                    @ViewBuilder content: @escaping (Item) -> Card) -> some View {
        deskDialog(isPresented: Binding(get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } }), width: width, height: height) {
            if let value = item.wrappedValue { content(value) }
        }
    }
}

/// What the keyboard shortcuts hand to the Send dialog (`sendTo` = the default destination, from
/// Cmd+Return), since `AppRouter.Sheet.share` carries only the session.
@MainActor final class DeskSendRequest: ObservableObject {
    static let shared = DeskSendRequest()
    @Published var sendTo: String?
}

/// iPad: the router's sheets as dialogs over the detail pane (Send, Import) or system sheets for the
/// full flows (onboarding, consent, paywall). Home skips them on iPad (`homeSheetHost`).
struct DeskRouterSheets: ViewModifier {
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var send = DeskSendRequest.shared

    private func open(_ match: @escaping (AppRouter.Sheet) -> Bool) -> Binding<Bool> {
        Binding(get: { router.presentedSheet.map(match) ?? false },
                set: { if !$0, router.presentedSheet.map(match) ?? false { router.presentedSheet = nil } })
    }

    func body(content: Content) -> some View {
        content
            .deskDialog(isPresented: open { if case .share = $0 { return true } else { return false } }, width: 300, chrome: false) {
                if case .share(let id)? = router.presentedSheet {
                    DeskSendCard(sessionId: id, sendTo: send.sendTo)
                }
            }
            .deskDialog(isPresented: open { $0 == .importAudio }, width: 540, height: 600) { ImportScreen() }
            .sheet(item: Binding(
                get: {
                    guard let s = router.presentedSheet else { return nil }
                    switch s { case .share, .importAudio: return nil; default: return s }
                },
                set: { router.presentedSheet = $0 }
            )) { SheetContent(sheet: $0) }
            .onChange(of: router.presentedSheet) { if $0 == nil { send.sendTo = nil } }
    }
}

/// Send as the centred 300 pt card (ShareSheet.tsx, `card`).
private struct DeskSendCard: View {
    let sessionId: String
    let sendTo: String?
    var body: some View {
        ShareSheetScreen(sessionId: sessionId, sendTo: sendTo, popover: true)
    }
}

/// Home's own sheets and Send popover: iPhone only. On iPad `DeskShell` presents them over the pane.
struct HomeSheetHost: ViewModifier {
    @Environment(\.deskLayout) private var deskLayout
    @EnvironmentObject private var router: AppRouter

    @ViewBuilder func body(content: Content) -> some View {
        if deskLayout {
            content
        } else {
            content
                .sheetsExceptShare($router.presentedSheet)
                .sharePopoverHost()
        }
    }
}

extension View {
    func homeSheetHost() -> some View { modifier(HomeSheetHost()) }
}
