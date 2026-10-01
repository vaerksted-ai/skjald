import SwiftUI

/// The confirmation after a send (design handoff v5; frontend/src/components/session/sendToast.tsx):
/// a sunset pill at the top, 2.2 s. A problem is a glass pill with pink text instead, since sunset
/// is the primary action's colour. `pending` stays until the next call replaces it (one toast at a
/// time). It outlives the Send sheet, which has closed by the time a webhook answers.
@MainActor
final class ShareToastCenter: ObservableObject {
    static let shared = ShareToastCenter()

    enum Kind { case ok, problem, pending }

    struct Toast: Equatable {
        let id: UUID
        let message: String
        let kind: Kind
    }

    @Published private(set) var current: Toast?
    private var dismissal: Task<Void, Never>?

    func show(_ message: String, _ kind: Kind = .ok) {
        dismissal?.cancel()
        let toast = Toast(id: UUID(), message: message, kind: kind)
        current = toast
        UIAccessibility.post(notification: .announcement, argument: message)
        guard kind != .pending else { return }
        dismissal = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(ShareRows.toastSeconds * 1_000_000_000))
            guard !Task.isCancelled, let self, self.current?.id == toast.id else { return }
            self.current = nil
        }
    }
}

private struct ShareToastPill: View {
    let toast: ShareToastCenter.Toast

    var body: some View {
        let text = Text(toast.message)
            .font(Theme.body(14, weight: .semibold))
            .multilineTextAlignment(.center)
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
        switch toast.kind {
        case .problem:
            // `glass text-pink`
            text.foregroundStyle(Theme.pink)
                .background(Capsule().fill(Theme.glass))
                .overlay(Capsule().strokeBorder(ShareStyle.glassBorder, lineWidth: 0.5))
        case .ok, .pending:
            // `bg-sunset text-on-sunset shadow-pill`
            text.foregroundStyle(Color.white)
                .background(Capsule().fill(Theme.sunset))
                .shadow(color: Color(hex: 0xFF4FA3, alpha: 0.35), radius: 15, x: 0, y: 10)
        }
    }
}

/// Shows the toast at the top centre of whatever it is applied to. Apply it once, at the app's root
/// (above the navigation stack and its sheets): `.shareToastHost()`.
struct ShareToastHost: ViewModifier {
    @ObservedObject private var center = ShareToastCenter.shared

    func body(content: Content) -> some View {
        content.overlay(alignment: .top) {
            if let toast = center.current {
                ShareToastPill(toast: toast)
                    .padding(.horizontal, 16)
                    .padding(.top, 16)
                    .id(toast.id)
                    // `animate-rise`: .25 s, from 14 pt below and transparent.
                    .transition(.offset(y: 14).combined(with: .opacity))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(toast.message)
                    .accessibilityAddTraits(.updatesFrequently)
                    .allowsHitTesting(false)
            }
        }
        .animation(.easeOut(duration: 0.25), value: center.current)
    }
}

extension View {
    func shareToastHost() -> some View { modifier(ShareToastHost()) }
}
