import SwiftUI

/// Placeholder body for a screen that has not been built yet. Delete its use as the screen lands.
struct FeatureStub: View {
    let title: String
    var detail: String = "Not built yet."

    var body: some View {
        VStack(spacing: 8) {
            Text(title).font(Theme.body(20, weight: .semibold)).foregroundStyle(Theme.foreground)
            Text(detail).font(Theme.body(15)).foregroundStyle(Theme.dim)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background)
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}
