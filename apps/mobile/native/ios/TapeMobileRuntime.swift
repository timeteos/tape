import ExpoModulesCore
import Foundation
import TapeDownloaderNative
import TapeRendezvousNative
import TapePlayerNative
import UIKit

private final class RuntimeWidgetObserver: WidgetPlayerObserver, @unchecked Sendable {
  func onWidgetPlayerChanged(player: WidgetPlayerDto?) throws {
    if let player {
      PlayerWidgetStore.save(
        title: player.title,
        artist: player.artist,
        album: player.album,
        isPlaying: player.playing,
        artworkPath: player.artworkPath
      )
    } else {
      PlayerWidgetStore.clear()
    }
  }
}

/// Process-wide native entry point into Rust, usable both from the Expo module
/// and headlessly from background AppIntents (widgets) before React Native starts.
public final class TapeMobileRuntime: @unchecked Sendable {
  public static let shared = TapeMobileRuntime()

  private let openLock = NSLock()
  private var isOpen = false
  private let remoteCommandQueue = DispatchQueue(label: "tape.mobile.remote-command", qos: .userInitiated)

  private init() {}

  public func ensureOpen() throws {
    let identity = {
      (UIDevice.current.identifierForVendor?.uuidString ?? "unknown", TapeDeviceName.current(),
       "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion)",
       Float(UIScreen.main.scale))
    }
    let (id, name, os, scale) = Thread.isMainThread ? identity() : DispatchQueue.main.sync(execute: identity)
    openLock.lock()
    defer { openLock.unlock() }
    if isOpen { return }
    let manager = FileManager.default
    let base = try manager.url(for: .applicationSupportDirectory, in: .userDomainMask,
                               appropriateFor: nil, create: true).appendingPathComponent("tape")
    var files = base.appendingPathComponent("files")
    let cache = try manager.url(for: .cachesDirectory, in: .userDomainMask,
                                appropriateFor: nil, create: true).appendingPathComponent("tape")
    try manager.createDirectory(at: files, withIntermediateDirectories: true)
    try manager.createDirectory(at: cache, withIntermediateDirectories: true)
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    try files.setResourceValues(values)
    TapeDownloaderHost.install()
    TapeRendezvousHost.install()
    TapePlayerHost.install()
    try nativeOpen(machineId: "ios-\(id)", deviceName: name,
                   dbPath: base.appendingPathComponent("tape.db").path,
                   filesPath: files.path, cachePath: cache.path)
    try nativeSendStartupTelemetry(appVersion: Self.appVersion(), osVersion: os, displayScale: scale)
    try nativeObserveWidgetPlayer(observer: RuntimeWidgetObserver())
    isOpen = true
  }

  /// The release and build, e.g. "1.0.0 (42)", for the telemetry ping.
  private static func appVersion() -> String {
    let info = Bundle.main.infoDictionary
    let release = info?["CFBundleShortVersionString"] as? String ?? "unknown"
    let build = info?["CFBundleVersion"] as? String ?? "unknown"
    return "\(release) (\(build))"
  }

  /// Dispatches an explicit transport command, waits (bounded in Rust) for the
  /// player view to settle, and persists the resulting snapshot before returning.
  public func performTransport(_ action: String) throws {
    let transport: WidgetTransport
    switch action {
    case "play": transport = .play
    case "pause": transport = .pause
    case "next": transport = .next
    case "previous": transport = .previous
    default: return
    }
    try ensureOpen()
    if let player = try nativeWidgetTransport(action: transport) {
      PlayerWidgetStore.save(
        title: player.title,
        artist: player.artist,
        album: player.album,
        isPlaying: player.playing,
        artworkPath: player.artworkPath,
        sync: true
      )
    } else {
      PlayerWidgetStore.clear(sync: true)
    }
  }

  /// Handles a system remote command (AirPods/Bluetooth/Lock Screen) received
  /// before `TapePlayer` exists — e.g. when iOS launches the app in the
  /// background after jetsam or right after launch with a persisted tracklist.
  /// Holds a background task assertion until Rust opens, dispatches the
  /// command, and `TapePlayerHost` finishes activating `AVAudioSession` and
  /// starting playback.
  public func handleColdRemoteCommand(_ command: ColdRemoteCommand) {
    let task = BackgroundTask(name: "tape-remote-command-\(command.rawValue)")
    remoteCommandQueue.async {
      do {
        try self.performTransport(command.rawValue)
      } catch {
        NSLog("[tape-mobile] cold remote command %@ failed: %@", command.rawValue, String(describing: error))
      }
      TapePlayerHost.shared.flush { task.end() }
    }
  }
}

/// Holds one `UIBackgroundTaskIdentifier` and ends it at most once on main.
private final class BackgroundTask: @unchecked Sendable {
  private var id: UIBackgroundTaskIdentifier = .invalid
  private let name: String

  init(name: String) {
    self.name = name
    let begin = {
      self.id = UIApplication.shared.beginBackgroundTask(withName: name) {
        NSLog("[tape-mobile] background task expired: %@", name)
        self.endOnMain()
      }
    }
    if Thread.isMainThread { begin() } else { DispatchQueue.main.sync(execute: begin) }
  }

  func end() {
    if Thread.isMainThread { endOnMain() } else { DispatchQueue.main.async { self.endOnMain() } }
  }

  private func endOnMain() {
    guard id != .invalid else { return }
    let current = id
    id = .invalid
    UIApplication.shared.endBackgroundTask(current)
  }
}

public final class TapeMobileAppDelegate: ExpoAppDelegateSubscriber {
  public func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
  ) -> Bool {
    TapePlayerHost.shared.registerRemoteControls { command in
      TapeMobileRuntime.shared.handleColdRemoteCommand(command)
    }
    return true
  }
}
