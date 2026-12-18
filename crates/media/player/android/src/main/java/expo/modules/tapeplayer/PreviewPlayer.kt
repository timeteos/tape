package expo.modules.tapeplayer

import android.content.Context
import android.net.Uri
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.FileDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import uniffi.tapeplayer.*
import java.io.File

/**
 * Plays the current item of its window, alone, beside playback's player and
 * without a media session: no notification, the system's controls keep
 * playback's track. Owned by the application looper. Its position is counted
 * by Rust, which never asks; it tells Rust when it stops by itself
 * (headphones gone, audio focus lost, a failure).
 */
class PreviewPlayer(
    context: Context,
    private val emit: (NativePlayerEvent) -> Unit,
) {
    private val player = ExoPlayer.Builder(context)
        .setMediaSourceFactory(DefaultMediaSourceFactory(context).setDataSourceFactory { FileDataSource() })
        .setHandleAudioBecomingNoisy(true)
        .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
        .build()
    private var item: WindowItem? = null
    private var generation = 0L
    private var released = false

    init {
        player.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                val current = item ?: return
                if (state == Player.STATE_ENDED) emit(NativePlayerEvent.Ended(current.id, generation.toULong()))
            }
            override fun onPlayWhenReadyChanged(ready: Boolean, reason: Int) {
                if (!ready && (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_FOCUS_LOSS ||
                    reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY)) {
                    emit(NativePlayerEvent.Command(PlayerCommand.Pause))
                }
            }
            override fun onPlaybackSuppressionReasonChanged(reason: Int) {
                // A short loss of focus silences it: paused for good, so that
                // Rust's position stops with the sound.
                if (reason == Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS && player.playWhenReady) {
                    player.pause()
                    emit(NativePlayerEvent.Command(PlayerCommand.Pause))
                }
            }
            override fun onPlayerError(error: PlaybackException) {
                val current = item ?: return
                emit(NativePlayerEvent.Failed(current.id, generation.toULong(), error.message ?: error.errorCodeName))
            }
        })
    }

    fun setWindow(window: PlayerWindow) {
        if (released) return
        emit(NativePlayerEvent.Window(window.seq, true))
        generation = window.generation.toLong()
        val next = window.items.getOrNull(window.current.toInt())
        item = next
        if (next == null) {
            player.stop()
            player.clearMediaItems()
            return
        }
        player.volume = next.gain
        player.setMediaItem(MediaItem.Builder().setMediaId(next.id.toString()).setUri(Uri.fromFile(File(next.path))).build())
        player.prepare()
    }
    fun play() {
        if (released) return
        player.play()
        item?.let { emit(NativePlayerEvent.Started(it.id, generation.toULong())) }
    }
    fun pause() { player.pause() }
    fun seek(ms: Long) { player.seekTo(ms.coerceAtLeast(0)) }
    fun stop() {
        player.pause()
        player.stop()
        player.clearMediaItems()
        item = null
    }
    fun release() {
        if (released) return
        released = true
        player.release()
        emit(NativePlayerEvent.Closed)
    }
}
