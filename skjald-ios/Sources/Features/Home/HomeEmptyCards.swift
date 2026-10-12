import SwiftUI

/// v5.1 empty states that sit at the top of Home (components/ios/home/HomeEmptyCards.tsx).
/// Calendar off: no calendar is connected, so Today has nothing to show; the card offers one step or
/// "Not now", which is remembered on this device. Microphone off: Skjald has no input to hear, and
/// the card says where to turn it on, or to import a recording instead.
struct HomeEmptyCards: View {
    var body: some View {
        VStack(spacing: 0) {
            MicrophoneOffCard()
            CloudWaitingCard()
            WaitingForModelCard()
            WatchOfferCard()
            CalendarOffCard()
        }
    }
}

/// `PRIMARY` of the web's cards: 44 pt pill, sunset, 14 / 600 white, px 20.
private struct CardPrimary: View {
    let title: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Text(title).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.onSunset)
                .padding(.horizontal, 20).frame(minHeight: 44).background(Theme.sunset, in: Capsule())
        }
        .buttonStyle(PressStyle())
    }
}

/// `SECONDARY`: 44 pt pill, 0.5 pt rule border, 14 / 600 fg.
private struct CardSecondary: View {
    let title: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Text(title).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                .padding(.horizontal, 20).frame(minHeight: 44)
                .overlay { Capsule().strokeBorder(Theme.rule, lineWidth: Theme.halfHairline) }
        }
        .buttonStyle(PressStyle())
    }
}

private struct CalendarOffCard: View {
    @EnvironmentObject private var model: HomeModel
    @State private var connecting = false

    var body: some View {
        // Nothing flashes while the answer is unknown (connected == nil).
        if model.calendarConnected == false && !model.calendarOffDismissed {
            VStack(alignment: .leading, spacing: 0) {
                Eyebrow("Today", color: Theme.dim)
                Text("Your calendar is off.")
                    .font(Theme.body(20, weight: .bold)).tracking(-0.02 * 20).foregroundStyle(Theme.foreground)
                    .padding(.top, 6)
                Text("Turn it on to see today’s meetings and get a reminder before they start. Events stay on the \(deviceWordNow()).")
                    .font(Theme.serif(16)).lineSpacing(16 * 0.3).foregroundStyle(Theme.muted)
                    .padding(.top, 6)
                HStack(spacing: 10) {
                    CardPrimary(title: "Connect calendar") { connecting = true }
                    CardSecondary(title: "Not now") { model.dismissCalendarCard() }
                }
                .padding(.top, 14)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 18).padding(.vertical, 16)
            .glass(radius: 18)
            .padding(.top, 16)
            .fadeInOnAppear()
            .sheet(isPresented: $connecting) { ConnectCalendarSheet().environmentObject(model) }
        }
    }
}

/// Takes that Skjald Cloud could not write up yet (decided 11 Oct 2026, T-12 and T-14): they stay on the phone and are
/// retried by themselves; each row says why, and this card offers to write them up on the phone instead.
private struct CloudWaitingCard: View {
    @EnvironmentObject private var model: HomeModel
    @ObservedObject private var controller = CloudWaitingController.shared
    @State private var problem: String?

    var body: some View {
        let waiting = model.cloudWaiting
        if !waiting.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text(waiting.count == 1 ? "1 meeting waiting for Skjald Cloud" : "\(waiting.count) meetings waiting for Skjald Cloud")
                    .font(Theme.body(14.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                Text("\(CloudWaitCopy.safe) Skjald tries again by itself. Nothing is deleted.")
                    .font(Theme.body(13.5)).lineSpacing(13.5 * 0.25).foregroundStyle(Theme.lede)
                if let problem {
                    Text(problem).font(Theme.body(13.5)).foregroundStyle(Theme.pink)
                }
                CardSecondary(title: CloudWaitCopy.downloadAction(size: controller.downloadSize)) {
                    Task {
                        for id in waiting.keys.sorted() {
                            if let message = await controller.writeUpOnPhone(id) { problem = message }
                        }
                    }
                }
                .disabled(!controller.movingToPhone.isEmpty)
                .padding(.top, 6)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            .background(Theme.surface.opacity(0.66), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Theme.foreground.opacity(0.14), lineWidth: Theme.halfHairline) }
            .padding(.top, 16)
            .accessibilityElement(children: .contain)
        }
    }
}

/// "{n} meetings waiting for the model": takes recorded before the speech model was in place. They are
/// written up by themselves when it arrives.
private struct WaitingForModelCard: View {
    @EnvironmentObject private var model: HomeModel

    var body: some View {
        if let line = FirstRun.waitingForModel(model.waitingForModel) {
            VStack(alignment: .leading, spacing: 4) {
                Text(line).font(Theme.body(14.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                Text("They are written up as soon as the speech model is in place. Nothing is lost.")
                    .font(Theme.body(13.5)).lineSpacing(13.5 * 0.25).foregroundStyle(Theme.lede)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            .background(Theme.surface.opacity(0.66), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Theme.foreground.opacity(0.14), lineWidth: Theme.halfHairline) }
            .padding(.top, 16)
            .accessibilityElement(children: .combine)
        }
    }
}

/// After the first recording, with a watch paired: offer recording from the wrist. Dismissible, remembered.
private struct WatchOfferCard: View {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var watch = WatchState.shared
    @State private var dismissed = UserDefaults.standard.bool(forKey: WatchOfferCard.dismissedKey)
    private static let dismissedKey = "skjald.home.watchOfferDismissed"

    var body: some View {
        if watch.status.visible && !dismissed && !store.sessions.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                Text("Record from your wrist.")
                    .font(Theme.body(20, weight: .bold)).tracking(-0.02 * 20).foregroundStyle(Theme.foreground)
                Text("Your Apple Watch can start a recording and send it to this \(deviceWordNow()).")
                    .font(Theme.serif(16)).lineSpacing(16 * 0.3).foregroundStyle(Theme.muted)
                    .padding(.top, 6)
                HStack(spacing: 10) {
                    CardPrimary(title: "Set up the watch") { router.push(.settingsPage("appleWatch")) }
                    CardSecondary(title: "Not now") {
                        dismissed = true
                        UserDefaults.standard.set(true, forKey: WatchOfferCard.dismissedKey)
                    }
                }
                .padding(.top, 14)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 18).padding(.vertical, 16)
            .glass(radius: 18)
            .padding(.top, 16)
            .fadeInOnAppear()
            .accessibilityElement(children: .contain)
        }
    }
}

private struct MicrophoneOffCard: View {
    @EnvironmentObject private var model: HomeModel
    @EnvironmentObject private var router: AppRouter

    var body: some View {
        if model.microphoneDenied {
            VStack(alignment: .leading, spacing: 0) {
                Text("Skjald cannot hear the room.")
                    .font(Theme.body(20, weight: .bold)).tracking(-0.02 * 20).foregroundStyle(Theme.foreground)
                Text("Microphone access is off. Turn it on in Settings, then come back. Your meetings are safe.")
                    .font(Theme.serif(16)).lineSpacing(16 * 0.3).foregroundStyle(Theme.muted)
                    .padding(.top, 6)
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) { buttons }
                    VStack(alignment: .leading, spacing: 10) { buttons }
                }
                .padding(.top, 14)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 18).padding(.vertical, 16)
            .glass(radius: 18)
            .padding(.top, 16)
            .fadeInOnAppear()
            .accessibilityElement(children: .contain)
        }
    }

    @ViewBuilder private var buttons: some View {
        CardPrimary(title: "Open Settings") { model.openAppSettings() }
        CardSecondary(title: "Import a recording instead") { router.push(.importAudio) }
    }
}

/// Home before anything is recorded (design handoff v5.1, "Nothing here yet"): a title, one serif
/// line, and the speech-model download while there is one. Record and Import are already on screen
/// (the floating pill), so nothing else is offered here. (components/shared/EmptyHome.tsx)
struct EmptyHome: View {
    let download: HomeModelDownload?
    let onOpenDownload: () -> Void
    #if DEBUG
    var onLoadSamples: (() -> Void)?
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 0) {
                Text("Nothing yet.")
                    .font(Theme.body(28, weight: .bold)).tracking(-0.03 * 28).foregroundStyle(Theme.foreground)
                Text("Press Record when you are ready. Meetings you record appear here, on this \(deviceWordNow()).")
                    .font(Theme.serif(19)).lineSpacing(19 * 0.3).foregroundStyle(Theme.muted)
                    .padding(.top, 12)
            }
            if let download { DownloadCard(download: download, onOpen: onOpenDownload) }
            #if DEBUG
            if let onLoadSamples {
                Button("Load sample sessions", action: onLoadSamples)
                    .font(Theme.mono(12)).foregroundStyle(Theme.dim)
            }
            #endif
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, 44)
        .fadeInOnAppear()
    }
}

/// The model download (design handoff section 1, 2c): read-only, so recording never waits for it. Shows
/// progress and goes away when the model is in. A download that stopped says "Paused, will retry on Wi-Fi"
/// and offers Retry; it never blocks. (components/ios/home/IosDownloadCard.tsx)
struct DownloadCard: View {
    let download: HomeModelDownload
    let onOpen: () -> Void
    @EnvironmentObject private var model: HomeModel

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button(action: onOpen) {
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: 10) {
                        Text(download.title)
                            .font(Theme.body(14.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                        Spacer(minLength: 0)
                        Text("\(download.percent)%").font(Theme.mono(12)).monospacedDigit().foregroundStyle(Theme.muted)
                    }
                    GeometryReader { proxy in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Theme.hairlineFill)
                            Capsule().fill(Theme.foreground).frame(width: proxy.size.width * CGFloat(download.percent) / 100)
                                .animation(.easeOut(duration: 0.4), value: download.percent)
                        }
                    }
                    .frame(height: 5)
                    .padding(.top, 9)
                    .accessibilityElement()
                    .accessibilityLabel(download.title)
                    .accessibilityValue("\(download.percent) percent")
                    if !download.meta.isEmpty {
                        Text(download.meta).font(Theme.mono(12)).tracking(12 * 0.04).textCase(.uppercase)
                            .foregroundStyle(Theme.dim).padding(.top, 9)
                    }
                    Text(download.paused ? FirstRun.downloadPaused : FirstRun.downloadBody)
                        .font(Theme.body(13.5, weight: download.paused ? .semibold : .regular)).lineSpacing(13.5 * 0.25)
                        .foregroundStyle(download.paused ? Theme.pink : Theme.lede)
                        .multilineTextAlignment(.leading)
                        .padding(.top, 10)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .buttonStyle(PressStyle())
            if download.paused {
                CardSecondary(title: FirstRun.downloadRetry) { model.retryDownload() }
                    .padding(.top, 12)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.surface.opacity(0.66), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Theme.foreground.opacity(0.14), lineWidth: Theme.halfHairline) }
    }
}
