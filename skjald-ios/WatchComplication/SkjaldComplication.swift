// The Skjald complication (design handoff v5.1, "Apple Watch assets", Brand sheet 02c):
// circular = ring plus three bars (7/13/7), rectangular = next meeting plus "Tap to record",
// inline = "Record". They are drawn by the system in one colour (white, or the face tint), so
// nothing here sets a colour except the `widgetAccentable` accents. Every family opens
// skjaldwatch://record: straight into recording (announce and consent included, if on).

import SwiftUI
import WidgetKit

struct ComplicationEntry: TimelineEntry {
  let date: Date
  let next: SharedState.NextMeeting?
}

struct ComplicationProvider: TimelineProvider {
  func placeholder(in context: Context) -> ComplicationEntry { ComplicationEntry(date: Date(), next: nil) }

  func getSnapshot(in context: Context, completion: @escaping (ComplicationEntry) -> Void) {
    completion(ComplicationEntry(date: Date(), next: SharedState.nextMeeting()))
  }

  func getTimeline(in context: Context, completion: @escaping (Timeline<ComplicationEntry>) -> Void) {
    let now = Date()
    let next = SharedState.nextMeeting(now: now)
    // Refresh when the meeting is over or in 15 minutes, whichever is sooner; the app also
    // reloads the timeline whenever the phone sends a new next meeting.
    var refresh = now.addingTimeInterval(15 * 60)
    if let next, next.start.addingTimeInterval(15 * 60) > now { refresh = min(refresh, next.start.addingTimeInterval(15 * 60)) }
    completion(Timeline(entries: [ComplicationEntry(date: now, next: next)], policy: .after(refresh)))
  }
}

/// Three bars, 7/13/7 at the circular complication's 46 pt scale.
struct Bars: View {
  var scale: CGFloat = 1
  var body: some View {
    HStack(alignment: .center, spacing: 2 * scale) {
      ForEach([7, 13, 7], id: \.self) { h in
        Capsule().frame(width: 2 * scale, height: CGFloat(h) * scale)
      }
    }
  }
}

/// watchOS 10 wants a container background; 9 draws none.
struct ClearBackground: ViewModifier {
  func body(content: Content) -> some View {
    if #available(watchOS 10.0, *) { content.containerBackground(.clear, for: .widget) } else { content }
  }
}

struct ComplicationView: View {
  @Environment(\.widgetFamily) private var family
  let entry: ComplicationEntry

  var body: some View {
    Group {
      switch family {
      case .accessoryCircular:
        ZStack {
          AccessoryWidgetBackground()
          Circle().strokeBorder(lineWidth: 3)
          Bars().widgetAccentable()
        }
      case .accessoryRectangular:
        VStack(alignment: .leading, spacing: 1) {
          HStack(spacing: 5) {
            Bars(scale: 0.75).widgetAccentable()
            Text("Skjald").font(.system(size: 14, weight: .bold))
          }
          if let next = entry.next {
            Text("\(SharedState.hhmm.string(from: next.start)) \(next.title)").font(.system(size: 13)).lineLimit(1)
          }
          Text(WatchCopy.t("Tap to record")).font(.system(size: 13, weight: .semibold)).widgetAccentable()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
      case .accessoryInline:
        HStack(spacing: 6) {
          Bars(scale: 0.6)
          Text(WatchCopy.t("Record"))
        }
      default:
        Bars()
      }
    }
    .widgetURL(SharedState.recordURL)
    .modifier(ClearBackground())
  }
}

struct SkjaldComplication: Widget {
  let kind = "SkjaldComplication"

  var body: some WidgetConfiguration {
    StaticConfiguration(kind: kind, provider: ComplicationProvider()) { entry in
      ComplicationView(entry: entry)
    }
    .configurationDisplayName(WatchCopy.t("Record with Skjald"))
    .description(WatchCopy.t("Starts a recording. Shows your next meeting."))
    .supportedFamilies([.accessoryCircular, .accessoryRectangular, .accessoryInline])
  }
}

@main
struct SkjaldComplicationBundle: WidgetBundle {
  var body: some Widget {
    SkjaldComplication()
  }
}
