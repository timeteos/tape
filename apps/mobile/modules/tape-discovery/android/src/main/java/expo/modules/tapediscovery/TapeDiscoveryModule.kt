package expo.modules.tapediscovery

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

class TapeDiscoveryModule : Module() {
    private var nsdManager: NsdManager? = null
    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private val resolvedServices = mutableMapOf<String, ResolvedPeer>()

    private data class ResolvedPeer(
        val nodeId: String,
        val deviceName: String,
        val address: String,
        val port: Int
    )

    override fun definition() = ModuleDefinition {
        Name("TapeDiscovery")

        Events("onPeerFound", "onPeerLost")

        Function("startDiscovery") {
            startNsdDiscovery()
        }

        Function("stopDiscovery") {
            stopNsdDiscovery()
        }
    }

    private fun startNsdDiscovery() {
        val context = appContext.reactContext ?: return
        nsdManager = context.getSystemService(Context.NSD_SERVICE) as NsdManager

        discoveryListener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {
                android.util.Log.d("TapeDiscovery", "Discovery started for $serviceType")
            }

            override fun onDiscoveryStopped(serviceType: String) {
                android.util.Log.d("TapeDiscovery", "Discovery stopped for $serviceType")
            }

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                android.util.Log.d("TapeDiscovery", "Service found: ${serviceInfo.serviceName}")
                nsdManager?.resolveService(serviceInfo, object : NsdManager.ResolveListener {
                    override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                        android.util.Log.e("TapeDiscovery", "Resolve failed: $errorCode")
                    }

                    override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                        val attributes = serviceInfo.attributes
                        val nodeId = attributes["node_id"]?.decodeToString() ?: return
                        val deviceName = attributes["device_name"]?.decodeToString() ?: serviceInfo.serviceName
                        val host = serviceInfo.host?.hostAddress ?: return
                        val port = serviceInfo.port

                        val peer = ResolvedPeer(nodeId, deviceName, host, port)
                        resolvedServices[nodeId] = peer

                        sendEvent("onPeerFound", mapOf(
                            "nodeId" to nodeId,
                            "deviceName" to deviceName,
                            "address" to host,
                            "port" to port
                        ))
                    }
                })
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                android.util.Log.d("TapeDiscovery", "Service lost: ${serviceInfo.serviceName}")
                // Try to find which peer was lost by service name
                val lostPeer = resolvedServices.entries.find {
                    serviceInfo.serviceName.contains(it.key)
                }
                if (lostPeer != null) {
                    resolvedServices.remove(lostPeer.key)
                    sendEvent("onPeerLost", mapOf("nodeId" to lostPeer.key))
                }
            }

            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                android.util.Log.e("TapeDiscovery", "Start discovery failed: $errorCode")
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                android.util.Log.e("TapeDiscovery", "Stop discovery failed: $errorCode")
            }
        }

        nsdManager?.discoverServices("_tape._tcp.", NsdManager.PROTOCOL_DNS_SD, discoveryListener)
    }

    private fun stopNsdDiscovery() {
        discoveryListener?.let { listener ->
            try {
                nsdManager?.stopServiceDiscovery(listener)
            } catch (e: Exception) {
                android.util.Log.e("TapeDiscovery", "Error stopping discovery: ${e.message}")
            }
        }
        discoveryListener = null
        resolvedServices.clear()
    }
}
