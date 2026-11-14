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
        AsyncFunction("setLibraryTrackVisibleRange") { start: Int, end: Int ->
            bridge { ensureOpen(); nativeSetLibraryTrackVisibleRange(start, end) }
        }
        AsyncFunction("setSelectedTags") { selectedTagIdsJson: String? ->
            bridge { ensureOpen(); nativeSetSelectedTags(selectedTagIdsJson) }
        }
        AsyncFunction("search") { text: String -> bridge { ensureOpen(); nativeSearch(text) } }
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
        AsyncFunction("togglePlayback") { bridge { ensureOpen(); nativeTogglePlayback() } }
        AsyncFunction("seekPlayback") { positionMs: Double -> bridge { ensureOpen(); nativeSeekPlayback(positionMs) } }
        AsyncFunction("joinLibrary") { code: String -> bridge { ensureOpen(); nativeJoinLibrary(code) } }
        AsyncFunction("download") { scope: String, id: String -> bridge { ensureOpen(); nativeDownload(scope, id) } }
        AsyncFunction("cancelDownloads") { scope: String, id: String -> bridge { ensureOpen(); nativeCancelDownloads(scope, id) } }
        AsyncFunction("cancelAllDownloads") { bridge { ensureOpen(); nativeCancelAllDownloads() } }
        AsyncFunction("clearDownloadFailures") { bridge { ensureOpen(); nativeClearDownloadFailures() } }
        AsyncFunction("deleteFiles") { scope: String, id: String -> bridge { ensureOpen(); nativeDeleteFiles(scope, id) } }
        AsyncFunction("planDownload") { scope: String, id: String -> bridge { ensureOpen(); nativePlanDownload(scope, id) } }
        AsyncFunction("planRemoval") { scope: String, id: String -> bridge { ensureOpen(); nativePlanRemoval(scope, id) } }
        AsyncFunction("storage") { kind: String -> bridge { ensureOpen(); nativeStorage(kind) } }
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
