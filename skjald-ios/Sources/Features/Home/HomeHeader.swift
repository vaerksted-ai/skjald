import SwiftUI

/// Home's top bar (design handoff v5, iPhone "Home"): the wordmark with its mark, a search icon, the import
/// button and the settings button. Search opens an inline field that replaces the wordmark; Cancel (cyan)
/// closes it. It overlays the list on a scroll-edge fade; the list scrolls underneath it.
/// (components/ios/home/IosHomeHeader.tsx)
struct HomeHeader: View {
    @EnvironmentObject private var model: HomeModel
    @EnvironmentObject private var router: AppRouter
    @EnvironmentObject private var store: TimelineStore
    let sessionCount: Int
    let topInset: CGFloat

    var body: some View {
        // px-7 (28), pb-2 (8), pt = safe-area top + 14.
        // The fade is the header's background, not a sibling: a gradient is greedy, so in a ZStack it
        // stretched the header over the whole screen and washed the list out.
        headerRow
            .denseTypeSize()
            .background(alignment: .top) {
                // The fade runs a little past the header (-bottom-5) so the list has faded out by the
                // time it is no longer covered; it sits under the status bar and under the controls.
                ScrollEdgeFade(edge: .top)
                    .padding(.bottom, -20)
                    .ignoresSafeArea(edges: .top)
            }
    }

    private var headerRow: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                if model.search != nil {
                    HomeSearchField(sessionCount: sessionCount)
                } else {
                    Wordmark(size: 34)
                        #if DEBUG
                        // Debug-only sample-data menu (press and hold the wordmark).
                        .contextMenu {
                            Button("Load sample sessions") { Task { await store.loadSampleSessions() } }
                            Button("Clear all sessions", role: .destructive) { Task { await store.clearSessions() } }
                        }
                        #endif
                    Spacer(minLength: 0)
                    HStack(spacing: 6) {
                        SearchIconButton { model.search = "" }
                        GlassIconButton(accessibilityLabel: "Import a recording") {
                            router.presentedSheet = .importAudio
                        } label: {
                            Icon(UploadGlyph(), size: 18, strokeWidth: 1.9).foregroundStyle(Theme.cyan)
                        }
                        GlassIconButton(accessibilityLabel: "Settings") {
                            router.push(.settings)
                        } label: {
                            Icon(SlidersGlyph(), size: 18, strokeWidth: 1.9).foregroundStyle(Theme.foreground)
                        }
                    }
                }
            }
            .frame(minHeight: 44)
            .padding(.horizontal, 28)
            .padding(.top, topInset + 14)
            .padding(.bottom, 8)
            // One quiet line when sync is stuck (T-28): nothing at all while sync is off.
            SyncQuietLine().padding(.horizontal, 28)
        }
    }
}

/// `text-ink-muted` 44 pt search button (turns cyan on hover on the web; here, when pressed).
private struct SearchIconButton: View {
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Icon(SearchGlyph(), size: 18, strokeWidth: 2)
                .foregroundStyle(Theme.muted)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle(scale: 0.97))
        .accessibilityLabel("Search")
    }
}

/// The inline search field (design handoff v5): it takes the title's place, cyan on cyan-fill, with
/// Cancel beside it. (HomeSearchField.tsx)
struct HomeSearchField: View {
    @EnvironmentObject private var model: HomeModel
    let sessionCount: Int
    @FocusState private var focused: Bool

    private var placeholder: String { "Search \(sessionCount) \(sessionCount == 1 ? "meeting" : "meetings")" }

    var body: some View {
        HStack(spacing: 10) {
            HStack(spacing: 9) {
                Icon(SearchGlyph(), size: 15, strokeWidth: 2).foregroundStyle(Theme.cyan)
                TextField("", text: Binding(get: { model.search ?? "" }, set: { model.search = $0 }),
                          prompt: Text(placeholder).foregroundColor(Theme.dim))
                    .font(Theme.body(16))
                    .foregroundStyle(Theme.foreground)
                    .tint(Theme.cyan)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.search)
                    .focused($focused)
                    .accessibilityLabel(placeholder)
            }
            .padding(.horizontal, 13)
            .frame(minHeight: 44)
            .background(Theme.cyanFill, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Theme.cyanBorder, lineWidth: Theme.halfHairline) }
            .fadeInOnAppear()

            Button { model.search = nil } label: {
                Text("Cancel")
                    .font(Theme.body(15, weight: .semibold))
                    .foregroundStyle(Theme.cyan)
                    .padding(.horizontal, 4)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressStyle(scale: 1, dimsTo: 0.55))
        }
        .onAppear { focused = true }
    }
}
