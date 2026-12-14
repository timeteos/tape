import AppIntents
import Foundation
#if !TAPE_WIDGET_EXTENSION
internal import TapeMobileBridge
#endif

public enum PlayerTransportAction: String, AppEnum, Sendable {
  case play
  case pause
  case next
  case previous

  public static var typeDisplayRepresentation: TypeDisplayRepresentation = "Playback Action"
  public static var caseDisplayRepresentations: [PlayerTransportAction: DisplayRepresentation] = [
    .play: "Play",
    .pause: "Pause",
    .next: "Next Track",
    .previous: "Previous Track",
  ]
}

/// Runs playback transport in Tape's app process in the background
/// (`AudioPlaybackIntent`) without surfacing in Shortcuts or Siri.
@available(iOS 17.0, *)
public struct PlayerTransportIntent: AudioPlaybackIntent {
  public static var title: LocalizedStringResource = "Control Tape Playback"
  public static var isDiscoverable: Bool { false }

  @Parameter(title: "Action")
  public var action: PlayerTransportAction

  public init() { self.action = .play }
  public init(action: PlayerTransportAction) { self.action = action }

  public func perform() async throws -> some IntentResult {
    #if !TAPE_WIDGET_EXTENSION
    let command = action.rawValue
    try await Task.detached(priority: .userInitiated) {
      try TapeMobileRuntime.shared.performTransport(command)
    }.value
    #endif
    return .result()
  }
}
