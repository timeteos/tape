package expo.modules.tapedownloader

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.SystemClock
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.work.ForegroundInfo
import androidx.work.WorkInfo
import androidx.work.WorkManager
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Future

/** Independent of the Rust receiver: progress survives host detach, pruning and process death.
 * Workers all enter the foreground with the SAME aggregate. A single ticker renders it,
 * rather than letting three workers overwrite the notification with their own track. */
internal class DownloadNotifications private constructor(private val context: Context) {
    private val preferences = context.getSharedPreferences("tape-download-progress", Context.MODE_PRIVATE)
    private val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private val progress = restore()
    private var lastSave = 0L
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var ticker: Job? = null
    /** The workers in the foreground, in the order they entered it, as WorkManager keeps them. */
    private val workers = linkedMapOf<String, (ForegroundInfo) -> Future<*>>()
    private val transferring = mutableSetOf<String>()
    /** The worker whose notification WorkManager shows. WorkManager shows the
     * first to enter the foreground and, when it ends, the last one. On every
     * worker's update, it shows this one's cached notification again. */
    private var shown: String? = null
    private val open by lazy {
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
            PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        }
    }

    init {
        if (Build.VERSION.SDK_INT >= 26) manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW))
        // Resolve a crash between journal registration and WorkManager enqueue, before
        // anyone can register a new batch. Never treat a failed query as an empty queue.
        try {
            val infos = WorkManager.getInstance(context).getWorkInfosByTag(DownloadWorker.TAG).get()
            val known = infos.map { it.id.toString() }.toSet()
            progress.jobs.filter { (id, entry) -> entry.outcome == null && id !in known }
                .keys.toList().forEach { progress.complete(it, "failed") }
            reconcile(infos)
        } catch (error: Exception) {
            Log.w("TapeDownloadProgress", "Could not restore work state", error)
        }
        scope.launch {
            WorkManager.getInstance(context).getWorkInfosByTagFlow(DownloadWorker.TAG).collect { reconcile(it) }
        }
    }

    @Synchronized fun register(jobs: List<Pair<String, Long>>) {
        if (jobs.isEmpty()) return
        jobs.forEach { (id, size) -> progress.register(id, size) }
        save()
    }
    /** Enters the worker into the foreground. Sent under this lock, so WorkManager
     * receives the workers in the order of [workers]. */
    @Synchronized fun begin(id: String, size: Long, update: (ForegroundInfo) -> Future<*>): Future<*> {
        workers[id] = update
        if (shown == null) shown = id
        progress.register(id, size)
        progress.begin(id)
        if (ticker?.isActive != true) ticker = scope.launch {
            while (isActive) {
                delay(1_000)
                if (!render()) break
            }
        }
        return update(foregroundInfo(notification(snapshot())))
    }
    @Synchronized fun transferring(id: String, moving: Boolean) {
        if (moving) transferring += id else transferring -= id
    }
    @Synchronized fun leave(id: String) {
        workers.remove(id)
        if (shown == id) shown = workers.keys.lastOrNull()
        // None left, say the network went: WorkManager removed the notification,
        // and the ticker must not post it again until a worker comes back.
        if (workers.isEmpty()) {
            ticker?.cancel()
            ticker = null
            manager.cancel(ID)
        }
    }
    @Synchronized fun bytes(id: String, bytes: Long) {
        progress.progress(id, bytes, SystemClock.elapsedRealtime())
        if (SystemClock.elapsedRealtime() - lastSave >= 1_000) save()
    }
    @Synchronized fun reconcile(infos: List<WorkInfo>) {
        var changed = false
        for (info in infos) {
            val id = info.id.toString()
            if (id !in progress.jobs) continue
            if (info.state.isFinished && progress.jobs[id]?.outcome == null) {
                progress.complete(id, when (info.state) {
                    WorkInfo.State.SUCCEEDED -> "success"
                    WorkInfo.State.CANCELLED -> "cancelled"
                    else -> "failed"
                })
                changed = true
            }
        }
        if (changed) save()
    }
    /** Failed enqueue still belongs to the submitted batch, with an explicit failure. */
    @Synchronized fun failed(id: String) { progress.complete(id, "failed"); save() }
    @Synchronized fun snapshot(): DownloadProgress.Snapshot = progress.snapshot(SystemClock.elapsedRealtime())
    @Synchronized internal fun storedSnapshot(): String? = preferences.getString("jobs", null)

    @Synchronized private fun render(): Boolean {
        if (workers.isEmpty()) return false
        val notification = notification(snapshot())
        // WorkManager caches each worker's ForegroundInfo and shows the cache of
        // the shown one (see [shown]), which becomes the last to enter when it
        // ends. Refresh those two and those moving bytes, not every queued
        // worker: hundreds of refreshes a second, on the main thread, froze the app.
        val foreground = foregroundInfo(notification)
        val last = workers.keys.last()
        workers.filterKeys { it == shown || it == last || it in transferring }
            .values.forEach { update -> update(foreground) }
        manager.notify(ID, notification)
        return true
    }
    private fun notification(snapshot: DownloadProgress.Snapshot): Notification {
        val counts = buildString {
            append("${snapshot.completed} / ${snapshot.total} files")
            if (snapshot.failed > 0) append(" · ${snapshot.failed} failed")
            if (snapshot.cancelled > 0) append(" · ${snapshot.cancelled} cancelled")
        }
        val detail = progressText(snapshot.bytes, snapshot.expected)
        val estimate = snapshot.remainingSeconds?.let { "About ${remainingTime(it)} left" }
            ?: "Estimating time remaining…"
        val text = "$counts · $detail"
        return NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("Downloading music · ${percentDone(snapshot.bytes, snapshot.expected)}%")
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText("$counts\n$detail\n$estimate"))
            .setSubText(estimate)
            .setOngoing(true).setOnlyAlertOnce(true).setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setProgress(100, percentDone(snapshot.bytes, snapshot.expected), snapshot.expected == 0L)
            .setContentIntent(open)
            .build()
    }
    private fun foregroundInfo(notification: Notification) = if (Build.VERSION.SDK_INT >= 29)
        ForegroundInfo(ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        else ForegroundInfo(ID, notification)

    private fun save() {
        val jobs = JSONArray()
        progress.jobs.forEach { (id, entry) -> jobs.put(JSONObject().put("id", id).put("size", entry.size)
            .put("bytes", entry.bytes).put("outcome", entry.outcome ?: JSONObject.NULL)) }
        if (!preferences.edit().putString("jobs", jobs.toString()).commit())
            Log.w("TapeDownloadProgress", "Could not save download progress")
        lastSave = SystemClock.elapsedRealtime()
    }
    private fun restore(): DownloadProgress {
        return try {
            val array = JSONArray(preferences.getString("jobs", "[]"))
            val entries = linkedMapOf<String, DownloadProgress.Entry>()
            for (i in 0 until array.length()) {
                val item = array.getJSONObject(i)
                val size = item.getLong("size").coerceAtLeast(0)
                entries[item.getString("id")] = DownloadProgress.Entry(size, item.getLong("bytes").coerceIn(0, size),
                    if (item.isNull("outcome")) null else item.getString("outcome"))
            }
            DownloadProgress(entries)
        } catch (error: Exception) {
            Log.w("TapeDownloadProgress", "Ignoring unreadable progress journal", error)
            DownloadProgress()
        }
    }
    companion object {
        const val ID = 4201
        private const val CHANNEL = "tape-downloads"
        @Volatile private var instance: DownloadNotifications? = null
        fun get(context: Context): DownloadNotifications = instance ?: synchronized(this) {
            instance ?: DownloadNotifications(context.applicationContext).also { instance = it }
        }
    }
}
