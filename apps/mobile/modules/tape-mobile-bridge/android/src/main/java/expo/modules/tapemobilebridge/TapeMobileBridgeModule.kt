package expo.modules.tapemobilebridge

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.core.os.bundleOf
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicReference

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
        val deviceName = Settings.Global.getString(context.contentResolver, "device_name")
            ?: android.os.Build.MODEL
            ?: "Android"
        val dbPath = File(baseDir, "tape.db").absolutePath

        nativeOpen(deviceId, deviceName, dbPath, filesDir.absolutePath, cacheDir.absolutePath)
        isOpen = true
    }

    fun media3Load(path: String, title: String, artist: String, durationMs: Long, startPositionMs: Long) {
        val context = reactContext()
        TapeMedia3Playback.runOnMainSync {
            val player = TapeMedia3Playback.ensurePlayer(context)
            val metadata = MediaMetadata.Builder()
                .setTitle(title)
                .setArtist(artist)
                .build()
            val mediaItem = MediaItem.Builder()
                .setUri(Uri.fromFile(File(path)))
                .setMediaId(path)
                .setMediaMetadata(metadata)
                .build()

            player.stop()
            player.clearMediaItems()
            player.setMediaItem(mediaItem, startPositionMs.coerceAtLeast(0L))
            player.prepare()
        }
    }

    fun media3Play() {
        val context = reactContext()
        TapeMedia3Playback.runOnMainSync {
            TapeMedia3Playback.ensurePlayer(context).play()
            TapePlaybackService.start(context)
        }
    }

    fun media3Pause() {
        TapeMedia3Playback.runOnMainSync {
            TapeMedia3Playback.playerOrNull()?.pause()
        }
    }

    fun media3Stop() {
        TapeMedia3Playback.runOnMainSync {
            TapeMedia3Playback.playerOrNull()?.stop()
            TapeMedia3Playback.playerOrNull()?.clearMediaItems()
        }
    }

    fun media3Seek(positionMs: Long) {
        TapeMedia3Playback.runOnMainSync {
            TapeMedia3Playback.playerOrNull()?.seekTo(positionMs.coerceAtLeast(0L))
        }
    }

    fun media3PositionMs(): Long = TapeMedia3Playback.runOnMainSync {
        TapeMedia3Playback.playerOrNull()?.currentPosition ?: 0L
    }

    fun media3IsFinished(): Boolean = TapeMedia3Playback.runOnMainSync {
        TapeMedia3Playback.playerOrNull()?.playbackState == Player.STATE_ENDED
    }

    fun onSnapshotChanged() {
        sendEvent("onSnapshotChanged", bundleOf())
    }

    private fun reactContext(): Context =
        appContext.reactContext
            ?: throw IllegalStateException("React context is not available")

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
    private external fun nativeStartLibraryDiscovery()
    private external fun nativeSubmitPairingCode(code: String)
    private external fun nativeStartObserving()
    private external fun nativeStopObserving()

    companion object {
        private var isOpen = false

        init {
            System.loadLibrary("tape_mobile_bridge")
        }
    }
}

class TapePlaybackService : MediaSessionService() {
    override fun onCreate() {
        super.onCreate()
        TapeMedia3Playback.runOnMainSync {
            TapeMedia3Playback.ensurePlayer(this)
            TapeMedia3Playback.sessionOrNull()?.let { session ->
                if (!isSessionAdded(session)) {
                    addSession(session)
                }
            }
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? =
        TapeMedia3Playback.sessionOrNull()

    override fun onDestroy() {
        TapeMedia3Playback.runOnMainSync {
            TapeMedia3Playback.sessionOrNull()?.let { session ->
                if (isSessionAdded(session)) {
                    removeSession(session)
                }
            }
            TapeMedia3Playback.release()
        }
        super.onDestroy()
    }

    companion object {
        fun start(context: Context) {
            val intent = Intent(context, TapePlaybackService::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }
    }
}

private object TapeMedia3Playback {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var player: ExoPlayer? = null
    private var mediaSession: MediaSession? = null

    fun ensurePlayer(context: Context): ExoPlayer {
        val existing = player
        if (existing != null) {
            return existing
        }

        val appContext = context.applicationContext
        val nextPlayer = ExoPlayer.Builder(appContext).build()
        val nextSession = MediaSession.Builder(appContext, nextPlayer)
            .setId("tape-media-session")
            .build()
        player = nextPlayer
        mediaSession = nextSession
        return nextPlayer
    }

    fun playerOrNull(): ExoPlayer? = player

    fun sessionOrNull(): MediaSession? = mediaSession

    fun release() {
        mediaSession?.release()
        player?.release()
        mediaSession = null
        player = null
    }

    fun <T> runOnMainSync(action: () -> T): T {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return action()
        }

        val result = AtomicReference<T>()
        val failure = AtomicReference<Throwable>()
        val latch = CountDownLatch(1)
        mainHandler.post {
            try {
                result.set(action())
            } catch (error: Throwable) {
                failure.set(error)
            }
            latch.countDown()
        }
        latch.await()
        failure.get()?.let { throw it }
        return result.get()
    }
}
