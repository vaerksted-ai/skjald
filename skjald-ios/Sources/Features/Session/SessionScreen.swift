import SwiftUI

/// A session: Outcome, Transcript, Notes. Owned by the session workstream.
/// For now it shows what the Processing call returns, as proof the core is reachable.
struct SessionScreen: View {
    @EnvironmentObject private var store: TimelineStore
    let sessionId: String
    @State private var info: ProcessingInfo?
    @State private var failure: String?

    private var session: TimelineSession? { store.sessions.first { $0.id == sessionId } }

    var body: some View {
        List {
            if let session {
                Section {
                    LabeledContent("Recorded", value: Formatting.subtitle(for: session))
                    if let tag = session.tag { LabeledContent("Tag", value: tag) }
                }
            }
            if let info {
                Section("Processing") {
                    LabeledContent("Length", value: Formatting.duration(info.duration))
                    LabeledContent("Writing the outcome", value: "about \(Formatting.duration(info.estimateSeconds))")
                    LabeledContent("Markers", value: String(info.markerCount))
                    if info.partial {
                        Text(info.failureReason ?? "The transcript stops before the end of the recording.")
                            .foregroundStyle(.orange)
                    }
                }
            } else if let failure {
                Section { Text(failure).foregroundStyle(.secondary) }
            }
        }
        .navigationTitle(session?.title ?? "Session")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            do { info = try await store.processingInfo(for: sessionId) }
            catch { failure = String(describing: error) }
        }
    }
}
