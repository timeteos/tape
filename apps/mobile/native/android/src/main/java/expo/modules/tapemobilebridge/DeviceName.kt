package expo.modules.tapemobilebridge

import android.content.Context
import android.os.Build
import android.provider.Settings

internal object TapeDeviceName {
    fun current(context: Context): String =
        Settings.Global.getString(context.contentResolver, "device_name")
            ?.trim()?.takeIf { it.isNotEmpty() }
            ?: Build.MODEL?.trim()?.takeIf { it.isNotEmpty() }
            ?: "Android"
}
