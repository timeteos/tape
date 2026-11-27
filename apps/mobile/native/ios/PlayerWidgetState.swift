import Foundation
import WidgetKit

/// Compact playback snapshot shared between Tape and the WidgetKit extension
/// via a single atomic file in the App Group container.
struct PlayerWidgetState: Codable, Equatable, Sendable {
  let title: String
  let artist: String
  let album: String?
  let isPlaying: Bool
  /// Tape's existing 256px JPEG thumbnail bytes, embedded so the extension reads
  /// one atomic file with no extra artwork directory or image resizing.
  let artworkData: Data?
}

enum PlayerWidgetStore {
  static let widgetKind = "TapePlayerWidget"
  private static let fileName = "player-widget.json"
  private static let queue = DispatchQueue(label: "tape.widget-store", qos: .utility)

  private static var appGroupId: String {
    (Bundle.main.object(forInfoDictionaryKey: "TapeAppGroup") as? String)
      ?? "group.com.timo-obrecht.tape"
  }

  private static var fileURL: URL? {
    FileManager.default
      .containerURL(forSecurityApplicationGroupIdentifier: appGroupId)?
      .appendingPathComponent(fileName)
  }

  static func load() -> PlayerWidgetState? {
    guard let url = fileURL, let data = try? Data(contentsOf: url) else { return nil }
    return try? JSONDecoder().decode(PlayerWidgetState.self, from: data)
  }

  static func save(
    title: String,
    artist: String,
    album: String?,
    isPlaying: Bool,
    artworkPath: String?,
    sync: Bool = false
  ) {
    let work = {
      let artwork = artworkPath.flatMap { try? Data(contentsOf: URL(fileURLWithPath: $0)) }
      let state = PlayerWidgetState(
        title: title,
        artist: artist,
        album: album,
        isPlaying: isPlaying,
        artworkData: artwork
      )
      write(state)
    }
    if sync { queue.sync(execute: work) } else { queue.async(execute: work) }
  }

  static func clear(sync: Bool = false) {
    let work = { write(nil) }
    if sync { queue.sync(execute: work) } else { queue.async(execute: work) }
  }

  private static func write(_ state: PlayerWidgetState?) {
    guard let url = fileURL else { return }
    let ok: Bool
    if let state {
      if let data = try? JSONEncoder().encode(state) {
        ok = (try? data.write(to: url, options: .atomic)) != nil
      } else {
        ok = false
      }
    } else {
      let fm = FileManager.default
      ok = !fm.fileExists(atPath: url.path) || (try? fm.removeItem(at: url)) != nil
    }
    if ok {
      WidgetCenter.shared.reloadTimelines(ofKind: widgetKind)
    }
  }
}
