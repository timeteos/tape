package expo.modules.tapeplayer

import android.app.PendingIntent
import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.SimpleBasePlayer.State
import androidx.media3.common.ForwardingSimpleBasePlayer
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.FileDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import org.json.JSONObject
import java.io.File

// Event and transport values are defined in JniProtocol (TapePlayerHost.kt).
data class TapeEvent(val kind: Int, val id: Long = 0, val generation: Long = 0, val value: Long = 0, val reason: String = "")

/** Owned by the application looper. Tests use the same engine as the service. */
class TapePlayer(
    context: Context,
    private val emit: (TapeEvent) -> Unit,
    private val snapshot: (PositionSnapshot) -> Unit = {},
) {
    // FileDataSource makes network playback impossible, even with a bad window.
    val player = ExoPlayer.Builder(context)
        .setMediaSourceFactory(DefaultMediaSourceFactory(context).setDataSourceFactory { FileDataSource() })
        .setHandleAudioBecomingNoisy(true)
        .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
        .build()
    val controls = SessionControls(player) { command, position ->
        emit(TapeEvent(JniProtocol.COMMAND, position.coerceAtLeast(0), value = command))
    }
    val session: MediaSession = MediaSession.Builder(context, controls).apply {
        // Tapping the notification brings the app forward, like its launcher icon.
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let { launch ->
            setSessionActivity(PendingIntent.getActivity(context, 0, launch,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
        }
    }.build()
    private val handler = Handler(player.applicationLooper)
    private var generation = 0L
    private var announced: String? = null
    private var ended = false
    private var released = false
    private var editing = false
    private var interrupted = false
    private data class Failure(val id: String, val reason: String)
    private var failure: Failure? = null
    private val tick = object : Runnable {
        override fun run() {
            if (!released) { publishPosition(); handler.postDelayed(this, 100) }
        }
    }

    init {
        player.repeatMode = Player.REPEAT_MODE_OFF
        player.shuffleModeEnabled = false
        player.addListener(object : Player.Listener {
            override fun onMediaItemTransition(item: MediaItem?, reason: Int) {
                if (item?.mediaId != announced) announce()
                publishPosition()
            }
            override fun onIsPlayingChanged(isPlaying: Boolean) { announce(); publishPosition() }
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED) finish()
                announce()
                publishPosition()
            }
            override fun onPositionDiscontinuity(old: Player.PositionInfo, new: Player.PositionInfo, reason: Int) {
                publishPosition()
            }
            override fun onPlayWhenReadyChanged(ready: Boolean, reason: Int) {
                if (!ready && (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_FOCUS_LOSS ||
                    reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY)) {
                    emit(TapeEvent(JniProtocol.COMMAND, value = JniProtocol.PAUSE))
                }
            }
            override fun onPlaybackSuppressionReasonChanged(reason: Int) {
                val next = reason == Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS
                if (next != interrupted) {
                    interrupted = next
                    emit(TapeEvent(JniProtocol.INTERRUPTED, value = if (next) 1 else 0))
                }
                publishPosition()
            }
            override fun onPlayerError(error: PlaybackException) {
                val item = player.currentMediaItem ?: return
                failure = Failure(item.mediaId, error.message ?: error.errorCodeName)
                reconcile()

            }
        })
        handler.post(tick)
    }

    private fun reconcile() {
        if (editing || released) return
        val pending = failure
        if (pending != null && pending.id != player.currentMediaItem?.mediaId) failure = null
        if (failure != null && player.playWhenReady) {
            val failed = failure!!
            failure = null
            emit(TapeEvent(JniProtocol.FAILED, failed.id.toULong().toLong(), generation, reason = failed.reason))
            if (player.hasNextMediaItem()) {
                announced = null
                player.seekToNextMediaItem()
                player.prepare()
            } else { finish(); player.pause() }
        }
        announce()
    }
    private fun announce() {
        if (editing || released || failure != null) return
        val id = player.currentMediaItem?.mediaId ?: return
        if (player.isPlaying && announced != id) {
            announced = id
            ended = false
            emit(TapeEvent(JniProtocol.STARTED, id.toULong().toLong(), generation))
        }
    }
    private fun finish() {
        if (editing || released || failure != null) return
        val id = player.currentMediaItem?.mediaId ?: return
        if (!ended) { ended = true; emit(TapeEvent(JniProtocol.ENDED, id.toULong().toLong(), generation)) }
    }
    private fun publishPosition() {
        snapshot(PositionSnapshot(player.currentPosition.coerceAtLeast(0), SystemClock.elapsedRealtime(), player.isPlaying,
            if (player.duration >= 0) player.duration else Long.MAX_VALUE))
    }
    fun setWindow(json: String) {
        check(Looper.myLooper() == player.applicationLooper)
        val window = JSONObject(json)
        val seq = window.getString("seq").toULong().toLong()
        val currentId = player.currentMediaItem?.mediaId
        val condition = if (window.isNull("if_playing")) null else window.getString("if_playing")
        if (condition != null && condition != currentId) {
            emit(TapeEvent(JniProtocol.WINDOW, seq, value = 0)); return
        }
        // Acknowledge before any synchronous listener invoked by playlist edits.
        emit(TapeEvent(JniProtocol.WINDOW, seq, value = 1))
        generation = window.getString("generation").toULong().toLong()
        val items = window.getJSONArray("items")
        val next = (0 until items.length()).map { mediaItem(items.getJSONObject(it)) }
        val selected = window.getInt("current")
        val same = currentId != null && currentId == next.getOrNull(selected)?.mediaId
        editing = true
        try {
            if (!same) {
                announced = null; ended = false; failure = null
                // Select the final occurrence before removing the old one. Seek
                // preserves Media3's focus suppression; pause/play would not.
                next.getOrNull(selected)?.let { target ->
                    var index = (0 until player.mediaItemCount).firstOrNull {
                        player.getMediaItemAt(it).mediaId == target.mediaId
                    }
                    if (index == null) {
                        index = player.mediaItemCount
                        player.addMediaItem(target)
                    }
                    player.seekTo(index, 0)
                }
            }
            val old = (0 until player.mediaItemCount).map { player.getMediaItemAt(it).mediaId }
            for (edit in windowEdits(old, next.map { it.mediaId })) {
                when (edit) {
                    is WindowEdit.Remove -> player.removeMediaItem(edit.index)
                    is WindowEdit.Insert -> player.addMediaItem(edit.index, next[edit.index])
                    is WindowEdit.Move -> player.moveMediaItem(edit.from, edit.to)
                }
            }
            if (selected in next.indices) {
                if (player.playbackState == Player.STATE_IDLE) player.prepare()
            }
        } finally {
            editing = false
        }
        reconcile()
        publishPosition()
    }
    fun play() { player.play(); reconcile(); publishPosition() }
    fun pause() { player.pause(); publishPosition() }
    fun seek(ms: Long) { player.seekTo(ms.coerceAtLeast(0)); publishPosition() }
    fun stop() {
        player.pause()
        player.stop()
        player.clearMediaItems()
        announced = null; ended = false; failure = null
        if (interrupted) {
            interrupted = false
            emit(TapeEvent(JniProtocol.INTERRUPTED, value = 0))
        }
        publishPosition()
    }
    fun release() {
        if (released) return
        released = true
        handler.removeCallbacks(tick)
        session.release()
        player.release()
        snapshot(PositionSnapshot())
        emit(TapeEvent(JniProtocol.CLOSED))
    }
    private fun mediaItem(item: JSONObject): MediaItem {
        val metadata = MediaMetadata.Builder().setTitle(item.getString("title")).setArtist(item.getString("artist"))
        if (!item.isNull("album")) metadata.setAlbumTitle(item.getString("album"))
        if (!item.isNull("cover")) metadata.setArtworkUri(Uri.fromFile(File(item.getString("cover"))))
        if (!item.isNull("duration_ms")) metadata.setDurationMs(item.getLong("duration_ms"))
        return MediaItem.Builder().setMediaId(item.getString("id"))
            .setUri(Uri.fromFile(File(item.getString("path")))).setMediaMetadata(metadata.build()).build()
    }
}

/** Every system transport entry point becomes a tracklist command. */
class SessionControls(player: Player, private val command: (Long, Long) -> Unit) : ForwardingSimpleBasePlayer(player) {
    override fun getState(): State {
        val state = super.getState()
        val commands = Player.Commands.Builder().addAll(
            Player.COMMAND_PLAY_PAUSE, Player.COMMAND_STOP,
            Player.COMMAND_GET_CURRENT_MEDIA_ITEM, Player.COMMAND_GET_TIMELINE,
            Player.COMMAND_GET_METADATA, Player.COMMAND_GET_AUDIO_ATTRIBUTES,
            Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM, Player.COMMAND_SEEK_TO_DEFAULT_POSITION,
            Player.COMMAND_SEEK_BACK, Player.COMMAND_SEEK_FORWARD,
            Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_PREVIOUS,
            Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
        ).build()
        return state.buildUpon().setAvailableCommands(commands).build()
    }
    override fun handleSetPlayWhenReady(ready: Boolean): ListenableFuture<*> {
        command(if (ready) JniProtocol.PLAY else JniProtocol.PAUSE, 0)
        return Futures.immediateVoidFuture()
    }
    override fun handleStop(): ListenableFuture<*> {
        command(JniProtocol.STOP, 0)
        return Futures.immediateVoidFuture()
    }
    override fun handleSeek(index: Int, positionMs: Long, seekCommand: Int): ListenableFuture<*> {
        when (seekCommand) {
            Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM -> command(JniProtocol.NEXT, 0)
            Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM -> command(JniProtocol.PREVIOUS, 0)
            Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM, Player.COMMAND_SEEK_BACK,
            Player.COMMAND_SEEK_FORWARD, Player.COMMAND_SEEK_TO_DEFAULT_POSITION ->
                command(JniProtocol.SEEK, positionMs.coerceAtLeast(0))
        }
        return Futures.immediateVoidFuture()
    }
}
