package expo.modules.tapemobilebridge

import uniffi.tapemobile.*
import androidx.core.os.bundleOf
import androidx.mediarouter.app.SystemOutputSwitcherDialogController
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

/** JavaScript sees Rust's error message as before, not the generated class. */
internal inline fun <T> bridge(block: () -> T): T =
    try {
        block()
    } catch (error: MobileBridgeException.Failure) {
        throw RuntimeException(error.reason)
    }

class TapeMobileBridgeModule : Module() {
    override fun definition() = ModuleDefinition {
        Name("TapeMobileBridge")

        Events("onSnapshotChanged")

        OnStartObserving {
            bridge {
                ensureOpen()
                nativeStartObserving(object : SnapshotObserver {
                    override fun onSnapshotChanged(json: String) {
                        this@TapeMobileBridgeModule.sendEvent("onSnapshotChanged", bundleOf("json" to json))
                    }
                })
            }
        }

        OnStopObserving {
            bridge { nativeStopObserving() }
        }

        AsyncFunction("getSnapshot") { bridge { ensureOpen(); nativeGetSnapshot() } }
        AsyncFunction("dispatchLibrary") { json: String ->
            bridge { ensureOpen(); nativeDispatchLibrary(json) }
        }
        AsyncFunction("dispatchPlayback") { json: String ->
            bridge { ensureOpen(); nativeDispatchPlayback(json) }
        }
        AsyncFunction("closePage") { bridge { ensureOpen(); nativeClosePage() } }
        AsyncFunction("createTag") { name: String, contentKind: String?, contentId: String? ->
            bridge { ensureOpen(); nativeCreateTag(name, contentKind, contentId) }
        }
        AsyncFunction("renameTag") { tagId: String, name: String ->
            bridge { ensureOpen(); nativeRenameTag(tagId, name) }
        }
        AsyncFunction("deleteTag") { tagId: String ->
            bridge { ensureOpen(); nativeDeleteTag(tagId) }
        }
        AsyncFunction("setTagDescription") { tagId: String, description: String? ->
            bridge { ensureOpen(); nativeSetTagDescription(tagId, description) }
        }
        AsyncFunction("loadTrackTags") { trackId: String ->
            bridge { ensureOpen(); nativeLoadTrackTags(trackId) }
        }
        AsyncFunction("toggleTrackTag") { trackId: String, tagId: String ->
            bridge { ensureOpen(); nativeToggleTrackTag(trackId, tagId) }
        }
        AsyncFunction("setTagImage") { tagId: String, path: String? ->
            bridge { ensureOpen(); nativeSetTagImage(tagId, path) }
        }
        AsyncFunction("addAlbumsToTag") { tagId: String, albumIdsJson: String ->
            bridge { ensureOpen(); nativeAddAlbumsToTag(tagId, albumIdsJson) }
        }
        AsyncFunction("addArtistsToTag") { tagId: String, artistIdsJson: String ->
            bridge { ensureOpen(); nativeAddArtistsToTag(tagId, artistIdsJson) }
        }
        AsyncFunction("addTracksToTag") { tagId: String, trackIdsJson: String ->
            bridge { ensureOpen(); nativeAddTracksToTag(tagId, trackIdsJson) }
        }
        AsyncFunction("removeTracksFromTag") { tagId: String, trackIdsJson: String ->
            bridge { ensureOpen(); nativeRemoveTracksFromTag(tagId, trackIdsJson) }
        }
        AsyncFunction("moveTracksInTag") { tagId: String, trackIdsJson: String, side: String, anchorTrackId: String ->
            bridge { ensureOpen(); nativeMoveTracksInTag(tagId, trackIdsJson, side, anchorTrackId) }
        }
        AsyncFunction("search") { text: String -> bridge { ensureOpen(); nativeSearch(text) } }
        AsyncFunction("recordSearchHistory") { kind: String, id: String ->
            bridge { ensureOpen(); nativeRecordSearchHistory(kind, id) }
        }
        AsyncFunction("clearSearchHistory") { bridge { ensureOpen(); nativeClearSearchHistory() } }
        AsyncFunction("showHome") { bridge { ensureOpen(); nativeShowHome() } }
        AsyncFunction("showAlbum") { albumId: String -> bridge { ensureOpen(); nativeShowAlbum(albumId) } }
        AsyncFunction("showArtist") { artistId: String -> bridge { ensureOpen(); nativeShowArtist(artistId) } }
        AsyncFunction("playTrack") { trackId: String -> bridge { ensureOpen(); nativePlayTrack(trackId) } }
        AsyncFunction("queueSource") { kind: String, id: String, next: Boolean ->
            bridge { ensureOpen(); nativeQueueSource(kind, id, next) }
        }
        AsyncFunction("confirmTracklistReplacement") { requestId: String, replace: Boolean ->
            bridge { ensureOpen(); nativeConfirmTracklistReplacement(requestId, replace) }
        }
        AsyncFunction("playCollection") { kind: String, id: String, random: Boolean ->
            bridge { ensureOpen(); nativePlayCollection(kind, id, random) }
        }
        AsyncFunction("togglePlayback") { bridge { ensureOpen(); nativeTogglePlayback() } }
        AsyncFunction("clearQueue") { bridge { ensureOpen(); nativeClearQueue() } }
        AsyncFunction("clearTracklist") { bridge { ensureOpen(); nativeClearTracklist() } }
        AsyncFunction("joinLibrary") { code: String -> bridge { ensureOpen(); nativeJoinLibrary(code) } }
        AsyncFunction("leaveLibrary") { bridge { ensureOpen(); nativeLeaveLibrary() } }
        AsyncFunction("refreshDeviceName") { bridge { ensureOpen(); nativeRefreshDeviceName() } }
        AsyncFunction("setForeground") { foreground: Boolean ->
            bridge { ensureOpen(); nativeSetForeground(foreground) }
        }
        AsyncFunction("syncNow") { bridge { ensureOpen(); nativeSyncNow() } }
        AsyncFunction("inviteDevice") { bridge { ensureOpen(); nativeInviteDevice() } }
        AsyncFunction("cancelInvitation") { bridge { ensureOpen(); nativeCancelInvitation() } }
        AsyncFunction("removeDevice") { deviceId: String -> bridge { ensureOpen(); nativeRemoveDevice(deviceId) } }
        AsyncFunction("download") { scope: String, id: String -> bridge { ensureOpen(); nativeDownload(scope, id) } }
        AsyncFunction("setAutoDownloadLibrary") { keep: Boolean ->
            bridge { ensureOpen(); nativeSetAutoDownloadLibrary(keep) }
        }
        AsyncFunction("setAutoDownloadTag") { tagId: String, keep: Boolean ->
            bridge { ensureOpen(); nativeSetAutoDownloadTag(tagId, keep) }
        }
        AsyncFunction("setTheme") { theme: String -> bridge { ensureOpen(); nativeSetTheme(theme) } }
        AsyncFunction("setRailSide") { side: String -> bridge { ensureOpen(); nativeSetRailSide(side) } }
        AsyncFunction("setAutoDownloadMargin") { bytes: Double -> bridge { ensureOpen(); nativeSetAutoDownloadMargin(bytes) } }
        AsyncFunction("cancelDownloads") { scope: String, id: String -> bridge { ensureOpen(); nativeCancelDownloads(scope, id) } }
        AsyncFunction("cancelAllDownloads") { bridge { ensureOpen(); nativeCancelAllDownloads() } }
        AsyncFunction("clearDownloadFailures") { bridge { ensureOpen(); nativeClearDownloadFailures() } }
        AsyncFunction("deleteTracks") { scope: String, id: String -> bridge { ensureOpen(); nativeDeleteTracks(scope, id) } }
        AsyncFunction("deleteFiles") { scope: String, id: String -> bridge { ensureOpen(); nativeDeleteFiles(scope, id) } }
        AsyncFunction("planDownload") { scope: String, id: String -> bridge { ensureOpen(); nativePlanDownload(scope, id) } }
        AsyncFunction("planRemoval") { scope: String, id: String -> bridge { ensureOpen(); nativePlanRemoval(scope, id) } }
        AsyncFunction("storage") { kind: String -> bridge { ensureOpen(); nativeStorage(kind) } }
        AsyncFunction("listeningStats") { period: String, back: Double ->
            bridge { ensureOpen(); nativeListeningStats(period, back) }
        }
        AsyncFunction("requestNotificationPermission") { bridge { ensureOpen(); nativeRequestNotificationPermission() } }
        AsyncFunction("refreshNotificationPermission") { bridge { ensureOpen(); nativeRefreshNotificationPermission() } }
        AsyncFunction("setNotificationPreferences") { downloadErrors: Boolean ->
            bridge { ensureOpen(); nativeSetNotificationPreferences(downloadErrors) }
        }
        AsyncFunction("nextTrack") { bridge { ensureOpen(); nativeNextTrack() } }
        AsyncFunction("previousTrack") { bridge { ensureOpen(); nativePreviousTrack() } }
        // The system's output switcher (Bluetooth, Cast, the phone), as the
        // media notification opens it; Bluetooth settings before Android 11.
        Function("showOutputSwitcher") {
            val context = appContext.currentActivity ?: appContext.reactContext
                ?: throw IllegalStateException("React context is not available")
            SystemOutputSwitcherDialogController.showDialog(context)
        }
    }

    private fun ensureOpen() {
        val context = appContext.reactContext
            ?: throw IllegalStateException("React context is not available")
        TapeMobileRuntime.ensureOpen(context, appContext)
    }
}
