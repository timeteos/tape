import ExpoModulesCore
import UIKit
import TapeDownloaderNative
import TapePlayerNative

private final class BridgeException: Exception, @unchecked Sendable {
  init(_ reason: String) {
    super.init(name: "TapeMobileBridge", description: reason)
  }
}

private final class BridgeObserver: SnapshotObserver, @unchecked Sendable {
  weak var module: TapeMobileBridgeModule?
  init(_ module: TapeMobileBridgeModule) { self.module = module }
  func onSnapshotChanged(json: String) throws {
    module?.sendEvent("onSnapshotChanged", ["json": json])
  }
}

public class TapeMobileBridgeModule: Module {
  private let openLock = NSLock()
  private var isOpen = false

  private func bridge<T>(_ body: () throws -> T) throws -> T {
    do {
      try ensureOpen()
      return try body()
    } catch MobileBridgeError.Failure(let reason) {
      throw BridgeException(reason)
    }
  }

  private func ensureOpen() throws {
    let identity = {
      (UIDevice.current.identifierForVendor?.uuidString ?? "unknown", TapeDeviceName.current())
    }
    let (id, name) = Thread.isMainThread ? identity() : DispatchQueue.main.sync(execute: identity)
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
    TapePlayerHost.install()
    try nativeOpen(machineId: "ios-\(id)", deviceName: name,
                   dbPath: base.appendingPathComponent("tape.db").path,
                   filesPath: files.path, cachePath: cache.path)
    isOpen = true
  }

  public func definition() -> ModuleDefinition {
    Name("TapeMobileBridge")
    Events("onSnapshotChanged")
    OnStartObserving {
      do { try self.bridge { try nativeStartObserving(observer: BridgeObserver(self)) } }
      catch { NSLog("[tape-mobile] observer failed: %@", String(describing: error)) }
    }
    OnStopObserving {
      do { try self.bridge { try nativeStopObserving() } }
      catch { NSLog("[tape-mobile] stop observing failed: %@", String(describing: error)) }
    }
    AsyncFunction("getSnapshot") { () throws -> String in
      try self.bridge { try nativeGetSnapshot() }
    }
    AsyncFunction("setLibraryGroupBy") { (groupBy: String) throws in
      try self.bridge { try nativeSetLibraryGroupBy(groupBy: groupBy) }
    }
    AsyncFunction("setLibrarySort") { (groupBy: String, attribute: String, ascending: Bool) throws in
      try self.bridge {
        try nativeSetLibrarySort(groupBy: groupBy, attribute: attribute, ascending: ascending)
      }
    }
    AsyncFunction("closePage") { () throws in
      try self.bridge { try nativeClosePage() }
    }
    AsyncFunction("setLibraryTrackVisibleRange") { (start: Int32, end: Int32) throws in
      try self.bridge { try nativeSetLibraryTrackVisibleRange(start: start, end: end) }
    }
    AsyncFunction("setSelectedTags") { (json: String?) throws in
      try self.bridge { try nativeSetSelectedTags(tagIdsJson: json) }
    }
    AsyncFunction("search") { (text: String) throws in
      try self.bridge { try nativeSearch(text: text) }
    }
    AsyncFunction("showAlbum") { (albumId: String) throws in
      try self.bridge { try nativeShowAlbum(albumId: albumId) }
    }
    AsyncFunction("showArtist") { (artistId: String) throws in
      try self.bridge { try nativeShowArtist(artistId: artistId) }
    }
    AsyncFunction("playTrack") { (trackId: String) throws in
      try self.bridge { try nativePlayTrack(trackId: trackId) }
    }
    AsyncFunction("queueSource") { (kind: String, id: String, next: Bool) throws in
      try self.bridge { try nativeQueueSource(kind: kind, id: id, next: next) }
    }
    AsyncFunction("confirmTracklistReplacement") { (requestId: String, replace: Bool) throws in
      try self.bridge { try nativeConfirmTracklistReplacement(requestId: requestId, replace: replace) }
    }
    AsyncFunction("playView") { (random: Bool) throws in
      try self.bridge { try nativePlayView(random: random) }
    }
    AsyncFunction("togglePlayback") { () throws in
      try self.bridge { try nativeTogglePlayback() }
    }
    AsyncFunction("seekPlayback") { (positionMs: Double) throws in
      try self.bridge { try nativeSeekPlayback(positionMs: positionMs) }
    }
    AsyncFunction("joinLibrary") { (code: String) throws in
      try self.bridge { try nativeJoinLibrary(code: code) }
    }
    AsyncFunction("download") { (scope: String, id: String) throws in
      try self.bridge { try nativeDownload(scope: scope, id: id) }
    }
    AsyncFunction("cancelDownloads") { (scope: String, id: String) throws in
      try self.bridge { try nativeCancelDownloads(scope: scope, id: id) }
    }
    AsyncFunction("cancelAllDownloads") { () throws in
      try self.bridge { try nativeCancelAllDownloads() }
    }
    AsyncFunction("clearDownloadFailures") { () throws in
      try self.bridge { try nativeClearDownloadFailures() }
    }
    AsyncFunction("deleteFiles") { (scope: String, id: String) throws in
      try self.bridge { try nativeDeleteFiles(scope: scope, id: id) }
    }
    AsyncFunction("planDownload") { (scope: String, id: String) throws -> String in
      try self.bridge { try nativePlanDownload(scope: scope, id: id) }
    }
    AsyncFunction("planRemoval") { (scope: String, id: String) throws -> String in
      try self.bridge { try nativePlanRemoval(scope: scope, id: id) }
    }
    AsyncFunction("storage") { (kind: String) throws -> String in
      try self.bridge { try nativeStorage(kind: kind) }
    }
    AsyncFunction("requestNotificationPermission") { () throws in
      try self.bridge { try nativeRequestNotificationPermission() }
    }
    AsyncFunction("refreshNotificationPermission") { () throws in
      try self.bridge { try nativeRefreshNotificationPermission() }
    }
    AsyncFunction("setNotificationPreferences") { (downloadErrors: Bool?, nowPlaying: Bool?) throws in
      try self.bridge { try nativeSetNotificationPreferences(downloadErrors: downloadErrors, nowPlaying: nowPlaying) }
    }
    AsyncFunction("nextTrack") { () throws in
      try self.bridge { try nativeNextTrack() }
    }
    AsyncFunction("previousTrack") { () throws in
      try self.bridge { try nativePreviousTrack() }
    }
  }
}
