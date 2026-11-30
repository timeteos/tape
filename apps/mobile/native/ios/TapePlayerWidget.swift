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

/// The small widget: the artwork and the play button on top, the track under them.
private struct SmallPlayerView: View {
  let state: PlayerWidgetState?

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(alignment: .top) {
        ArtworkView(data: state?.artworkData, size: 64)
        Spacer(minLength: 8)
        if let state { ToggleButton(isPlaying: state.isPlaying) }
      }
      Spacer(minLength: 0)
      TrackText(state: state, titleLines: 2)
    }
    .padding(16)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
  }
}

/// The medium widget: the player above the tab bar, made larger: the
/// artwork, the track, and previous, play or pause, next.
private struct MediumPlayerView: View {
  let state: PlayerWidgetState?

  var body: some View {
    HStack(alignment: .center, spacing: 14) {
      ArtworkView(data: state?.artworkData, size: 126)
      VStack(alignment: .leading, spacing: 0) {
        TrackText(state: state, titleLines: 2)
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        // Nothing to play: no buttons, a tap opens the app.
        if let state {
          HStack(spacing: 0) {
            SideButton(glyph: .previous, action: .previous)
            Spacer(minLength: 0)
            ToggleButton(isPlaying: state.isPlaying)
            Spacer(minLength: 0)
            SideButton(glyph: .next, action: .next)
          }
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .frame(height: 126)
    }
    .padding(16)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

/// The title, and the artist and album, as the player above the tab bar has them.
private struct TrackText: View {
  let state: PlayerWidgetState?
  let titleLines: Int

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(title)
        .font(.custom(TapeWidgetFonts.semiBold, size: 14))
        .foregroundStyle(TapeWidgetColors.text)
        .lineLimit(titleLines)
      Text(subtitle)
        .font(.custom(TapeWidgetFonts.regular, size: 12))
        .foregroundStyle(TapeWidgetColors.muted)
        .lineLimit(1)
    }
  }

  private var title: String {
    guard let state else { return "Nothing playing" }
    return state.title.isEmpty ? "Unknown title" : state.title
  }

  private var subtitle: String {
    guard let state else { return "Open Tape" }
    let joined = [state.artist, state.album ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    return joined.isEmpty ? "Unknown artist" : joined
  }
}

/// Previous or next: the glyph alone, in the secondary color.
private struct SideButton: View {
  let glyph: Glyph
  let action: PlayerTransportAction

  var body: some View {
    if #available(iOS 17.0, *) {
      Button(intent: PlayerTransportIntent(action: action)) { icon }.buttonStyle(.plain)
    } else {
      icon
    }
  }

  private var icon: some View {
    GlyphView(glyph: glyph, size: 22, color: TapeWidgetColors.secondary)
      .frame(width: 44, height: 44)
      .contentShape(Rectangle())
      .accessibilityLabel(glyph == .previous ? "Previous track" : "Next track")
  }
}

/// Play or pause: the glyph in the page's color on a disc of the text's.
private struct ToggleButton: View {
  let isPlaying: Bool

  var body: some View {
    if #available(iOS 17.0, *) {
      Button(intent: PlayerTransportIntent(action: isPlaying ? .pause : .play)) { disc }.buttonStyle(.plain)
    } else {
      disc
    }
  }

  private var disc: some View {
    GlyphView(glyph: isPlaying ? .pause : .play, size: 22, color: TapeWidgetColors.background)
      .frame(width: 44, height: 44)
      .background(TapeWidgetColors.text, in: Circle())
      .accessibilityLabel(isPlaying ? "Pause" : "Play")
  }
}

private struct ArtworkView: View {
  let data: Data?
  let size: CGFloat

  var body: some View {
    ZStack {
      TapeWidgetColors.raised
      if let data, let image = UIImage(data: data) {
        Image(uiImage: image).resizable().aspectRatio(contentMode: .fill)
      } else {
        GlyphView(glyph: .waveform, size: size * 0.4, color: TapeWidgetColors.faint)
      }
    }
    .frame(width: size, height: size)
    // The player above the tab bar's corners.
    .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
  }
}

/// The app's icons (`assets/icons/player_*.svg`, `waveform.svg`), drawn on their 16-point grid.
private enum Glyph {
  case play, pause, previous, next, waveform
}

private struct GlyphView: View {
  let glyph: Glyph
  let size: CGFloat
  let color: Color

  var body: some View {
    Canvas { context, canvas in
      let k = canvas.width / 16
      func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x * k, y: y * k) }
      func rect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> CGRect {
        CGRect(x: x * k, y: y * k, width: w * k, height: h * k)
      }
      func triangle(_ a: CGPoint, _ b: CGPoint, _ c: CGPoint) -> Path {
        Path { $0.addLines([a, b, c]); $0.closeSubpath() }
      }
      var path = Path()
      switch glyph {
      case .play:
        path = triangle(point(4.8, 3.2), point(4.8, 12.8), point(12.6, 8))
      case .pause:
        path.addRect(rect(4.3, 3.4, 3, 9.2))
        path.addRect(rect(8.7, 3.4, 3, 9.2))
      case .next:
        path.addRect(rect(11, 3.4, 1.6, 9.2))
        path.addPath(triangle(point(3.6, 3.4), point(3.6, 12.6), point(10.6, 8)))
      case .previous:
        path.addRect(rect(3.4, 3.4, 1.6, 9.2))
        path.addPath(triangle(point(12.4, 3.4), point(12.4, 12.6), point(5.4, 8)))
      case .waveform:
        var lines = Path()
        for (x, top, bottom) in [(2.6, 6.6, 9.4), (5.3, 4.0, 12.0), (8.0, 2.0, 14.0), (10.7, 5.0, 11.0), (13.4, 6.6, 9.4)] {
          lines.move(to: point(x, top))
          lines.addLine(to: point(x, bottom))
        }
        context.stroke(lines, with: .color(color), lineWidth: 1.2 * k)
        return
      }
      context.fill(path, with: .color(color))
    }
    .frame(width: size, height: size)
  }
}

/// The app's font (`assets/fonts`, bundled with the extension by `plugins/with-ios-widgets.js`).
private enum TapeWidgetFonts {
  static let regular = "IBMPlexSans"
  static let semiBold = "IBMPlexSans-SmBld"
}

/// Tape's warm light/dark palette (`apps/mobile/src/components/theme.ts`).
private enum TapeWidgetColors {
  static let background = dynamic(light: 0xF6F3EE, dark: 0x15120E)
  static let surface = dynamic(light: 0xFBF9F5, dark: 0x1D1915)
  static let raised = dynamic(light: 0xE7E2D9, dark: 0x29241D)
  static let text = dynamic(light: 0x231F1A, dark: 0xEDE8DD)
  static let secondary = dynamic(light: 0x4F483E, dark: 0xC2B7A1)
  static let muted = dynamic(light: 0x6F675B, dark: 0xB2A892)
  static let faint = dynamic(light: 0x8A8174, dark: 0x8F8573)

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
