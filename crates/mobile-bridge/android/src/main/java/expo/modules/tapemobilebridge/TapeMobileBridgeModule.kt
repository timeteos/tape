package expo.modules.tapemobilebridge

import android.provider.Settings
import androidx.core.os.bundleOf
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File

class TapeMobileBridgeModule : Module() {
    override fun definition() = ModuleDefinition {
        Name("TapeMobileBridge")

        Events("onSnapshotChanged")

        OnStartObserving {
            ensureOpen()
            nativeStartObserving()
        }

        OnStopObserving {
            nativeStopObserving()
        }

        AsyncFunction("getSnapshot") {
            ensureOpen()
            nativeGetSnapshot()
        }

        AsyncFunction("setSearchQuery") { query: String ->
            ensureOpen()
            nativeSetSearchQuery(query)
        }

        AsyncFunction("setLibraryGroupBy") { groupBy: String ->
            ensureOpen()
            nativeSetLibraryGroupBy(groupBy)
        }

        AsyncFunction("setLibraryTrackVisibleRange") { start: Int, end: Int ->
            ensureOpen()
            nativeSetLibraryTrackVisibleRange(start, end)
        }

        AsyncFunction("setSelectedTags") { selectedTagIdsJson: String? ->
            ensureOpen()
            nativeSetSelectedTags(selectedTagIdsJson)
        }

        AsyncFunction("refreshLibrary") {
            ensureOpen()
            nativeRefreshLibrary()
        }

        AsyncFunction("selectTrack") { trackId: String ->
            ensureOpen()
            nativeSelectTrack(trackId)
        }

        AsyncFunction("playTrack") { trackId: String ->
            ensureOpen()
            nativePlayTrack(trackId)
        }

        AsyncFunction("activateTrackFromView") { trackId: String, shuffling: Boolean ->
            ensureOpen()
            nativeActivateTrackFromView(trackId, shuffling)
        }

        AsyncFunction("togglePlayback") {
            ensureOpen()
            nativeTogglePlayback()
        }

        AsyncFunction("seekPlayback") { positionMs: Double ->
            ensureOpen()
            nativeSeekPlayback(positionMs)
        }

        AsyncFunction("downloadTrack") { trackId: String ->
            ensureOpen()
            nativeDownloadTrack(trackId)
        }

        AsyncFunction("joinLibrary") { code: String ->
            ensureOpen()
            nativeJoinLibrary(code)
        }
        AsyncFunction("downloadLibrary") { ensureOpen(); nativeDownloadLibrary() }
        AsyncFunction("nextTrack") { ensureOpen(); nativeNextTrack() }
        AsyncFunction("previousTrack") { ensureOpen(); nativePreviousTrack() }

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
        val deviceName = Settings.Global.getString(context.contentResolver, "device_name")
            ?: android.os.Build.MODEL
            ?: "Android"
        val dbPath = File(baseDir, "tape.db").absolutePath

        expo.modules.tapediscovery.TapeMulticastLock.acquire(context)
        expo.modules.tapeplayer.TapePlayerHost.install(context)
        expo.modules.tapedownloader.TapeDownloaderHost.install(context)
        nativeOpen(deviceId, deviceName, dbPath, filesDir.absolutePath, cacheDir.absolutePath)
        isOpen = true
    }

    fun onSnapshotChanged() {
        sendEvent("onSnapshotChanged", bundleOf())
    }

    private external fun nativeOpen(deviceId: String, deviceName: String, dbPath: String, filesPath: String, cachePath: String)
    private external fun nativeGetSnapshot(): String
    private external fun nativeSetSearchQuery(query: String)
    private external fun nativeSetLibraryGroupBy(groupBy: String)
    private external fun nativeSetLibraryTrackVisibleRange(start: Int, end: Int)
    private external fun nativeSetSelectedTags(selectedTagIdsJson: String?)
    private external fun nativeRefreshLibrary()
    private external fun nativeSelectTrack(trackId: String)
    private external fun nativePlayTrack(trackId: String)
    private external fun nativeActivateTrackFromView(trackId: String, shuffling: Boolean)
    private external fun nativeTogglePlayback()
    private external fun nativeSeekPlayback(positionMs: Double)
    private external fun nativeDownloadTrack(trackId: String)
    private external fun nativeJoinLibrary(code: String)
    private external fun nativeDownloadLibrary()
    private external fun nativeNextTrack()
    private external fun nativePreviousTrack()
    private external fun nativeStartObserving()
    private external fun nativeStopObserving()

    companion object {
        private var isOpen = false

        init {
            System.loadLibrary("tape_mobile_bridge")
        }
    }
}
