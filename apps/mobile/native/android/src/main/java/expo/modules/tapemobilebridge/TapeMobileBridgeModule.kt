package expo.modules.tapemobilebridge

import uniffi.tapemobile.*
import uniffi.tapenotifications.installNotificationHost
import android.provider.Settings
import androidx.core.os.bundleOf
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File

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
        AsyncFunction("setLibraryGroupBy") { groupBy: String -> bridge { ensureOpen(); nativeSetLibraryGroupBy(groupBy) } }
        AsyncFunction("setLibrarySort") { groupBy: String, attribute: String, ascending: Boolean ->
            bridge { ensureOpen(); nativeSetLibrarySort(groupBy, attribute, ascending) }
        }
        AsyncFunction("closePage") { bridge { ensureOpen(); nativeClosePage() } }
        AsyncFunction("setLibraryVisibleRange") { start: Int, end: Int ->
            bridge { ensureOpen(); nativeSetLibraryVisibleRange(start, end) }
        }
        AsyncFunction("setSelectedTags") { selectedTagIdsJson: String? ->
            bridge { ensureOpen(); nativeSetSelectedTags(selectedTagIdsJson) }
        }
        AsyncFunction("setLocalOnly") { localOnly: Boolean -> bridge { ensureOpen(); nativeSetLocalOnly(localOnly) } }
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
        AsyncFunction("addAlbumToTag") { tagId: String, albumId: String ->
            bridge { ensureOpen(); nativeAddAlbumToTag(tagId, albumId) }
        }
        AsyncFunction("addTracksToTag") { tagId: String, trackIdsJson: String ->
            bridge { ensureOpen(); nativeAddTracksToTag(tagId, trackIdsJson) }
        }
        AsyncFunction("moveTracksInTag") { tagId: String, trackIdsJson: String, side: String, anchorTrackId: String ->
            bridge { ensureOpen(); nativeMoveTracksInTag(tagId, trackIdsJson, side, anchorTrackId) }
        }
        AsyncFunction("search") { text: String -> bridge { ensureOpen(); nativeSearch(text) } }
        AsyncFunction("showHome") { bridge { ensureOpen(); nativeShowHome() } }
        AsyncFunction("hideHome") { bridge { ensureOpen(); nativeHideHome() } }
        AsyncFunction("showAlbum") { albumId: String -> bridge { ensureOpen(); nativeShowAlbum(albumId) } }
        AsyncFunction("showArtist") { artistId: String -> bridge { ensureOpen(); nativeShowArtist(artistId) } }
        AsyncFunction("playTrack") { trackId: String -> bridge { ensureOpen(); nativePlayTrack(trackId) } }
        AsyncFunction("queueSource") { kind: String, id: String, next: Boolean ->
            bridge { ensureOpen(); nativeQueueSource(kind, id, next) }
        }
        AsyncFunction("confirmTracklistReplacement") { requestId: String, replace: Boolean ->
            bridge { ensureOpen(); nativeConfirmTracklistReplacement(requestId, replace) }
        }
        AsyncFunction("playView") { random: Boolean ->
            bridge { ensureOpen(); nativePlayView(random) }
        }
        AsyncFunction("playCollection") { kind: String, id: String, random: Boolean ->
            bridge { ensureOpen(); nativePlayCollection(kind, id, random) }
        }
        AsyncFunction("togglePlayback") { bridge { ensureOpen(); nativeTogglePlayback() } }
        AsyncFunction("seekPlayback") { positionMs: Double -> bridge { ensureOpen(); nativeSeekPlayback(positionMs) } }
        AsyncFunction("readTracklistPage") { tapeStart: Double?, addedStart: Double ->
            bridge { ensureOpen(); nativeReadTracklistPage(tapeStart, addedStart) }
        }
        AsyncFunction("activateTracklistEntry") { kind: String, index: Double ->
            bridge { ensureOpen(); nativeActivateTracklistEntry(kind, index) }
        }
        AsyncFunction("swapTracklistPlaces") { firstKind: String, firstIndex: Double, secondKind: String, secondIndex: Double ->
            bridge { ensureOpen(); nativeSwapTracklistPlaces(firstKind, firstIndex, secondKind, secondIndex) }
        }
        AsyncFunction("removeQueuedEntry") { index: Double -> bridge { ensureOpen(); nativeRemoveQueuedEntry(index) } }
        AsyncFunction("clearQueue") { bridge { ensureOpen(); nativeClearQueue() } }
        AsyncFunction("clearTracklist") { bridge { ensureOpen(); nativeClearTracklist() } }
        AsyncFunction("joinLibrary") { code: String -> bridge { ensureOpen(); nativeJoinLibrary(code) } }
        AsyncFunction("leaveLibrary") { bridge { ensureOpen(); nativeLeaveLibrary() } }
        AsyncFunction("download") { scope: String, id: String -> bridge { ensureOpen(); nativeDownload(scope, id) } }
        AsyncFunction("setAutoDownloadLibrary") { keep: Boolean ->
            bridge { ensureOpen(); nativeSetAutoDownloadLibrary(keep) }
        }
        AsyncFunction("setAutoDownloadTag") { tagId: String, keep: Boolean ->
            bridge { ensureOpen(); nativeSetAutoDownloadTag(tagId, keep) }
        }
        AsyncFunction("setAutoDownloadMargin") { bytes: Double -> bridge { ensureOpen(); nativeSetAutoDownloadMargin(bytes) } }
        AsyncFunction("cancelDownloads") { scope: String, id: String -> bridge { ensureOpen(); nativeCancelDownloads(scope, id) } }
        AsyncFunction("cancelAllDownloads") { bridge { ensureOpen(); nativeCancelAllDownloads() } }
        AsyncFunction("clearDownloadFailures") { bridge { ensureOpen(); nativeClearDownloadFailures() } }
        AsyncFunction("deleteFiles") { scope: String, id: String -> bridge { ensureOpen(); nativeDeleteFiles(scope, id) } }
        AsyncFunction("planDownload") { scope: String, id: String -> bridge { ensureOpen(); nativePlanDownload(scope, id) } }
        AsyncFunction("planRemoval") { scope: String, id: String -> bridge { ensureOpen(); nativePlanRemoval(scope, id) } }
        AsyncFunction("storage") { kind: String -> bridge { ensureOpen(); nativeStorage(kind) } }
        AsyncFunction("listeningStats") { period: String, back: Double ->
            bridge { ensureOpen(); nativeListeningStats(period, back) }
        }
        AsyncFunction("requestNotificationPermission") { bridge { ensureOpen(); nativeRequestNotificationPermission() } }
        AsyncFunction("refreshNotificationPermission") { bridge { ensureOpen(); nativeRefreshNotificationPermission() } }
        AsyncFunction("setNotificationPreferences") { downloadErrors: Boolean?, nowPlaying: Boolean? ->
            bridge { ensureOpen(); nativeSetNotificationPreferences(downloadErrors, nowPlaying) }
        }
        AsyncFunction("nextTrack") { bridge { ensureOpen(); nativeNextTrack() } }
        AsyncFunction("previousTrack") { bridge { ensureOpen(); nativePreviousTrack() } }
    }

    @Synchronized
    private fun ensureOpen() {
        if (isOpen) {
            return
        }

        val context = appContext.reactContext
            ?: throw IllegalStateException("React context is not available")
        val baseDir = File(context.filesDir, "tape")
        val filesDir = File(baseDir, "files")
        val cacheDir = File(context.cacheDir, "tape")
        if (!filesDir.exists() && !filesDir.mkdirs()) {
            throw IllegalStateException("Could not create Tape files directory: ${filesDir.absolutePath}")
        }
        if (!cacheDir.exists() && !cacheDir.mkdirs()) {
            throw IllegalStateException("Could not create Tape cache directory: ${cacheDir.absolutePath}")
        }

        val androidId = Settings.Secure.getString(context.contentResolver, Settings.Secure.ANDROID_ID)
        val deviceId = "android-${androidId ?: "unknown"}"
        val deviceName = TapeDeviceName.current(context)
        val dbPath = File(baseDir, "tape.db").absolutePath

        expo.modules.tapediscovery.TapeMulticastLock.acquire(context)
        expo.modules.tapeplayer.TapePlayerHost.install(context)
        expo.modules.tapedownloader.TapeDownloaderHost.install(context)
        installNotificationHost(TapeNotificationHost(context.applicationContext, appContext))
        nativeOpen(deviceId, deviceName, dbPath, filesDir.absolutePath, cacheDir.absolutePath)
        isOpen = true
    }

    companion object {
        private var isOpen = false

        init {
            System.loadLibrary("tape_mobile")
        }
    }
}
