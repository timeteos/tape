package expo.modules.taperendezvous

import android.content.Context
import uniffi.taperendezvous.Link
import uniffi.taperendezvous.LinkReply
import uniffi.taperendezvous.NativeLinks
import uniffi.taperendezvous.installNativeLinks
import uniffi.taperendezvous.logWifiFailure

/** The direct connections Rust asks for to reach another device (ADR 0019). */
class TapeRendezvousHost private constructor(private val app: Context) : NativeLinks {
    private val wifi = DirectWifi(::logWifiFailure)
    private val signal = HotspotSignal(app)

    override fun openLink(id: ULong, link: Link, reply: LinkReply) = when (link) {
        is Link.HostHotspot ->
            wifi.start(app, id.toLong(), link.ssid, link.passphrase, true, { address ->
                val awaited = link.signal
                if (awaited == null) reply.opened(address)
                else signal.start(id.toLong(), awaited, { reply.opened(address) }, reply::failed)
            }, reply::failed)
        is Link.JoinHotspot ->
            wifi.start(app, id.toLong(), link.ssid, link.passphrase, false, reply::opened, reply::failed)
        is Link.AwaitSignal, is Link.ApplePeer ->
            reply.failed("Only Apple devices make this connection.")
    }

    override fun closeLink(id: ULong) {
        wifi.stop(id.toLong())
        signal.stop(id.toLong())
    }

    companion object {
        fun install(context: Context) = installNativeLinks(TapeRendezvousHost(context.applicationContext))
    }
}
