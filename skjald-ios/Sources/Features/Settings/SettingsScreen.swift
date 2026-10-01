import SwiftUI

/// Settings root. Owned by the settings workstream.
struct SettingsScreen: View {
    var body: some View {
        FeatureStub(title: "Settings")
    }
}

/// A settings sub-page, by key. Owned by the settings workstream.
struct SettingsPageScreen: View {
    let page: String

    var body: some View {
        FeatureStub(title: page.capitalized)
    }
}

/// Plan / Skjald Cloud paywall (behind the same flag as the Tauri app: off). Settings workstream.
struct PaywallScreen: View {
    var body: some View {
        FeatureStub(title: "Skjald Cloud")
    }
}
