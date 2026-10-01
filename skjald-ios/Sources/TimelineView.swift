import SwiftUI

/// Home: every session, newest first, grouped by day.
struct TimelineView: View {
    @EnvironmentObject private var store: TimelineStore

    var body: some View {
        NavigationStack {
            Group {
                if let message = store.errorMessage, store.sessions.isEmpty {
                    MessageView(title: "Couldn't open Skjald", detail: message)
                } else if store.loaded && store.sessions.isEmpty {
                    EmptyHome()
                } else {
                    List {
                        ForEach(groups, id: \.title) { group in
                            Section(group.title) {
                                ForEach(group.sessions) { session in
                                    NavigationLink(value: session.id) { SessionRow(session: session) }
                                }
                            }
                        }
                    }
                    .listStyle(.insetGrouped)
                    .refreshable { await store.load() }
                }
            }
            .navigationTitle("Skjald")
            .navigationDestination(for: String.self) { id in
                if let session = store.sessions.first(where: { $0.id == id }) {
                    SessionDetail(session: session)
                }
            }
            #if DEBUG
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button("Load sample sessions") { Task { await store.loadSampleSessions() } }
                        Button("Clear all sessions", role: .destructive) { Task { await store.clearSessions() } }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                }
            }
            #endif
        }
    }

    private var groups: [DayGroup] { DayGroup.group(store.sessions) }
}

private struct EmptyHome: View {
    @EnvironmentObject private var store: TimelineStore

    var body: some View {
        VStack(spacing: 12) {
            Image(systemName: "waveform")
                .font(.system(size: 44))
                .foregroundStyle(.secondary)
            Text("No sessions yet")
                .font(.title3.weight(.semibold))
            Text("Recordings will appear here.")
                .foregroundStyle(.secondary)
            #if DEBUG
            Button("Load sample sessions") { Task { await store.loadSampleSessions() } }
                .buttonStyle(.borderedProminent)
                .padding(.top, 8)
            #endif
        }
        .padding()
    }
}

private struct MessageView: View {
    let title: String
    let detail: String

    var body: some View {
        VStack(spacing: 8) {
            Text(title).font(.title3.weight(.semibold))
            Text(detail).font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
        }
        .padding()
    }
}

private struct SessionRow: View {
    let session: TimelineSession

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(session.title).font(.body.weight(.medium)).lineLimit(1)
                Spacer()
                if let status = StatusLabel(rawValue: session.status ?? "") {
                    Text(status.text)
                        .font(.caption2.weight(.semibold))
                        .padding(.horizontal, 7).padding(.vertical, 2)
                        .background(status.tint.opacity(0.15), in: Capsule())
                        .foregroundStyle(status.tint)
                }
            }
            Text(Formatting.subtitle(for: session))
                .font(.footnote)
                .foregroundStyle(.secondary)
        }
        .padding(.vertical, 2)
    }
}

private struct SessionDetail: View {
    @EnvironmentObject private var store: TimelineStore
    let session: TimelineSession
    @State private var info: ProcessingInfo?
    @State private var failure: String?

    var body: some View {
        List {
            Section {
                LabeledContent("Recorded", value: Formatting.subtitle(for: session))
                if let tag = session.tag { LabeledContent("Tag", value: tag) }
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
        .navigationTitle(session.title)
        .navigationBarTitleDisplayMode(.inline)
        .task {
            do { info = try await store.processingInfo(for: session.id) }
            catch { failure = String(describing: error) }
        }
    }
}
