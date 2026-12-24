package expo.modules.tapemobilebridge

import android.content.Context
import android.os.Build
import android.provider.Settings
import androidx.core.content.pm.PackageInfoCompat
import android.system.Os
import expo.modules.kotlin.AppContext
import uniffi.tapemobile.WidgetPlayerDto
import uniffi.tapemobile.WidgetPlayerObserver
import uniffi.tapemobile.WidgetTransport
import uniffi.tapemobile.nativeObserveWidgetPlayer
import uniffi.tapemobile.nativeOpen
import uniffi.tapemobile.nativeSendStartupTelemetry
import uniffi.tapemobile.nativeWidgetTransport
import uniffi.tapenotifications.installNotificationHost
import java.io.File

/**
 * Process-wide native entry point into Rust, callable both from the Expo
 * module and headlessly from widget broadcasts before React Native starts.
 */
object TapeMobileRuntime {
    @Volatile private var isOpen = false
    private var notificationHost: TapeNotificationHost? = null

    init {
        System.loadLibrary("tape_mobile")
    }

    @Synchronized
    fun ensureOpen(context: Context, appContext: AppContext? = null) {
        if (appContext != null) {
            notificationHost?.attachAppContext(appContext)
        }
        if (isOpen) {
            return
        }

        val app = context.applicationContext
        val baseDir = File(app.filesDir, "tape")
        val filesDir = File(baseDir, "files")
        val cacheDir = File(app.cacheDir, "tape")
        if (!filesDir.exists() && !filesDir.mkdirs()) {
            throw IllegalStateException("Could not create Tape files directory: ${filesDir.absolutePath}")
        }
        if (!cacheDir.exists() && !cacheDir.mkdirs()) {
            throw IllegalStateException("Could not create Tape cache directory: ${cacheDir.absolutePath}")
        }
        // Turso's disk spill files use the standard temporary directory.
        Os.setenv("TMPDIR", cacheDir.absolutePath, true)

        val androidId = Settings.Secure.getString(app.contentResolver, Settings.Secure.ANDROID_ID)
        val deviceId = "android-${androidId ?: "unknown"}"
        val deviceName = TapeDeviceName.current(app)
        val dbPath = File(baseDir, "tape.db").absolutePath

        expo.modules.tapediscovery.TapeMulticastLock.acquire(app)
        expo.modules.tapeplayer.TapePlayerHost.install(app)
        expo.modules.tapedownloader.TapeDownloaderHost.install(app)
        expo.modules.taperendezvous.TapeRendezvousHost.install(app)
        val host = TapeNotificationHost(app, appContext)
        notificationHost = host
        installNotificationHost(host)
        nativeOpen(deviceId, deviceName, dbPath, filesDir.absolutePath, cacheDir.absolutePath)
        nativeSendStartupTelemetry(
            appVersion(app),
            "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})",
            app.resources.displayMetrics.density,
        )
        nativeObserveWidgetPlayer(object : WidgetPlayerObserver {
            override fun onWidgetPlayerChanged(player: WidgetPlayerDto?) {
                TapePlayerWidgetProvider.publish(app, player)
            }
        })
        isOpen = true
    }

    /** The release and build, e.g. "1.0.0 (42)", for the telemetry ping. */
    internal fun appVersion(context: Context): String {
        val info = context.packageManager.getPackageInfo(context.packageName, 0)
        return "${info.versionName} (${PackageInfoCompat.getLongVersionCode(info)})"
    }

    fun widgetTransport(context: Context, action: WidgetTransport): WidgetPlayerDto? {
        ensureOpen(context)
        return nativeWidgetTransport(action)
    }
}
