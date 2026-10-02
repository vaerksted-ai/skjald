import SwiftUI

/// Receives a file another app sent to Skjald (Open in / Share on iOS) and opens the import sheet
/// on it (frontend/src/components/ImportAudio/OpenedFileHandler.tsx). While a recording or an
/// import is running the file waits and the sheet opens afterwards.
///
/// Attach once to the root view: `.opensSentFiles()`. Needs `AppRouter` in the environment.
private struct OpenedFileModifier: ViewModifier {
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var store = ImportJobStore.shared

    func body(content: Content) -> some View {
        content
            .onOpenURL { url in
                guard url.isFileURL else { return }
                Task { await store.accept(url: url) }
            }
            // An import that was running when the file arrived has finished.
            .onChange(of: store.job) { _ in store.evaluateQueue() }
            .onChange(of: store.presentRequested) { requested in
                guard requested else { return }
                store.presentRequested = false
                router.presentedSheet = .importAudio
            }
    }
}

extension View {
    func opensSentFiles() -> some View { modifier(OpenedFileModifier()) }
}
