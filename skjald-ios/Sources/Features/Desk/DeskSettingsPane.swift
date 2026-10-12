import SwiftUI

/// Settings on iPad (components/desk/DeskSettings.tsx): a header with "See plans" and Done, a 210 pt list of the plan
/// line and the rows under the mono headings, and the page beside it. It shows the same pages the phone pushes.
struct DeskSettingsPane: View {
    /// A `SettingsPageKey` raw value; nil is the list's first page.
    let page: String?
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var model = SettingsModel.shared

    @ObservedObject private var plans = PlanModel.shared
    @ObservedObject private var watchState = WatchState.shared

    /// The same rows as the phone's sheet (`SettingsLayout`): This iPad, Recording, Connections, Data and, with a watch
    /// paired, Devices.
    private var sections: [SettingsSectionDef] {
        SettingsLayout.sections(watchVisible: watchState.status.visible, device: SettingsCopy.deviceWord)
    }

    private var selected: SettingsPageKey { page.flatMap(SettingsPageKey.init(rawValue:)) ?? .general }

    /// Sub-pages keep their parent's row selected.
    private var selectedGroup: SettingsPageKey {
        switch selected {
        case .language: return .general
        case .erase, .record: return .privacy
        case .appleWatch: return .appleWatch
        default: return selected
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Settings").font(Theme.body(15.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                Text(selected.title.uppercased()).font(Theme.mono(12)).tracking(1.2).foregroundStyle(Theme.dim).padding(.leading, 6)
                Spacer()
                SeePlansPill().padding(.trailing, 8)
                Button { router.popToRoot() } label: {
                    Text("Done").font(Theme.body(13.5, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .padding(.horizontal, 16).frame(height: 34).glass()
                }
                .buttonStyle(PressStyle())
            }
            .padding(.horizontal, 24).padding(.top, 24).padding(.bottom, 12)
            HStack(spacing: 0) {
                ScrollView { nav }.frame(width: 210)
                Rectangle().fill(Theme.foreground.opacity(0.12)).frame(width: 0.5)
                SettingsPageScreen(page: selected.rawValue).id(selected)
            }
        }
        .background(Theme.page.opacity(0.4))
        .task { await model.loadSummary() }
    }

    private var nav: some View {
        VStack(alignment: .leading, spacing: 12) {
            // The plan, as on the phone's header ("Free · 12 meetings").
            Text(model.planLine(plan: plans.plan.name).uppercased())
                .font(Theme.mono(12)).tracking(1.2).foregroundStyle(Theme.dim)
                .padding(.horizontal, 12).padding(.top, 4)
                .accessibilityLabel("Plan: \(model.planLine(plan: plans.plan.name))")
            ForEach(Array(sections.enumerated()), id: \.offset) { _, section in
                VStack(alignment: .leading, spacing: 3) {
                    Text(section.title.uppercased()).font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                        .padding(.horizontal, 12).padding(.vertical, 8)
                    ForEach(section.rows, id: \.key) { row in
                        let on = row.key == selectedGroup
                        Button { router.push(.settingsPage(row.key.rawValue)) } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(row.title).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                                let value = model.value(for: row.key, plan: plans.plan, watch: watchState.status)
                                if !value.isEmpty { Text(value).font(Theme.body(12.5)).foregroundStyle(Theme.muted).lineLimit(2) }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 12).padding(.vertical, 10)
                            .background(on ? Theme.foreground.opacity(0.08) : Color.clear, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(PressStyle(scale: 1, dimsTo: 0.6))
                    }
                }
            }
        }
        .padding(.horizontal, 12).padding(.top, 8).padding(.bottom, 24)
    }
}
