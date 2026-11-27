package expo.modules.tapemobilebridge

import android.Manifest
import android.app.NotificationChannel
import android.app.PendingIntent
import android.app.NotificationManager
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import expo.modules.kotlin.AppContext
import expo.modules.interfaces.permissions.PermissionsStatus
import uniffi.tapenotifications.*

internal class TapeNotificationHost(private val context: Context, @Volatile private var appContext: AppContext?) : NotificationHost {
    private val manager = NotificationManagerCompat.from(context)
    private val preferences = context.getSharedPreferences("tape-notifications", Context.MODE_PRIVATE)
    private val channelId = "tape-events"

    fun attachAppContext(appContext: AppContext) {
        this.appContext = appContext
    }

    override fun permissionStatus(): String {
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            return if (preferences.getBoolean("requested", false)) "denied" else "not_determined"
        }
        return if (manager.areNotificationsEnabled()) {
            if (Build.VERSION.SDK_INT >= 33) "granted" else "not_required"
        } else "denied"
    }

    override fun requestPermission(requestId: ULong) {
        if (Build.VERSION.SDK_INT < 33 || permissionStatus() in listOf("granted", "not_required")) {
            completeNotificationPermission(requestId, permissionStatus())
            return
        }
        Handler(Looper.getMainLooper()).post {
            val expo = appContext
            val permissions = expo?.permissions
            if (permissions == null || expo.currentActivity == null) {
                completeNotificationPermission(requestId, "unsupported")
            } else {
                try {
                    permissions.askForPermissions({ response ->
                        preferences.edit().putBoolean("requested", true).apply()
                        val status = if (response[Manifest.permission.POST_NOTIFICATIONS]?.status == PermissionsStatus.GRANTED) permissionStatus() else "denied"
                        completeNotificationPermission(requestId, status)
                    }, Manifest.permission.POST_NOTIFICATIONS)
                } catch (_: Exception) {
                    completeNotificationPermission(requestId, "unsupported")
                }
            }
        }
    }

    override fun showNotification(id: String, title: String, body: String, image: String?) {
        if (permissionStatus() !in listOf("granted", "not_required")) {
            throw HostException.Failure("Notification permission denied")
        }
        if (Build.VERSION.SDK_INT >= 26) {
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(channelId, "Tape notifications", NotificationManager.IMPORTANCE_DEFAULT)
            )
        }
        val notice = NotificationCompat.Builder(context, channelId)
            .setSmallIcon(R.drawable.tape_notification)
            .setContentTitle(title).setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setAutoCancel(true).setOnlyAlertOnce(true).setSilent(true)
        // Notification tags preserve the full ID; categories cannot collide.
        image?.let { path ->
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(path, bounds)
            var sample = 1
            while (bounds.outWidth / sample > 256 || bounds.outHeight / sample > 256) sample *= 2
            val options = BitmapFactory.Options().apply { inSampleSize = sample }
            BitmapFactory.decodeFile(path, options)?.let { notice.setLargeIcon(it) }
        }
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let { intent ->
            notice.setContentIntent(PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
        }
        manager.notify(id, 0, notice.build())
    }

    override fun dismissNotification(id: String) { manager.cancel(id, 0) }
}
