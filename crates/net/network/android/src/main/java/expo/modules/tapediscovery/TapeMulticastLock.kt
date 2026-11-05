package expo.modules.tapediscovery

import android.content.Context
import android.net.wifi.WifiManager

/** Rust mDNS runs for the life of the process, independently of JS listeners. */
object TapeMulticastLock {
    private var lock: WifiManager.MulticastLock? = null

    @Synchronized
    fun acquire(context: Context) {
        if (lock?.isHeld == true) return
        val wifi = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        lock = wifi.createMulticastLock("tape-mdns").apply {
            setReferenceCounted(false)
            acquire()
        }
    }
}
