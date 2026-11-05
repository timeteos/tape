package expo.modules.tapeplayer

import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService

/** JNI mapping, mirrored by named constants in src/android.rs.
 * Events: id is the occurrence (WINDOW: seq, COMMAND SEEK: position), value is
 * applied/interrupted or the transport command; generation tags item events.
 * Operations: data is window JSON, value is the seek position. */
object JniProtocol {
    const val WINDOW = 0; const val STARTED = 1; const val ENDED = 2
    const val FAILED = 3; const val COMMAND = 4; const val INTERRUPTED = 5; const val CLOSED = 9
    const val CREATE = 0; const val SET_WINDOW = 1; const val PLAY_OP = 2
    const val PAUSE_OP = 3; const val SEEK_OP = 4; const val STOP_OP = 5; const val RELEASE = 6
    const val PLAY = 0L; const val PAUSE = 1L; const val NEXT = 2L
    const val PREVIOUS = 3L; const val SEEK = 4L; const val STOP = 5L
}

/** The process owns the engine; the service only hosts its session. */
object TapePlayerHost {
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var context: Context
    private var token = 0L
    private var engine: TapePlayer? = null
    private var service: TapePlaybackService? = null
    @Volatile private var reading: Pair<Long, PositionSnapshot> = 0L to PositionSnapshot()

    fun install(context: Context) {
        this.context = context.applicationContext
        nativeInstall()
    }

    internal fun open(context: Context, token: Long, emit: (TapeEvent) -> Unit) {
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
    fun dispatch(token: Long, operation: Int, data: String, value: Long) {
        handler.post {
            try {
                if (operation == JniProtocol.CREATE) {
                    open(context, token) { event ->
                        nativeEvent(token, event.kind, event.id, event.generation, event.value, event.reason)
                    }
                } else if (token == this.token) {
                    when (operation) {
                        JniProtocol.SET_WINDOW -> engine?.setWindow(data)
                        JniProtocol.PLAY_OP -> {
                            // User initiated, with the app in foreground. Background
                            // service starts and process-death resumption are not handled.
                            if (engine != null && service == null) context.startService(Intent(context, TapePlaybackService::class.java))
                            engine?.play()
                        }
                        JniProtocol.PAUSE_OP -> engine?.pause()
                        JniProtocol.SEEK_OP -> engine?.seek(value)
                        JniProtocol.STOP_OP -> engine?.stop()
                        JniProtocol.RELEASE -> release()
                    }
                }
            } catch (error: Exception) {
                android.util.Log.e("TapePlayer", "Player operation failed", error)
                if (token == this.token) release()
                nativeEvent(token, JniProtocol.CLOSED, 0, 0, 0, "")
            }
        }
    }
    fun position(token: Long): Long {
        val (owner, snapshot) = reading
        return if (owner == token) snapshot.positionAt(SystemClock.elapsedRealtime()) else 0
    }
    internal fun isHosting(): Boolean = service != null
    fun session(): MediaSession? = engine?.session
    private external fun nativeInstall()
    private external fun nativeEvent(token: Long, kind: Int, id: Long, generation: Long, value: Long, reason: String)
}

class TapePlaybackService : MediaSessionService() {
    override fun onCreate() { super.onCreate(); TapePlayerHost.serviceCreated(this) }
    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = TapePlayerHost.session()
    override fun onDestroy() {
        TapePlayerHost.serviceDestroyed(this)
        super.onDestroy()
    }
}
