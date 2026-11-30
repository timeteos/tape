package expo.modules.tapemobilebridge

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.Log
import android.view.View
import android.widget.RemoteViews
import uniffi.tapemobile.WidgetPlayerDto
import uniffi.tapemobile.WidgetTransport
import java.util.concurrent.Executors

/** Home-screen playback widget: renders Rust player state and forwards transport taps. */
class TapePlayerWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, appWidgetManager: AppWidgetManager, appWidgetIds: IntArray) {
        val pending = goAsync()
        val app = context.applicationContext
        executor.execute {
            try {
                // On cold update before Rust opens, avoid showing a stale playing state.
                val state = load(app)?.copy(playing = isLivePlaying)
                render(app, appWidgetManager, appWidgetIds, state)
            } finally {
                pending.finish()
            }
        }
    }

    override fun onReceive(context: Context, intent: Intent) {
        super.onReceive(context, intent)
        val transport = when (intent.action) {
            ACTION_PLAY -> WidgetTransport.PLAY
            ACTION_PAUSE -> WidgetTransport.PAUSE
            ACTION_NEXT -> WidgetTransport.NEXT
            ACTION_PREVIOUS -> WidgetTransport.PREVIOUS
            else -> return
        }
        val pending = goAsync()
        val app = context.applicationContext
        executor.execute {
            try {
                // Keep the broadcast alive until Rust confirms the command settled
                // (establishing playback/service handoff on cold Play) and update immediately.
                val settled = TapeMobileRuntime.widgetTransport(app, transport)
                publishSync(app, settled)
            } catch (error: Exception) {
                Log.w("TapePlayerWidget", "Widget action ${intent.action} failed", error)
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        private const val ACTION_PLAY = "expo.modules.tapemobilebridge.widget.PLAY"
        private const val ACTION_PAUSE = "expo.modules.tapemobilebridge.widget.PAUSE"
        private const val ACTION_NEXT = "expo.modules.tapemobilebridge.widget.NEXT"
        private const val ACTION_PREVIOUS = "expo.modules.tapemobilebridge.widget.PREVIOUS"
        private const val PREFS_NAME = "tape-player-widget"
        private val executor = Executors.newSingleThreadExecutor()
        @Volatile private var isLivePlaying = false

        fun publish(context: Context, player: WidgetPlayerDto?) {
            val app = context.applicationContext
            executor.execute { publishSync(app, player) }
        }

        private fun publishSync(context: Context, player: WidgetPlayerDto?) {
            isLivePlaying = player?.playing == true
            save(context, player)
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, TapePlayerWidgetProvider::class.java))
            if (ids.isNotEmpty()) {
                render(context, manager, ids, player)
            }
        }

        private fun save(context: Context, player: WidgetPlayerDto?) {
            val editor = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit()
            if (player == null) {
                editor.clear()
            } else {
                editor
                    .putBoolean("has_track", true)
                    .putString("title", player.title)
                    .putString("artist", player.artist)
                    .putString("album", player.album)
                    .putString("artwork", player.artworkPath)
            }
            editor.apply()
        }

        private fun load(context: Context): WidgetPlayerDto? {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            if (!prefs.getBoolean("has_track", false)) return null
            return WidgetPlayerDto(
                title = prefs.getString("title", "") ?: "",
                artist = prefs.getString("artist", "") ?: "",
                album = prefs.getString("album", null),
                playing = false,
                artworkPath = prefs.getString("artwork", null),
            )
        }

        private fun render(
            context: Context,
            manager: AppWidgetManager,
            ids: IntArray,
            player: WidgetPlayerDto?,
        ) {
            val views = RemoteViews(context.packageName, R.layout.tape_player_widget)
            val playing = player?.playing == true
            if (player != null) {
                views.setTextViewText(R.id.widget_title, player.title.ifEmpty { "Unknown title" })
                val subtitle = listOfNotNull(
                    player.artist.takeIf { it.isNotEmpty() },
                    player.album?.takeIf { it.isNotEmpty() },
                ).joinToString(" · ").ifEmpty { "Unknown artist" }
                views.setTextViewText(R.id.widget_subtitle, subtitle)
                val bitmap = player.artworkPath?.let { runCatching { BitmapFactory.decodeFile(it) }.getOrNull() }
                if (bitmap != null) {
                    views.setImageViewBitmap(R.id.widget_cover, bitmap)
                } else {
                    views.setImageViewResource(R.id.widget_cover, R.drawable.tape_widget_waveform)
                }
            } else {
                views.setTextViewText(R.id.widget_title, "Nothing playing")
                views.setTextViewText(R.id.widget_subtitle, "Open Tape")
                views.setImageViewResource(R.id.widget_cover, R.drawable.tape_widget_waveform)
            }

            // The app's player buttons: play or pause in the middle.
            views.setImageViewResource(
                R.id.widget_play_pause_icon,
                if (playing) R.drawable.tape_widget_pause else R.drawable.tape_widget_play,
            )
            views.setContentDescription(R.id.widget_play_pause, if (playing) "Pause" else "Play")
            // Nothing to play: no buttons, a tap opens the app.
            val buttons = if (player != null) View.VISIBLE else View.GONE
            for (id in intArrayOf(R.id.widget_prev, R.id.widget_play_pause, R.id.widget_next)) {
                views.setViewVisibility(id, buttons)
            }
            views.setOnClickPendingIntent(R.id.widget_root, openAppIntent(context, player != null))
            views.setOnClickPendingIntent(R.id.widget_prev, actionIntent(context, ACTION_PREVIOUS, 1))
            views.setOnClickPendingIntent(
                R.id.widget_play_pause,
                if (playing) actionIntent(context, ACTION_PAUSE, 2) else actionIntent(context, ACTION_PLAY, 4),
            )
            views.setOnClickPendingIntent(R.id.widget_next, actionIntent(context, ACTION_NEXT, 3))
            manager.updateAppWidget(ids, views)
        }

        private fun openAppIntent(context: Context, hasTrack: Boolean): PendingIntent {
            val intent = if (hasTrack) {
                Intent(Intent.ACTION_VIEW, Uri.parse("mobile://now-playing")).apply {
                    setPackage(context.packageName)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                }
            } else {
                context.packageManager.getLaunchIntentForPackage(context.packageName)
                    ?: Intent(Intent.ACTION_VIEW, Uri.parse("mobile://")).setPackage(context.packageName)
            }
            return PendingIntent.getActivity(
                context,
                0,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        }

        private fun actionIntent(context: Context, action: String, requestCode: Int): PendingIntent {
            val intent = Intent(context, TapePlayerWidgetProvider::class.java).setAction(action)
            return PendingIntent.getBroadcast(
                context,
                requestCode,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        }
    }
}
