#if DEBUG
import Foundation

extension OnboardingModel {
    /// Screenshot tooling (`-skjaldRoute sheet:onboarding:<state>`): puts the model in a state that
    /// otherwise needs taps or a real download. States: intro, microphone, calendar, notifications,
    /// denied, install, downloading, speech-ready, failed, ready.
    func debugPreview(_ state: String) async {
        await load()
        debugApply(state)
    }
}
#endif
