package expo.modules.taperendezvous

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.le.BluetoothLeScanner
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelUuid
import android.util.Log
import java.util.UUID

/**
 * Tells an iPhone over Bluetooth that this device's temporary access point is
 * open (ADR 0019): iOS hides the Wi-Fi networks nearby from Tape. The iPhone
 * advertises a UUID that both devices derive from the code
 * (`HotspotSignal.swift`). This device finds it, connects and reads one empty
 * value: the read is the signal. Runs on the main looper, where `start` must
 * be called: a `stop` that follows can then never come before it.
 */
@SuppressLint("MissingPermission") // Checked in `start`.
internal class HotspotSignal(private val app: Context) {
    private val main = Handler(Looper.getMainLooper())
    private var current: Session? = null

    /** `ready` once this device looks for the other, which may take time. */
    fun start(id: Long, signal: String, ready: () -> Unit, failed: (String) -> Unit) {
        current?.close()
        current = null
        val allowed = Build.VERSION.SDK_INT < 31 || PERMISSIONS.all {
            app.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED
        }
        if (!allowed) {
            failed("To receive from an iPhone or iPad on another network, allow Tape to use nearby devices.")
            return
        }
        // Null while Bluetooth is off.
        val scanner = app.getSystemService(BluetoothManager::class.java)?.adapter?.bluetoothLeScanner
        if (scanner == null) {
            failed("To receive from an iPhone or iPad on another network, turn on Bluetooth.")
            return
        }
        val session = Session(id, signal, scanner)
        try {
            session.scan()
        } catch (error: RuntimeException) {
            failed("Bluetooth could not look for the other device. Turn it off and on, then try again.")
            return
        }
        current = session
        ready()
    }

    /** Stops this attempt, if another has not replaced it. */
    fun stop(id: Long) {
        main.post {
            current?.takeIf { it.id == id }?.let {
                current = null
                it.close()
            }
        }
    }

    private inner class Session(
        val id: Long,
        private val signal: String,
        private val scanner: BluetoothLeScanner,
    ) {
        private var scanning = false
        private var gatt: BluetoothGatt? = null
        private val slow = Runnable { retry("no answer") }

        fun scan() {
            val filter = ScanFilter.Builder().setServiceUuid(ParcelUuid.fromString(signal)).build()
            val settings = ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build()
            scanner.startScan(listOf(filter), settings, found)
            scanning = true
        }

        private fun scanAgain() {
            if (current !== this) return
            try {
                scan()
            } catch (error: RuntimeException) {
                retry("cannot look for it, $error", SCAN_RETRY_MS)
            }
        }

        private val found = object : ScanCallback() {
            override fun onScanResult(type: Int, result: ScanResult) {
                if (current !== this@Session || !scanning) return
                stopScan()
                connect(result.device)
            }

            override fun onScanFailed(error: Int) {
                if (current !== this@Session) return
                scanning = false
                retry("cannot look for it, $error", SCAN_RETRY_MS)
            }
        }

        private fun connect(device: BluetoothDevice) {
            main.postDelayed(slow, ANSWER_MS)
            gatt = device.connectGatt(app, false, answers, BluetoothDevice.TRANSPORT_LE, BluetoothDevice.PHY_LE_1M_MASK, main)
            if (gatt == null) retry("no connection")
        }

        /** On the main looper. */
        private val answers = object : BluetoothGattCallback() {
            override fun onConnectionStateChange(from: BluetoothGatt, status: Int, state: Int) {
                if (from !== gatt) return
                if (state == BluetoothProfile.STATE_CONNECTED) from.discoverServices()
                else if (state == BluetoothProfile.STATE_DISCONNECTED) retry("disconnected, $status")
            }

            override fun onServicesDiscovered(from: BluetoothGatt, status: Int) {
                if (from !== gatt) return
                val value = from.getService(SERVICE)?.getCharacteristic(VALUE)
                if (value == null || !from.readCharacteristic(value)) retry("no value, $status")
            }

            override fun onCharacteristicRead(from: BluetoothGatt, value: BluetoothGattCharacteristic, bytes: ByteArray, status: Int) =
                read(from, status)

            @Deprecated("Before Android 13")
            override fun onCharacteristicRead(from: BluetoothGatt, value: BluetoothGattCharacteristic, status: Int) =
                read(from, status)
        }

        private fun read(from: BluetoothGatt, status: Int) {
            if (from !== gatt) return
            if (status != BluetoothGatt.GATT_SUCCESS) {
                retry("not read, $status")
                return
            }
            Log.i(TAG, "the other device was told over Bluetooth")
            disconnect()
        }

        /** Look again: Bluetooth connections often fail at first. */
        private fun retry(why: String, delay: Long = RETRY_MS) {
            Log.w(TAG, "telling the other device over Bluetooth: $why")
            disconnect()
            main.postDelayed(::scanAgain, delay)
        }

        private fun disconnect() {
            main.removeCallbacks(slow)
            val old = gatt ?: return
            gatt = null
            old.disconnect()
            old.close()
        }

        private fun stopScan() {
            if (!scanning) return
            scanning = false
            // Bluetooth may have been turned off since, which ends it too.
            runCatching { scanner.stopScan(found) }
        }

        fun close() {
            stopScan()
            disconnect()
        }
    }

    private companion object {
        const val TAG = "tape"
        const val ANSWER_MS = 8000L
        const val RETRY_MS = 500L
        /** Android refuses more than five searches in 30 s. */
        const val SCAN_RETRY_MS = 7000L

        /** Fixed: Android remembers the services of a device. Also in `HotspotSignal.swift`. */
        val SERVICE: UUID = UUID.fromString("7d1c2f7e-5f0b-4c55-9a53-2f1c9b7e6a10")
        val VALUE: UUID = UUID.fromString("7d1c2f7e-5f0b-4c55-9a53-2f1c9b7e6a11")
        val PERMISSIONS = listOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
    }
}
