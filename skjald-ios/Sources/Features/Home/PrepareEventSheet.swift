import SwiftUI

/// The sheet a later event opens (v2 mock 1a, "what to set up before it starts"): the language to listen
/// for, the consent rules for the region, and Record.
///
/// Only controls that change the take are here. Both settings are the app's own (`set_spoken_language`,
/// `set_consent_region`), saved the moment they change: the language is where every recording starts
/// (`MeetingLanguage.startsAs`), and the region decides the announcement and whether everyone must agree.
/// Record sets the event as the next recording's target, exactly like the Today pill, and starts now.
struct PrepareEventSheet: View {
    let event: UpcomingEvent
    let time: String
    let onRecord: () -> Void
    @EnvironmentObject private var store: TimelineStore
    @Environment(\.dismiss) private var dismiss

    @State private var language: MeetingLanguage = .auto
    @State private var danishOnly = false
    @State private var region = ""
    @State private var strict = false
    @State private var loaded = false
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("BEFORE IT STARTS").font(Theme.mono(12)).tracking(0.14 * 12).foregroundStyle(Theme.pink)
            Text(event.title).font(Theme.body(22, weight: .semibold)).foregroundStyle(Theme.foreground)
                .lineLimit(2)
            Text(time).font(Theme.mono(12)).foregroundStyle(Theme.dim)

            if loaded {
                languageRow
                regionRow
                if let problem {
                    Text(problem).font(Theme.body(14)).foregroundStyle(Theme.pink)
                }
            }
            Spacer(minLength: 0)
            SunsetTextButton(label: "Record now") {
                dismiss()
                onRecord()
            }
            Button { dismiss() } label: {
                Text("Close").font(Theme.body(16, weight: .semibold)).foregroundStyle(Theme.foreground)
                    .frame(maxWidth: .infinity, minHeight: 54).glass()
            }
            .buttonStyle(PressStyle())
        }
        .padding(28)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Theme.background.ignoresSafeArea())
        .presentationDetents([.medium, .large])
        .task { await load() }
    }

    private var languageRow: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("LANGUAGE").font(Theme.mono(12)).tracking(0.14 * 12).foregroundStyle(Theme.dim)
            Picker("Language", selection: Binding(get: { language }, set: { pickLanguage($0) })) {
                ForEach(MeetingLanguage.allCases.filter { $0.isAvailable(danishOnly: danishOnly) }) { Text($0.label).tag($0) }
            }
            .pickerStyle(.menu).tint(Theme.cyan)
            .frame(minHeight: 44, alignment: .leading)
            Text(danishOnly ? MeetingLanguage.danishOnlyFooter : language.sub(heard: []))
                .font(Theme.body(14)).foregroundStyle(Theme.lede)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var regionRow: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("RULES FOR").font(Theme.mono(12)).tracking(0.14 * 12).foregroundStyle(Theme.dim)
            Picker("Rules for", selection: Binding(get: { region }, set: { pickRegion($0) })) {
                ForEach(RecordingConsentRules.regionOptions(current: region), id: \.self) { code in
                    Text(RecordingConsentWording.for(region: code).label).tag(code)
                }
            }
            .pickerStyle(.menu).tint(Theme.cyan)
            .frame(minHeight: 44, alignment: .leading)
            Text(RecordingConsentRules.ruleLine(region: region, strict: strict))
                .font(Theme.body(14)).foregroundStyle(Theme.lede)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func load() async {
        guard let core = try? await store.coreHandle() else { return }
        danishOnly = await core.enginesSavedChoice()?.provider == "hviske"
        language = MeetingLanguage.startsAs(danishOnly: danishOnly, spoken: core.spokenLanguage())
        let consent = await core.consentSettings()
        region = consent.region
        strict = consent.strict
        loaded = true
    }

    private func pickLanguage(_ next: MeetingLanguage) {
        let before = language
        language = next
        Task {
            do { try await store.coreHandle().setSpokenLanguage(language: next.rawValue); problem = nil }
            catch { language = before; problem = error.skjaldText }
        }
    }

    private func pickRegion(_ next: String) {
        let before = region
        region = next
        Task {
            do {
                let settings = try await store.coreHandle().setConsentRegion(region: next)
                region = settings.region
                strict = settings.strict
                problem = nil
            } catch { region = before; problem = error.skjaldText }
        }
    }
}
