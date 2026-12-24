import ExpoModulesCore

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
  private func bridge<T>(_ body: () throws -> T) throws -> T {
    do {
      try TapeMobileRuntime.shared.ensureOpen()
      return try body()
    } catch MobileBridgeError.Failure(let reason) {
      throw BridgeException(reason)
    }
  }

  public func definition() -> ModuleDefinition {
    Name("TapeMobileBridge")
    Events("onSnapshotChanged")
    View(OutputPickerView.self) {
      Prop("color") { (view: OutputPickerView, color: UIColor) in view.color = color }
      Prop("activeColor") { (view: OutputPickerView, color: UIColor) in view.activeColor = color }
    }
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
    AsyncFunction("dispatchLibrary") { (json: String) throws in
      try self.bridge { try nativeDispatchLibrary(json: json) }
    }
    AsyncFunction("dispatchPlayback") { (json: String) throws in
      try self.bridge { try nativeDispatchPlayback(json: json) }
    }
    AsyncFunction("createTag") { (name: String, contentKind: String?, contentId: String?) throws in
      try self.bridge {
        try nativeCreateTag(name: name, contentKind: contentKind, contentId: contentId)
      }
    }
    AsyncFunction("renameTag") { (tagId: String, name: String) throws in
      try self.bridge { try nativeRenameTag(tagId: tagId, name: name) }
    }
    AsyncFunction("deleteTag") { (tagId: String) throws in
      try self.bridge { try nativeDeleteTag(tagId: tagId) }
    }
    AsyncFunction("setTagDescription") { (tagId: String, description: String?) throws in
      try self.bridge { try nativeSetTagDescription(tagId: tagId, description: description) }
    }
    AsyncFunction("loadTrackTags") { (trackId: String) throws in
      try self.bridge { try nativeLoadTrackTags(trackId: trackId) }
    }
    AsyncFunction("toggleTrackTag") { (trackId: String, tagId: String) throws in
      try self.bridge { try nativeToggleTrackTag(trackId: trackId, tagId: tagId) }
    }
    AsyncFunction("setTagImage") { (tagId: String, path: String) throws in
      try self.bridge { try nativeSetTagImage(tagId: tagId, path: path) }
    }
    AsyncFunction("generatePicture") { () throws -> String in
      try self.bridge { try nativeGeneratePicture() }
    }
    AsyncFunction("addAlbumsToTag") { (tagId: String, albumIdsJson: String) throws in
      try self.bridge { try nativeAddAlbumsToTag(tagId: tagId, albumIdsJson: albumIdsJson) }
    }
    AsyncFunction("addArtistsToTag") { (tagId: String, artistIdsJson: String) throws in
      try self.bridge { try nativeAddArtistsToTag(tagId: tagId, artistIdsJson: artistIdsJson) }
    }
    AsyncFunction("addTracksToTag") { (tagId: String, trackIdsJson: String) throws in
      try self.bridge { try nativeAddTracksToTag(tagId: tagId, trackIdsJson: trackIdsJson) }
    }
    AsyncFunction("removeTracksFromTag") { (tagId: String, trackIdsJson: String) throws in
      try self.bridge { try nativeRemoveTracksFromTag(tagId: tagId, trackIdsJson: trackIdsJson) }
    }
    AsyncFunction("moveTracksInTag") { (tagId: String, trackIdsJson: String, side: String, anchorTrackId: String) throws in
      try self.bridge { try nativeMoveTracksInTag(tagId: tagId, trackIdsJson: trackIdsJson, side: side, anchorTrackId: anchorTrackId) }
    }
    AsyncFunction("search") { (text: String) throws in
      try self.bridge { try nativeSearch(text: text) }
    }
    AsyncFunction("recordSearchHistory") { (kind: String, id: String) throws in
      try self.bridge { try nativeRecordSearchHistory(kind: kind, id: id) }
    }
    AsyncFunction("clearSearchHistory") { () throws in
      try self.bridge { try nativeClearSearchHistory() }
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
    AsyncFunction("playCollection") { (kind: String, id: String, random: Bool) throws in
      try self.bridge { try nativePlayCollection(kind: kind, id: id, random: random) }
    }
    AsyncFunction("togglePlayback") { () throws in
      try self.bridge { try nativeTogglePlayback() }
    }
    AsyncFunction("clearQueue") { () throws in
      try self.bridge { try nativeClearQueue() }
    }
    AsyncFunction("clearTracklist") { () throws in
      try self.bridge { try nativeClearTracklist() }
    }
    AsyncFunction("joinLibrary") { (code: String) throws in
      try self.bridge { try nativeJoinLibrary(code: code) }
    }
    AsyncFunction("createLibrary") { (name: String) throws in
      try self.bridge { try nativeCreateLibrary(name: name) }
    }
    AsyncFunction("leaveLibrary") { () throws in
      try self.bridge { try nativeLeaveLibrary() }
    }
    AsyncFunction("refreshDeviceName") { () throws in
      try self.bridge { try nativeRefreshDeviceName() }
    }
    AsyncFunction("setForeground") { (foreground: Bool) throws in
      try self.bridge { try nativeSetForeground(foreground: foreground) }
    }
    AsyncFunction("syncNow") { () throws in
      try self.bridge { try nativeSyncNow() }
    }
    AsyncFunction("inviteDevice") { () throws in
      try self.bridge { try nativeInviteDevice() }
    }
    AsyncFunction("cancelInvitation") { () throws in
      try self.bridge { try nativeCancelInvitation() }
    }
    AsyncFunction("removeDevice") { (deviceId: String) throws in
      try self.bridge { try nativeRemoveDevice(deviceId: deviceId) }
    }
    AsyncFunction("download") { (scope: String, id: String) throws in
      try self.bridge { try nativeDownload(scope: scope, id: id) }
    }
    AsyncFunction("setAutoDownloadLibrary") { (keep: Bool) throws in
      try self.bridge { try nativeSetAutoDownloadLibrary(keep: keep) }
    }
    AsyncFunction("setAutoDownloadTag") { (tagId: String, keep: Bool) throws in
      try self.bridge { try nativeSetAutoDownloadTag(tagId: tagId, keep: keep) }
    }
    AsyncFunction("setTheme") { (theme: String) throws in
      try self.bridge { try nativeSetTheme(theme: theme) }
    }
    AsyncFunction("setRailSide") { (side: String) throws in
      try self.bridge { try nativeSetRailSide(side: side) }
    }
    AsyncFunction("setVolumeNormalization") { (on: Bool) throws in
      try self.bridge { try nativeSetVolumeNormalization(on: on) }
    }
    AsyncFunction("setTelemetry") { (on: Bool) throws in
      try self.bridge { try nativeSetTelemetry(on: on) }
    }
    Function("appVersion") { () -> String in TapeMobileRuntime.appVersion() }
    AsyncFunction("recentLog") { () -> String in nativeRecentLog() }
    AsyncFunction("telemetryPreview") { () throws -> String in
      try self.bridge { try nativeTelemetryPreview() }
    }
    AsyncFunction("setAutoDownloadMargin") { (bytes: Double) throws in
      try self.bridge { try nativeSetAutoDownloadMargin(bytes: bytes) }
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

    AsyncFunction("deleteTracks") { (scope: String, id: String) throws in
      try self.bridge { try nativeDeleteTracks(scope: scope, id: id) }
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
    AsyncFunction("listeningStats") { (range: String) throws -> String in
      try self.bridge { try nativeListeningStats(range: range) }
    }
    AsyncFunction("requestNotificationPermission") { () throws in
      try self.bridge { try nativeRequestNotificationPermission() }
    }
    AsyncFunction("refreshNotificationPermission") { () throws in
      try self.bridge { try nativeRefreshNotificationPermission() }
    }
    AsyncFunction("setNotificationPreferences") { (downloadErrors: Bool) throws in
      try self.bridge { try nativeSetNotificationPreferences(downloadErrors: downloadErrors) }
    }
    AsyncFunction("nextTrack") { () throws in
      try self.bridge { try nativeNextTrack() }
    }
    AsyncFunction("previousTrack") { () throws in
      try self.bridge { try nativePreviousTrack() }
    }
    // A popup opens over the app while the finger that opened it still
    // drives the views under it: cancel the recognizers holding a touch, so
    // nothing behind moves. They take no more of that touch.
    Function("cancelTouches") {
      DispatchQueue.main.async {
        for scene in UIApplication.shared.connectedScenes {
          for window in (scene as? UIWindowScene)?.windows ?? [] {
            Self.cancelTouches(in: window)
          }
        }
      }
    }
  }

  private static func cancelTouches(in view: UIView) {
    for recognizer in view.gestureRecognizers ?? [] where recognizer.isEnabled && recognizer.numberOfTouches > 0 {
      recognizer.isEnabled = false
      recognizer.isEnabled = true
    }
    for subview in view.subviews {
      cancelTouches(in: subview)
    }
  }
}
