package expo.modules.tapeplayer

import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService

/** All operations post and return. Native callbacks only enqueue Rust events. */
object TapePlayerHost {
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var context: Context
    private var token = 0L
    private var engine: TapePlayer? = null
    @Volatile private var reading: Pair<Long, PositionSnapshot> = 0L to PositionSnapshot()

    fun install(context: Context) {
        this.context = context.applicationContext
        nativeInstall()
    }

    fun dispatch(token: Long, operation: Int, data: String, value: Long) {
        handler.post {
            try {
                if (operation == 0) {
                    engine?.release()
                    this.token = token
                    engine = TapePlayer(context, { event ->
                        nativeEvent(token, event.kind, event.id, event.generation, event.value, event.reason)
                    }, { snapshot -> reading = token to snapshot })
                    context.startService(Intent(context, TapePlaybackService::class.java))
                } else if (token == this.token) {
                    when (operation) {
                        1 -> engine?.setWindow(data)
                        2 -> engine?.play()
                        3 -> engine?.pause()
                        4 -> engine?.seek(value)
                        5 -> engine?.stop()
                        6 -> { engine?.release(); engine = null }
                    }
                }
            } catch (error: Exception) {
                android.util.Log.e("TapePlayer", "Player operation failed", error)
                if (token == this.token) { engine?.release(); engine = null }
                nativeEvent(token, 9, 0, 0, 0, "")
            }
        }
    }

    fun position(token: Long): Long {
        val (owner, snapshot) = reading
        return if (owner == token) snapshot.positionAt(SystemClock.elapsedRealtime()) else 0
    }

    fun session(): MediaSession? = engine?.session
    fun destroy() { engine?.release(); engine = null }
    private external fun nativeInstall()
    private external fun nativeEvent(token: Long, kind: Int, id: Long, generation: Long, value: Long, reason: String)
}

class TapePlaybackService : MediaSessionService() {
    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = TapePlayerHost.session()
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        TapePlayerHost.session()?.let { if (!isSessionAdded(it)) addSession(it) }
        return super.onStartCommand(intent, flags, startId)
    }
    override fun onDestroy() {
        TapePlayerHost.destroy()
        super.onDestroy()
    }
}
