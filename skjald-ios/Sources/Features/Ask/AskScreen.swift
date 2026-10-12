import SwiftUI

/// Ask a question of one session (or all of them). Owned by the intelligence workstream.
///
/// The web has no standalone Ask screen: Ask is the glass bar at the foot of the session screen
/// (`AskBar`), which the session workstream mounts over its tabs. This route hosts the same bar
/// on its own, for `Route.ask`, so one session or every kept session can be asked from anywhere.
/// Nothing here is redesigned: it is the web's bar and card on the page background.
struct AskScreen: View {
    @EnvironmentObject private var router: AppRouter
    let sessionId: String?
    /// A question handed over by Home search; in the field, not asked.
    @State private var prefill: String?

    var body: some View {
        ZStack(alignment: .bottom) {
            Theme.background.ignoresSafeArea()
            AskBar(meetingId: sessionId, prefill: prefill) { citation in
                // A citation opens the transcript at that line. `Route` is fixed, so this opens the
                // cited session; landing on the line itself is the session screen's to add.
                router.push(.session(id: citation.meetingId))
            }
        }
        .onAppear { if let handed = AskPrefill.shared.take() { prefill = handed } }
        .navigationTitle(sessionId == nil ? "Ask" : "Ask this meeting")
        .navigationBarTitleDisplayMode(.inline)
    }
}
