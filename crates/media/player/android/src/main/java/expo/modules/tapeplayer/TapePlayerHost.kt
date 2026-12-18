package expo.modules.tapeplayer

import uniffi.tapeplayer.*
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService

/** The process owns the engine; the service only hosts its session. */
object TapePlayerHost : PlayerHost {
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var context: Context
    private var token = 0L
    private var engine: TapePlayer? = null
    /** The preview player beside the engine, and its token. */
    private var preview: Pair<Long, PreviewPlayer>? = null
    private var service: TapePlaybackService? = null
    @Volatile private var reading: Pair<Long, PositionSnapshot> = 0L to PositionSnapshot()

    fun install(context: Context) {
        this.context = context.applicationContext
        installPlayerHost(this)
    }

    internal fun open(context: Context, token: Long, emit: (NativePlayerEvent) -> Unit) {
        this.context = context.applicationContext
        release()
        this.token = token
        engine = TapePlayer(this.context, emit, { reading = token to it })
        attachSession()
    }
    private fun release() {
        engine?.let { service?.removeSession(it.session); it.release() }
        engine = null
    }
    private fun attachSession() {
        engine?.session?.let { session -> service?.let { if (!it.isSessionAdded(session)) it.addSession(session) } }
    }
    internal fun serviceCreated(service: TapePlaybackService) { this.service = service; attachSession() }
    internal fun serviceDestroyed(service: TapePlaybackService) {
        if (this.service == service) {
            engine?.let { service.removeSession(it.session) }
            this.service = null
        }
    }
    // Every mutating call posts and returns, including release.
    private fun post(token: Long, action: () -> Unit) {
        check(handler.post {
            try { action() }
            catch (error: Exception) {
                android.util.Log.e("TapePlayer", "Player operation failed", error)
                if (token == this.token) release()
                playerEvent(token, NativePlayerEvent.Closed)
            }
        }) { "Player looper is closed" }
    }
    override fun create(token: Long) = post(token) {
        open(context, token) { event -> playerEvent(token, event) }
    }
    override fun createPreview(token: Long) = post(token) {
        preview?.second?.release()
        preview = token to PreviewPlayer(context) { event -> playerEvent(token, event) }
    }
    /** The preview player `token` names, if it is the preview's. */
    private fun previewOf(token: Long): PreviewPlayer? = preview?.takeIf { it.first == token }?.second
    override fun setWindow(token: Long, window: PlayerWindow) = post(token) {
        if (token == this.token) engine?.setWindow(window)
        previewOf(token)?.setWindow(window)
    }
    override fun play(token: Long) = post(token) {
        if (token == this.token) {
            if (engine != null && service == null) {
                val intent = Intent(context, TapePlaybackService::class.java)
                try {
                    context.startService(intent)
                } catch (background: IllegalStateException) {
                    // Cold playback from a background trigger (e.g. a home-screen widget tap).
                    if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(intent)
                    else throw background
                }
            }
            engine?.play()
        }
        previewOf(token)?.play()
    }
    override fun pause(token: Long) = post(token) {
        if (token == this.token) engine?.pause()
        previewOf(token)?.pause()
    }
    override fun seek(token: Long, ms: ULong) = post(token) {
        if (token == this.token) engine?.seek(ms.toLong())
        previewOf(token)?.seek(ms.toLong())
    }
    override fun stop(token: Long) = post(token) {
        if (token == this.token) engine?.stop()
        previewOf(token)?.stop()
    }
    override fun release(token: Long) = post(token) {
        if (token == this.token) release()
        previewOf(token)?.let { it.release(); preview = null }
    }
    override fun position(token: Long): ULong {
        val (owner, snapshot) = reading
        return (if (owner == token) snapshot.positionAt(SystemClock.elapsedRealtime()) else 0).toULong()
    }
    internal fun isHosting(): Boolean = service != null
    fun session(): MediaSession? = engine?.session
}

class TapePlaybackService : MediaSessionService() {
    override fun onCreate() { super.onCreate(); TapePlayerHost.serviceCreated(this) }
    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = TapePlayerHost.session()
    override fun onDestroy() {
        TapePlayerHost.serviceDestroyed(this)
        super.onDestroy()
    }
}
