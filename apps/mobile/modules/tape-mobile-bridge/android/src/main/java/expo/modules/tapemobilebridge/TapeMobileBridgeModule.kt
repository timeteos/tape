package expo.modules.tapemobilebridge

import android.provider.Settings
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File

class TapeMobileBridgeModule : Module() {
    override fun definition() = ModuleDefinition {
        Name("TapeMobileBridge")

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

        AsyncFunction("selectTrack") { trackId: String ->
            ensureOpen()
            nativeSelectTrack(trackId)
        }

        AsyncFunction("playTrack") { trackId: String ->
            ensureOpen()
            nativePlayTrack(trackId)
        }

        AsyncFunction("togglePlayback") {
            ensureOpen()
            nativeTogglePlayback()
        }

        AsyncFunction("seekPlayback") { positionMs: Double ->
            ensureOpen()
            nativeSeekPlayback(positionMs)
        }

        AsyncFunction("downloadTrackFromMainNode") { trackId: String ->
            ensureOpen()
            nativeDownloadTrackFromMainNode(trackId)
        }

        AsyncFunction("startLibraryDiscovery") {
            ensureOpen()
            nativeStartLibraryDiscovery()
        }

        AsyncFunction("submitPairingCode") { code: String ->
            ensureOpen()
            nativeSubmitPairingCode(code)
        }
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
        val dbPath = File(baseDir, "tape.db").absolutePath

        nativeOpen(deviceId, dbPath, filesDir.absolutePath, cacheDir.absolutePath)
        isOpen = true
    }

    private external fun nativeOpen(deviceId: String, dbPath: String, filesPath: String, cachePath: String)
    private external fun nativeGetSnapshot(): String
    private external fun nativeSetSearchQuery(query: String)
    private external fun nativeSetLibraryGroupBy(groupBy: String)
    private external fun nativeSetLibraryTrackVisibleRange(start: Int, end: Int)
    private external fun nativeSelectTrack(trackId: String)
    private external fun nativePlayTrack(trackId: String)
    private external fun nativeTogglePlayback()
    private external fun nativeSeekPlayback(positionMs: Double)
    private external fun nativeDownloadTrackFromMainNode(trackId: String)
    private external fun nativeStartLibraryDiscovery()
    private external fun nativeSubmitPairingCode(code: String)

    companion object {
        private var isOpen = false

        init {
            System.loadLibrary("tape_mobile_bridge")
        }
    }
}
