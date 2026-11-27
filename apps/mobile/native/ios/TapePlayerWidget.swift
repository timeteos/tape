import AppIntents
import SwiftUI
import UIKit
import WidgetKit

struct TapePlayerEntry: TimelineEntry {
  let date: Date
  let state: PlayerWidgetState?
}

struct TapePlayerTimelineProvider: TimelineProvider {
  func placeholder(in context: Context) -> TapePlayerEntry {
    TapePlayerEntry(
      date: Date(),
      state: PlayerWidgetState(title: "Now Playing", artist: "Tape", album: nil, isPlaying: false, artworkData: nil)
    )
  }

  func getSnapshot(in context: Context, completion: @escaping (TapePlayerEntry) -> Void) {
    completion(TapePlayerEntry(date: Date(), state: PlayerWidgetStore.load()))
  }

  func getTimeline(in context: Context, completion: @escaping (Timeline<TapePlayerEntry>) -> Void) {
    completion(Timeline(entries: [TapePlayerEntry(date: Date(), state: PlayerWidgetStore.load())], policy: .never))
  }
}

public struct TapePlayerWidget: Widget {
  public init() {}

  public var body: some WidgetConfiguration {
    StaticConfiguration(kind: PlayerWidgetStore.widgetKind, provider: TapePlayerTimelineProvider()) { entry in
      TapePlayerWidgetRoot(entry: entry)
    }
    .configurationDisplayName("Tape Player")
    .description("Control playback and see what is playing in Tape.")
    .supportedFamilies([.systemSmall, .systemMedium])
    .contentMarginsDisabled()
  }
}

private struct TapePlayerWidgetRoot: View {
  let entry: TapePlayerEntry
  @Environment(\.widgetFamily) private var family

  var body: some View {
    Group {
      if family == .systemSmall {
        SmallPlayerView(state: entry.state)
      } else {
        MediumPlayerView(state: entry.state)
      }
    }
    .widgetURL(URL(string: entry.state != nil ? "mobile://now-playing" : "mobile://")!)
    .modifier(WidgetSurfaceBackground())
  }
}

private struct WidgetSurfaceBackground: ViewModifier {
  func body(content: Content) -> some View {
    if #available(iOS 17.0, *) {
      content.containerBackground(TapeWidgetColors.surface, for: .widget)
    } else {
      content.background(TapeWidgetColors.surface)
    }
  }
}

private struct SmallPlayerView: View {
  let state: PlayerWidgetState?

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(alignment: .top) {
        ArtworkView(data: state?.artworkData, size: 56, radius: 10)
        Spacer(minLength: 8)
        PlayPauseButton(isPlaying: state?.isPlaying ?? false, enabled: state != nil, size: 38)
      }
      Spacer(minLength: 0)
      TrackText(state: state, titleLines: 2, showAlbum: false)
    }
    .padding(14)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
  }
}

private struct MediumPlayerView: View {
  let state: PlayerWidgetState?

  var body: some View {
    HStack(alignment: .center, spacing: 14) {
      ArtworkView(data: state?.artworkData, size: 112, radius: 12)
      VStack(alignment: .leading, spacing: 8) {
        TrackText(state: state, titleLines: 2, showAlbum: true)
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        Group {
          if state?.isPlaying == true {
            HStack(spacing: 16) {
              TransportButton(systemName: "backward.fill", action: .previous, enabled: true)
              PlayPauseButton(isPlaying: true, enabled: true, size: 40)
              TransportButton(systemName: "forward.fill", action: .next, enabled: true)
            }
          } else {
            PlayPillButton(enabled: state != nil)
          }
        }
        .frame(maxWidth: .infinity)
        .frame(height: 40)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .frame(height: 112)
    }
    .padding(14)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

private struct TrackText: View {
  let state: PlayerWidgetState?
  let titleLines: Int
  let showAlbum: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(title)
        .font(.system(size: 14, weight: .semibold))
        .foregroundStyle(TapeWidgetColors.text)
        .lineLimit(titleLines)
      Text(subtitle)
        .font(.system(size: 12))
        .foregroundStyle(TapeWidgetColors.muted)
        .lineLimit(1)
    }
  }

  private var title: String {
    guard let state else { return "Nothing playing" }
    return state.title.isEmpty ? "Unknown title" : state.title
  }

  private var subtitle: String {
    guard let state else { return showAlbum ? "Open Tape to pick music" : "Open Tape" }
    let parts = showAlbum ? [state.artist, state.album ?? ""] : [state.artist]
    let joined = parts.filter { !$0.isEmpty }.joined(separator: " · ")
    return joined.isEmpty ? "Unknown artist" : joined
  }
}

private struct TransportButton: View {
  let systemName: String
  let action: PlayerTransportAction
  let enabled: Bool

  var body: some View {
    if #available(iOS 17.0, *), enabled {
      Button(intent: PlayerTransportIntent(action: action)) { icon }.buttonStyle(.plain)
    } else {
      icon.opacity(enabled ? 1 : 0.35)
    }
  }

  private var icon: some View {
    Image(systemName: systemName)
      .font(.system(size: 16, weight: .semibold))
      .foregroundStyle(TapeWidgetColors.text)
      .frame(width: 34, height: 34)
      .background(TapeWidgetColors.raised, in: Circle())
  }
}

private struct PlayPauseButton: View {
  let isPlaying: Bool
  let enabled: Bool
  let size: CGFloat

  var body: some View {
    if #available(iOS 17.0, *), enabled {
      Button(intent: PlayerTransportIntent(action: isPlaying ? .pause : .play)) { circle }.buttonStyle(.plain)
    } else {
      circle.opacity(enabled ? 1 : 0.45)
    }
  }

  private var circle: some View {
    Image(systemName: isPlaying ? "pause.fill" : "play.fill")
      .font(.system(size: size * 0.4, weight: .bold))
      .foregroundStyle(TapeWidgetColors.onAccent)
      .frame(width: size, height: size)
      .background(TapeWidgetColors.accent, in: Circle())
  }
}

private struct PlayPillButton: View {
  let enabled: Bool

  var body: some View {
    if #available(iOS 17.0, *), enabled {
      Button(intent: PlayerTransportIntent(action: .play)) { pill }.buttonStyle(.plain)
    } else {
      pill.opacity(enabled ? 1 : 0.45)
    }
  }

  private var pill: some View {
    HStack(spacing: 7) {
      Image(systemName: "play.fill")
        .font(.system(size: 13, weight: .bold))
      Text("Play")
        .font(.system(size: 14, weight: .semibold))
    }
    .foregroundStyle(TapeWidgetColors.onAccent)
    .frame(maxWidth: .infinity)
    .frame(height: 38)
    .background(TapeWidgetColors.accent, in: Capsule())
  }
}

private struct ArtworkView: View {
  let data: Data?
  let size: CGFloat
  let radius: CGFloat

  var body: some View {
    ZStack {
      RoundedRectangle(cornerRadius: radius, style: .continuous).fill(TapeWidgetColors.raised)
      if let data, let image = UIImage(data: data) {
        Image(uiImage: image).resizable().aspectRatio(contentMode: .fill)
      } else {
        Image(systemName: "music.note")
          .font(.system(size: size * 0.34, weight: .medium))
          .foregroundStyle(TapeWidgetColors.faint)
      }
    }
    .frame(width: size, height: size)
    .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
    .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(TapeWidgetColors.line, lineWidth: 0.5))
  }
}

/// Tape's warm light/dark palette (`apps/mobile/src/components/theme.ts`).
private enum TapeWidgetColors {
  static let surface = dynamic(light: 0xFBF9F5, dark: 0x1D1915)
  static let raised = dynamic(light: 0xE7E2D9, dark: 0x29241D)
  static let line = dynamic(light: 0xCFC6B8, dark: 0x3D352A)
  static let text = dynamic(light: 0x231F1A, dark: 0xEDE8DD)
  static let muted = dynamic(light: 0x6F675B, dark: 0xB2A892)
  static let faint = dynamic(light: 0x8A8174, dark: 0x8F8573)
  static let accent = Color(hex: 0xA6583B)
  static let onAccent = Color(hex: 0xFFF4F1)

  private static func dynamic(light: UInt32, dark: UInt32) -> Color {
    Color(UIColor { $0.userInterfaceStyle == .light ? UIColor(hex: light) : UIColor(hex: dark) })
  }
}

private extension UIColor {
  convenience init(hex: UInt32) {
    self.init(
      red: CGFloat((hex >> 16) & 0xFF) / 255,
      green: CGFloat((hex >> 8) & 0xFF) / 255,
      blue: CGFloat(hex & 0xFF) / 255,
      alpha: 1
    )
  }
}

private extension Color {
  init(hex: UInt32) { self.init(UIColor(hex: hex)) }
}
