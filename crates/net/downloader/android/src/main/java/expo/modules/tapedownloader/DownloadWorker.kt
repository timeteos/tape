package expo.modules.tapedownloader

import android.content.Context
import android.os.SystemClock
import android.util.Log
import androidx.work.*
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import javax.net.ssl.SSLContext
import javax.net.ssl.X509TrustManager
import java.security.cert.X509Certificate
import kotlin.concurrent.withLock
import kotlin.coroutines.resume
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okhttp3.*

/** WorkManager can mark a cancelled work finished before its socket has closed.
 * These locks are striped by work id, so the IO and the cleanup of the *same*
 * work are serialized until the IO really stops. Two attempts for one file
 * hold different locks: a late attempt is kept off the file by the persisted
 * state re-check in the worker, not by this lock. */
internal object DownloadIo {
    private val locks = Array(64) { ReentrantLock() }
    val executor = Executors.newFixedThreadPool(3)
    fun <T> locked(id: UUID, body: () -> T): T = locks[(id.hashCode() and Int.MAX_VALUE) % locks.size].withLock(body)
}

class DownloadWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val started = SystemClock.elapsedRealtime()
        val destination = File(inputData.getString(DESTINATION) ?: return Result.failure())
        val size = inputData.getLong(SIZE, -1)
        val url = inputData.getString(URL) ?: return Result.failure()
        val silent = inputData.getBoolean(SILENT, false)
        var call: Call? = null
        // Made on an IO thread: making it waits for WorkManager, whose work runs
        // on Dispatchers.Default too; workers blocking every Default thread on it
        // at startup left WorkManager none to answer with.
        val notifications = if (silent) null
            else withContext(Dispatchers.IO) { DownloadNotifications.get(applicationContext) }
        return try {
            require(size >= 0 && destination.isAbsolute) { "invalid download job" }
            val request = Request.Builder().url(url).build()
            require(request.url.isHttps) { "ticket URL must use HTTPS" }
            call = client.newCall(request)
            if (notifications != null) {
                val entered = notifications.begin(id.toString(), size) { setForegroundAsync(it) }
                withContext(Dispatchers.IO) { entered.get() }
            }
            val transfer = call
            suspendCancellableCoroutine { continuation ->
                continuation.invokeOnCancellation { transfer.cancel() }
                DownloadIo.executor.execute {
                    val result = DownloadIo.locked(id) {
                        val ioStarted = SystemClock.elapsedRealtime()
                        Log.i("TapeDownloadPerf", "io_start work=$id queue_ms=${ioStarted - started} size=$size")
                        var ownsFile = false
                        try {
                            if (isStopped || transfer.isCanceled() || WorkManager.getInstance(applicationContext)
                                    .getWorkInfoById(id).get()?.state != WorkInfo.State.RUNNING) {
                                throw java.io.IOException("cancelled")
                            }
                            ownsFile = true
                            notifications?.transferring(id.toString(), true)
                            destination.parentFile?.mkdirs()
                            transfer.execute().use { response ->
                                Log.i("TapeDownloadPerf", "headers work=$id elapsed_ms=${SystemClock.elapsedRealtime() - ioStarted}")
                                check(response.isSuccessful) { "HTTP ${response.code}" }
                                val body = requireNotNull(response.body) { "empty response" }
                                var lastProgress = 0L
                                body.byteStream().use { input ->
                                    DeviceOutput(onDevice { destination.outputStream() }).use { output ->
                                        copyExact(input, output, size, { isStopped || transfer.isCanceled() }) { bytes ->
                                            val now = android.os.SystemClock.elapsedRealtime()
                                            // Rust reads these bytes while attached (DownloadController).
                                            if (now - lastProgress >= PROGRESS_EVERY_MS || bytes == size) {
                                                lastProgress = now
                                                setProgressAsync(workDataOf(BYTES to bytes))
                                                notifications?.bytes(id.toString(), bytes)
                                            }
                                        }
                                    }
                                }
                            }
                            Log.i("TapeDownloadPerf", "finished work=$id size=$size io_ms=${SystemClock.elapsedRealtime() - ioStarted} total_ms=${SystemClock.elapsedRealtime() - started}")
                            Result.success()
                        } catch (error: Exception) {
                            Log.i("TapeDownloadPerf", "failed work=$id elapsed_ms=${SystemClock.elapsedRealtime() - ioStarted} reason=${error.javaClass.simpleName}")
                            // A cancelled task that starts late never owns this
                            // path: a later attempt might already be writing it.
                            if (ownsFile) destination.delete()
                            failure(error)
                        } finally {
                            if (ownsFile) notifications?.transferring(id.toString(), false)
                        }
                    }
                    continuation.resume(result)
                }
            }
        } catch (error: Exception) {
            call?.cancel()
            failure(error)
        } finally {
            notifications?.leave(id.toString())
        }
    }

    private fun failure(error: Exception) = Result.failure(workDataOf(
        REASON to (error.message ?: "download failed").take(1000),
        KIND to failureKind(error, isStopped)))

    companion object {
        const val TAG = "tape-download"
        const val BLOB = "blob"
        const val DESTINATION = "destination"
        const val URL = "url"
        const val SIZE = "size"
        const val SILENT = "silent"
        const val BYTES = "bytes"
        const val REASON = "reason"
        const val KIND = "kind"
        const val PROGRESS_EVERY_MS = 250L
        const val BLOB_TAG = "tape-blob:"
        const val PATH_TAG = "tape-path:"

        // ADR 0005 §6: trust is relaxed for this client only. The ticket authorizes
        // access and Rust checks the file hash. No process-wide TLS defaults change.
        private val client: OkHttpClient by lazy {
            val trust = object : X509TrustManager {
                override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) = Unit
                override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) = Unit
                override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
            }
            val tls = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), null) }
            OkHttpClient.Builder().sslSocketFactory(tls.socketFactory, trust)
                .hostnameVerifier { _, _ -> true }.protocols(listOf(Protocol.HTTP_1_1))
                .followRedirects(false).followSslRedirects(false)
                .connectTimeout(10, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build()
        }
    }
}
