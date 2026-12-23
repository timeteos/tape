package expo.modules.tapemobilebridge

import android.annotation.SuppressLint
import android.app.Activity
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.location.LocationManager
import android.net.wifi.WifiManager
import android.os.Build
import android.provider.Settings
import androidx.core.location.LocationManagerCompat

/**
 * What sharing with a device nearby needs on (ADR 0019): "wifi", "bluetooth"
 * or "location". An app cannot turn them on, only show where the user does.
 */
@SuppressLint("MissingPermission") // See `show`.
internal object Radios {
    /** "on", "turningOn", "off", or "missing" on a device without it. */
    fun state(context: Context, radio: String): String = when (radio) {
        // Android has the service even without the hardware.
        "wifi" -> if (!context.packageManager.hasSystemFeature(PackageManager.FEATURE_WIFI)) "missing"
        else when (context.applicationContext.getSystemService(WifiManager::class.java)?.wifiState) {
            null -> "missing"
            WifiManager.WIFI_STATE_ENABLED -> "on"
            WifiManager.WIFI_STATE_ENABLING -> "turningOn"
            else -> "off"
        }
        "bluetooth" -> when (context.getSystemService(BluetoothManager::class.java)?.adapter?.state) {
            null -> "missing"
            BluetoothAdapter.STATE_ON -> "on"
            BluetoothAdapter.STATE_TURNING_ON -> "turningOn"
            else -> "off"
        }
        "location" -> {
            val location = context.getSystemService(LocationManager::class.java)
            if (location == null) "missing" else if (LocationManagerCompat.isLocationEnabled(location)) "on" else "off"
        }
        else -> throw IllegalArgumentException("Unknown radio: $radio")
    }

    /** Shows the system's screen that turns `radio` on, over Tape where there is one. */
    fun show(activity: Activity, radio: String) {
        when (radio) {
            "wifi" -> try {
                activity.startActivity(Intent(if (Build.VERSION.SDK_INT >= 29) Settings.Panel.ACTION_WIFI else Settings.ACTION_WIFI_SETTINGS))
            } catch (_: ActivityNotFoundException) {
                // Not every Android has the panel.
                activity.startActivity(Intent(Settings.ACTION_WIFI_SETTINGS))
            }
            // The caller has the permission to connect, which Android 12 wants.
            "bluetooth" -> activity.startActivity(Intent(BluetoothAdapter.ACTION_REQUEST_ENABLE))
            "location" -> activity.startActivity(Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS))
            else -> throw IllegalArgumentException("Unknown radio: $radio")
        }
    }
}
