import ActivityKit
import SwiftUI
import WidgetKit

public struct TapeDownloadsWidget: Widget {
  public init() {}

  public var body: some WidgetConfiguration {
    ActivityConfiguration(for: DownloadActivityAttributes.self) { context in
      VStack(alignment: .leading, spacing: 10) {
        Label(context.state.finished ? "Downloads finished" : "Downloading music", systemImage: "arrow.down.circle.fill")
          .font(.headline)
        ProgressView(value: context.state.fraction).tint(.blue)
        HStack {
          Text("\(context.state.completed) of \(context.state.total) tracks")
          Spacer()
          if context.state.failed > 0 { Text("\(context.state.failed) failed").foregroundStyle(.secondary) }
          else if context.state.cancelled > 0 { Text("\(context.state.cancelled) cancelled").foregroundStyle(.secondary) }
          else { Text(context.state.fraction, format: .percent.precision(.fractionLength(0))) }
        }.font(.caption)
      }.padding().activityBackgroundTint(Color(.secondarySystemBackground))
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) { Image(systemName: "arrow.down.circle.fill").foregroundStyle(.blue) }
        DynamicIslandExpandedRegion(.trailing) { Text("\(context.state.completed)/\(context.state.total)") }
        DynamicIslandExpandedRegion(.bottom) {
          VStack(alignment: .leading) {
            Text(context.state.finished ? "Downloads finished" : "Downloading music")
            ProgressView(value: context.state.fraction).tint(.blue)
          }
        }
      } compactLeading: { Image(systemName: "arrow.down.circle.fill").foregroundStyle(.blue) }
        compactTrailing: { Text(context.state.fraction, format: .percent.precision(.fractionLength(0))) }
        minimal: { Image(systemName: "arrow.down.circle.fill").foregroundStyle(.blue) }
    }
  }
}
