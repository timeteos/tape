package expo.modules.tapedownloader

import android.app.NotificationChannel
import android.app.PendingIntent
import android.app.NotificationManager
import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.core.app.NotificationCompat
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
import kotlinx.coroutines.suspendCancellableCoroutine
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
        val destination = File(inputData.getString(DESTINATION) ?: return Result.failure())
        val size = inputData.getLong(SIZE, -1)
        val url = inputData.getString(URL) ?: return Result.failure()
        var call: Call? = null
        return try {
            require(size >= 0 && destination.isAbsolute) { "invalid download job" }
            val request = Request.Builder().url(url).build()
            require(request.url.isHttps) { "ticket URL must use HTTPS" }
            call = client.newCall(request)
            setForeground(notification(0, size))
            val transfer = call
            suspendCancellableCoroutine { continuation ->
                continuation.invokeOnCancellation { transfer.cancel() }
                DownloadIo.executor.execute {
                    val result = DownloadIo.locked(id) {
                        var ownsFile = false
                        try {
                            if (isStopped || transfer.isCanceled() || WorkManager.getInstance(applicationContext)
                                    .getWorkInfoById(id).get()?.state != WorkInfo.State.RUNNING) {
                                throw java.io.IOException("cancelled")
                            }
                            ownsFile = true
                            destination.parentFile?.mkdirs()
                            transfer.execute().use { response ->
                                check(response.isSuccessful) { "HTTP ${response.code}" }
                                val body = requireNotNull(response.body) { "empty response" }
                                var lastProgress = 0L
                                body.byteStream().use { input ->
                                    destination.outputStream().use { output ->
                                        copyExact(input, output, size, { isStopped || transfer.isCanceled() }) { bytes ->
                                            val now = android.os.SystemClock.elapsedRealtime()
                                            if (now - lastProgress >= 500 || bytes == size) {
                                                lastProgress = now
                                                setProgressAsync(workDataOf(BYTES to bytes))
                                                setForegroundAsync(notification(bytes, size))
                                            }
                                        }
                                    }
                                }
                            }
                            Result.success()
                        } catch (error: Exception) {
                            // A cancelled task that starts late never owns this
                            // path: a later attempt might already be writing it.
                            if (ownsFile) destination.delete()
                            Result.failure(workDataOf(REASON to (error.message ?: "download failed").take(1000)))
                        }
                    }
                    continuation.resume(result)
                }
            }
        } catch (error: Exception) {
            call?.cancel()
            Result.failure(workDataOf(REASON to (error.message ?: "download failed").take(1000)))
        }
    }

    private fun notification(bytes: Long, size: Long): ForegroundInfo {
        val manager = applicationContext.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= 26) {
            manager.createNotificationChannel(NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW))
        }
        val notification = NotificationCompat.Builder(applicationContext, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("Downloading library files")
            .setContentText(progressText(bytes, size))
            .setOngoing(true)
            .setProgress(100, percentDone(bytes, size), size == 0L)
            .apply {
                // Tapping the notification brings the app forward, like its launcher icon.
                applicationContext.packageManager.getLaunchIntentForPackage(applicationContext.packageName)?.let {
                    setContentIntent(PendingIntent.getActivity(applicationContext, 0, it,
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
                }
            }
            .build()
        // One shared notification slot for all downloads: work UUIDs hashed
        // into an int could collide and clobber another download's notice.
        return if (Build.VERSION.SDK_INT >= 29) ForegroundInfo(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        else ForegroundInfo(NOTIFICATION_ID, notification)
    }

    companion object {
        const val TAG = "tape-download"
        const val BLOB = "blob"
        const val DESTINATION = "destination"
        const val URL = "url"
        const val SIZE = "size"
        const val BYTES = "bytes"
        const val REASON = "reason"
        const val BLOB_TAG = "tape-blob:"
        const val PATH_TAG = "tape-path:"
        private const val CHANNEL = "tape-downloads"
        private const val NOTIFICATION_ID = 4201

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
