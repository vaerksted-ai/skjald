import SwiftUI

/// The confirmation after a send (design handoff v5; frontend/src/components/session/sendToast.tsx):
/// a sunset pill at the top, 2.2 s. A problem is a glass pill with pink text instead, since sunset
/// is the primary action's colour. `pending` stays until the next call replaces it (one toast at a
/// time). It outlives the Send sheet, which has closed by the time a webhook answers.
///
/// `showUndo` is the one interactive toast: a message and an Undo button, for `ShareRows.undoSeconds`.
/// Undo runs the closure; when the time runs out the toast goes and `onExpire` runs instead.
@MainActor
final class ShareToastCenter: ObservableObject {
    static let shared = ShareToastCenter()

    enum Kind { case ok, problem, pending }

    struct Toast: Equatable {
        let id: UUID
        let message: String
        let kind: Kind
        /// The button's label; nil for a plain toast.
        var actionLabel: String? = nil
    }

    @Published private(set) var current: Toast?
    private var dismissal: Task<Void, Never>?
    private var action: (() -> Void)?
    private var expire: ((_ replaced: Bool) -> Void)?

    func show(_ message: String, _ kind: Kind = .ok) {
        dismissal?.cancel()
        action = nil
        let superseded = expire
        expire = nil
        let toast = Toast(id: UUID(), message: message, kind: kind)
        current = toast
        UIAccessibility.post(notification: .announcement, argument: message)
        // An Undo toast that another toast pushes aside is over: the held send goes out.
        superseded?(true)
        guard kind != .pending else { return }
        let seconds = kind == .problem ? ShareRows.problemToastSeconds : ShareRows.toastSeconds
        dismissal = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
            guard !Task.isCancelled, let self, self.current?.id == toast.id else { return }
            self.current = nil
        }
    }

    /// A toast with an Undo button. `onUndo` runs if it is pressed. `onExpire` runs when `seconds` pass
    /// without it (`replaced` false), or when another toast pushes this one aside (`replaced` true), so a
    /// held send is never lost.
    func showUndo(_ message: String, seconds: Double = ShareRows.undoSeconds, onUndo: @escaping () -> Void,
                  onExpire: @escaping (_ replaced: Bool) -> Void) {
        dismissal?.cancel()
        let superseded = expire
        let toast = Toast(id: UUID(), message: message, kind: .ok, actionLabel: "Undo")
        current = toast
        action = onUndo
        expire = onExpire
        superseded?(true)
        // VoiceOver gets the offer in the announcement as well as on the button.
        UIAccessibility.post(notification: .announcement, argument: "\(message). Undo is available for \(Int(seconds)) seconds.")
        dismissal = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
            guard !Task.isCancelled, let self, self.current?.id == toast.id else { return }
            self.current = nil
            self.action = nil
            self.expire = nil
            onExpire(false)
        }
    }

    /// The toast's button was pressed.
    func performAction() {
        guard let run = action else { return }
        dismissal?.cancel()
        action = nil
        expire = nil
        current = nil
        run()
    }
}

private struct ShareToastPill: View {
    let toast: ShareToastCenter.Toast
    let onAction: () -> Void

    var body: some View {
        if let label = toast.actionLabel {
            // The interactive toast: the sunset message pill and, 8 pt to its right, a separate glass Undo pill.
            HStack(spacing: 8) {
                Text(toast.message)
                    .font(Theme.body(14, weight: .semibold))
                    .foregroundStyle(Color.white)
                    .padding(.horizontal, 18)
                    .padding(.vertical, 10)
                    .background(Capsule().fill(Theme.sunsetDeep))
                    .shadow(color: Color(hex: 0xFF4FA3, alpha: 0.35), radius: 15, x: 0, y: 10)
                Button(action: onAction) {
                    Text(label)
                        .font(Theme.body(14, weight: .semibold))
                        .foregroundStyle(Theme.foreground)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 10)
                        .background(Capsule().fill(Theme.glass))
                        .overlay(Capsule().strokeBorder(ShareStyle.glassBorder, lineWidth: 0.5))
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Undo")
                .accessibilityHint(toast.message)
            }
            .accessibilityElement(children: .contain)
        } else {
            plain
        }
    }

    @ViewBuilder private var plain: some View {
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
                .background(Capsule().fill(Theme.sunsetDeep))
                .shadow(color: Color(hex: 0xFF4FA3, alpha: 0.35), radius: 15, x: 0, y: 10)
        }
    }
}

/// Shows the toast at the top centre of whatever it is applied to. Apply it once, at the app's root
/// (above the navigation stack and its sheets): `.shareToastHost()`.
struct ShareToastHost: ViewModifier {
    @ObservedObject private var center = ShareToastCenter.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.overlay(alignment: .top) {
            GeometryReader { geo in
            if let toast = center.current {
                let interactive = toast.actionLabel != nil
                ShareToastPill(toast: toast, onAction: { center.performAction() })
                    .padding(.horizontal, 16)
                    // The prototype's 120 pt from the top of the screen (the safe area is part of it).
                    .padding(.top, max(16, 120 - geo.safeAreaInsets.top))
                    .frame(maxWidth: .infinity)
                    .id(toast.id)
                    // `animate-rise`: .25 s, from 14 pt below and transparent (a fade under Reduce Motion).
                    .transition(reduceMotion ? .opacity : .offset(y: 14).combined(with: .opacity))
                    // A plain toast is only read out; the Undo toast keeps its button reachable.
                    .modifier(ToastAccessibility(interactive: interactive, message: toast.message))
            }
            }
            .allowsHitTesting(center.current?.actionLabel != nil)
        }
        .animation(.easeOut(duration: 0.25), value: center.current)
    }
}

private struct ToastAccessibility: ViewModifier {
    let interactive: Bool
    let message: String

    @ViewBuilder func body(content: Content) -> some View {
        if interactive {
            content
        } else {
            content
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(message)
                .accessibilityAddTraits(.updatesFrequently)
                .allowsHitTesting(false)
        }
    }
}

extension View {
    func shareToastHost() -> some View { modifier(ShareToastHost()) }
}
