import SwiftUI

/// Settings on iPad (components/desk/DeskSettings.tsx): a header with Done, a 210 pt list of the rows
/// under the mono headings, and the page beside it. It shows the same pages the phone pushes.
struct DeskSettingsPane: View {
    /// A `SettingsPageKey` raw value; nil is the list's first page.
    let page: String?
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var model = SettingsModel.shared

    private struct Row { let key: SettingsPageKey; let title: String }
    private var sections: [(String, [Row])] {
        var out: [(String, [Row])] = [
            (SettingsCopy.sectionRecording, [Row(key: .general, title: "General"), Row(key: .calendar, title: "Meetings"), Row(key: .notifications, title: "Notifications")]),
            (SettingsCopy.sectionConnections, [Row(key: .destinations, title: "Send to")]),
            (SettingsCopy.sectionData, [Row(key: .privacy, title: "Privacy")]),
        ]
        if SettingsHooks.modelsPage != nil { out.append((SettingsCopy.sectionDevices, [Row(key: .models, title: "Models")])) }
        return out
    }

    private var selected: SettingsPageKey { page.flatMap(SettingsPageKey.init(rawValue:)) ?? .general }

    /// Sub-pages keep their parent's row selected.
    private var selectedGroup: SettingsPageKey {
        switch selected {
        case .language: return .general
        case .erase, .record: return .privacy
        default: return selected
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Settings").font(Theme.body(15.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                Text(selected.title.uppercased()).font(Theme.mono(12)).tracking(1.2).foregroundStyle(Theme.dim).padding(.leading, 6)
                Spacer()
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
            ForEach(Array(sections.enumerated()), id: \.offset) { _, section in
                VStack(alignment: .leading, spacing: 3) {
                    Text(section.0.uppercased()).font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                        .padding(.horizontal, 12).padding(.vertical, 8)
                    ForEach(section.1, id: \.key) { row in
                        let on = row.key == selectedGroup
                        Button { router.push(.settingsPage(row.key.rawValue)) } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(row.title).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                                let value = rowValue(row.key)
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

    private func rowValue(_ key: SettingsPageKey) -> String {
        switch key {
        case .general: return SettingsCopy.themeValue(model.themePreference)
        case .calendar: return model.calendarValue
        case .destinations: return model.destinationsValue
        case .privacy: return model.privacyValue
        default: return ""
        }
    }
}
