package expo.modules.tapedownloader

import android.content.Context
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.work.*
import java.io.File
import java.util.concurrent.Executors
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.distinctUntilChangedBy
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

internal data class DownloadJob(val id: String, val url: String, val destination: String, val size: Long, val silent: Boolean)
/** `kind` (a [FailureKind]) says whose side a failure was on; unused on success. */
internal data class Outcome(val id: String, val success: Boolean, val reason: String,
                            val kind: String = FailureKind.PEER)

/** All enqueue, cancel and outcome handling is ordered on one control thread.
 * WorkManager and its persisted inputs outlive this observer and the Rust app. */
internal class DownloadController(context: Context) {
    private val work = WorkManager.getInstance(context.applicationContext)
    private val notifications by lazy { DownloadNotifications.get(context) }
    private val preferences = context.getSharedPreferences("tape-download-outcomes", Context.MODE_PRIVATE)
    private val control = Executors.newSingleThreadExecutor()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var sink: ((Outcome) -> Boolean)? = null
    /** Told the bytes of each running work (blob, bytes) while attached. */
    @Volatile private var progressSink: ((String, Long) -> Unit)? = null
    private val acknowledged = preferences.getStringSet("acknowledged", emptySet())!!.toMutableSet()

    // Each observer reads only the works it needs, whatever the queue's size:
    // the terminal ones to deliver, the running ones for their bytes.
    private val terminalQuery = WorkQuery.Builder.fromTags(listOf(DownloadWorker.TAG))
        .addStates(listOf(WorkInfo.State.SUCCEEDED, WorkInfo.State.FAILED, WorkInfo.State.CANCELLED))
        .build()
    private val runningQuery = WorkQuery.Builder.fromTags(listOf(DownloadWorker.TAG))
        .addStates(listOf(WorkInfo.State.RUNNING)).build()
    private val unfinishedQuery = WorkQuery.Builder.fromTags(listOf(DownloadWorker.TAG))
        .addStates(listOf(WorkInfo.State.ENQUEUED, WorkInfo.State.RUNNING, WorkInfo.State.BLOCKED)).build()

    init {
        scope.launch {
            work.getWorkInfosFlow(terminalQuery)
                .distinctUntilChangedBy { infos -> infos.map { it.id } }
                .collect { control.execute { deliver() } }
        }
        // The workers publish their bytes every PROGRESS_EVERY_MS at most.
        scope.launch {
            work.getWorkInfosFlow(runningQuery).collect { infos ->
                val receiver = progressSink ?: return@collect
                for (info in infos) {
                    val bytes = info.progress.getLong(DownloadWorker.BYTES, -1)
                    val blob = blobOrNull(info) ?: continue
                    if (bytes >= 0) receiver(blob, bytes)
                }
            }
        }
    }

    fun attach(receiver: ((Outcome) -> Boolean)?) { control.execute { sink = receiver; deliver() } }

    /** Attach and deliver pending outcomes before returning, so a failed
     * attach is reported to the caller instead of leaving a deaf adapter. */
    fun attachBlocking(receiver: ((Outcome) -> Boolean)?, progress: ((String, Long) -> Unit)? = null) =
        blocking { sink = receiver; progressSink = progress; deliver() }

    /** Record every job in WorkManager before returning (never on the main
     * thread). Returns the outcome of each job that was not recorded;
     * accepted jobs report through the sink like any other download. */
    fun submit(jobs: List<DownloadJob>): List<Outcome> = blocking {
        val started = SystemClock.elapsedRealtime()
        Log.i("TapeDownloadPerf", "submit_start count=${jobs.size}")
        // Deliver a previous attempt before allowing the same blob to run again.
        deliver()
        val active = infos().filter { !it.state.isFinished }.mapNotNull { blobOrNull(it) }.toSet()
        val failures = mutableListOf<Outcome>()
        val requests = jobs.distinctBy { it.id }.filter { it.id !in active }.mapNotNull { job ->
            // The URL is the peer's address and ticket: a bad one is the peer's side (as on iOS).
            if (job.url.toHttpUrlOrNull()?.isHttps != true) {
                failures.add(Outcome(job.id, false, "Invalid download URL", FailureKind.PEER))
                return@mapNotNull null
            }
            try {
                require(job.size >= 0 && File(job.destination).isAbsolute)
                val request = OneTimeWorkRequestBuilder<DownloadWorker>()
                    .setInputData(workDataOf(DownloadWorker.BLOB to job.id, DownloadWorker.URL to job.url,
                        DownloadWorker.DESTINATION to job.destination, DownloadWorker.SIZE to job.size,
                        DownloadWorker.SILENT to job.silent))
                    .addTag(DownloadWorker.TAG).addTag(DownloadWorker.BLOB_TAG + job.id)
                    .addTag(DownloadWorker.PATH_TAG + job.destination)
                    .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                    .build()
                job to request
            } catch (error: Exception) {
                failures.add(Outcome(job.id, false, error.message ?: "invalid download job", FailureKind.LOCAL))
                null
            }
        }
        // Register non-silent submissions before any worker starts: queued files
        // contribute to the denominator, not only the three currently copying.
        notifications.register(
            requests.filterNot { (job, _) -> job.silent }
                .map { (job, request) -> request.id.toString() to job.size }
        )
        // One transaction and one reschedule for the whole batch: enqueuing
        // works one by one costs a reschedule of every queued work each, which
        // took minutes for a library. A blob runs once: `active` and this
        // thread keep a second attempt out while one is unfinished.
        if (requests.isNotEmpty()) {
            try {
                work.enqueue(requests.map { (_, request) -> request }).result.get()
            } catch (error: Exception) {
                for ((job, request) in requests) {
                    if (!job.silent) notifications.failed(request.id.toString())
                    failures.add(Outcome(job.id, false, error.message ?: "could not enqueue download", FailureKind.LOCAL))
                }
            }
        }
        Log.i("TapeDownloadPerf", "submit_end count=${jobs.size} failed=${failures.size} elapsed_ms=${SystemClock.elapsedRealtime() - started}")
        failures
    }

    /** The blobs still running. Fails the whole call if any of our works
     * lacks its blob tag: skipping it could hide a live download, and the
     * caller treats a failure as "unknown" and settles nothing. */
    fun active(): List<String> = blocking {
        infos().filter { !it.state.isFinished }.map { blob(it) }.distinct()
    }

    fun cancel(ids: List<String>) = blocking {
        val wanted = ids.toSet()
        // Submit runs on this thread too: no work of ours starts meanwhile.
        val unfinished = work.getWorkInfos(unfinishedQuery).get()
        // A work whose blob tag cannot be read cannot match an id, so it
        // cannot block cancelling the others.
        val cancelled = unfinished.filter { blobOrNull(it) in wanted }
        try {
            if (cancelled.isNotEmpty() && cancelled.size == unfinished.size) {
                // All of ours: one transaction and one reschedule. Each
                // cancelWorkById reschedules every queued work (hundreds of
                // milliseconds each, with a library queued).
                work.cancelAllWorkByTag(DownloadWorker.TAG).result.get()
            } else {
                // Queued works first: cancelling a running one frees its slot,
                // which WorkManager would fill with the next queued work.
                for (info in cancelled.sortedBy { it.state == WorkInfo.State.RUNNING }) {
                    work.cancelWorkById(info.id).result.get()
                }
            }
        } finally {
            for (info in cancelled) {
                // Cancellation in WorkManager's database is earlier than IO stopping.
                // The worker checks that database under this same lock before opening a file.
                try {
                    DownloadIo.locked(info.id) { pathOrNull(info)?.let { File(it).delete() } }
                } catch (error: Exception) {
                    // One work's cleanup must not block the rest; deliver()
                    // below retries the delete for terminal works.
                }
            }
        }
        deliver()
    }

    private fun infos(): List<WorkInfo> = work.getWorkInfosByTag(DownloadWorker.TAG).get()
    private fun blob(info: WorkInfo) = info.tags.firstOrNull { it.startsWith(DownloadWorker.BLOB_TAG) }
        ?.removePrefix(DownloadWorker.BLOB_TAG) ?: error("download work ${info.id} has no blob tag")
    private fun blobOrNull(info: WorkInfo) = info.tags.firstOrNull { it.startsWith(DownloadWorker.BLOB_TAG) }
        ?.removePrefix(DownloadWorker.BLOB_TAG)
    private fun pathOrNull(info: WorkInfo) = info.tags.firstOrNull { it.startsWith(DownloadWorker.PATH_TAG) }
        ?.removePrefix(DownloadWorker.PATH_TAG)

    private fun deliver() {
        val started = SystemClock.elapsedRealtime()
        var delivered = 0
        val infos = work.getWorkInfos(terminalQuery).get()
        notifications.reconcile(infos)
        val receiver = sink ?: return
        var refused = false
        for (info in infos) {
            if (info.id.toString() in acknowledged) continue
            // A work we cannot identify has no outcome to deliver; it must
            // not block the others (and is never acknowledged or pruned here).
            val blob = blobOrNull(info) ?: continue
            val path = pathOrNull(info) ?: continue
            val success = info.state == WorkInfo.State.SUCCEEDED
            DownloadIo.locked(info.id) { if (!success) File(path).delete() }
            val cancelled = info.state == WorkInfo.State.CANCELLED
            val reason = if (cancelled) "cancelled"
                else info.outputData.getString(DownloadWorker.REASON) ?: "download failed"
            val kind = if (cancelled) FailureKind.CANCELLED
                else info.outputData.getString(DownloadWorker.KIND) ?: FailureKind.PEER
            val outcome = if (success) Outcome(blob, true, "") else Outcome(blob, false, reason, kind)
            if (!receiver(outcome)) { refused = true; break }
            delivered += 1
            acknowledged.add(info.id.toString())
        }
        // Saved once per pass (one write per outcome took seconds for a
        // library), before this thread can enqueue another attempt: otherwise
        // an older terminal WorkInfo could be replayed against that newer
        // attempt. Dying before this replays the outcomes to the next start,
        // which settles files by their content.
        if (delivered > 0) {
            check(preferences.edit().putStringSet("acknowledged", acknowledged.toSet()).commit())
        }
        if (refused) return
        // pruneWork deletes every finished work when it runs, not the ones
        // checked here: a download ending meanwhile would go undelivered. So
        // prune only once none of ours can end (submit and cancel run on this
        // thread), and never another feature's retained outcomes.
        val unfinished = work.getWorkInfos(unfinishedQuery).get()
        val terminal = work.getWorkInfos(WorkQuery.Builder.fromStates(listOf(
            WorkInfo.State.SUCCEEDED, WorkInfo.State.FAILED, WorkInfo.State.CANCELLED)).build()).get()
        if (unfinished.isEmpty() && terminal.isNotEmpty() && terminal.all { it.id.toString() in acknowledged }) {
            work.pruneWork().result.get()
        }
        // Only terminal works are ever acknowledged.
        val remaining = work.getWorkInfos(terminalQuery).get().map { it.id.toString() }.toSet()
        if (acknowledged.retainAll(remaining)) {
            check(preferences.edit().putStringSet("acknowledged", acknowledged.toSet()).commit())
        }
        val elapsed = SystemClock.elapsedRealtime() - started
        if (delivered > 0 || elapsed > 1000) Log.i("TapeDownloadPerf", "deliver count=$delivered rows=${infos.size} elapsed_ms=$elapsed")
    }

    private fun <T> blocking(body: () -> T): T {
        check(Looper.myLooper() != Looper.getMainLooper()) { "download query cannot block the main thread" }
        return control.submit<T> { body() }.get()
    }

    /** Detach the host, leaving persisted jobs running. Used when Rust closes. */
    fun detach() = blocking { sink = null; progressSink = null }

    fun close() {
        scope.cancel()
        runBlocking { scope.coroutineContext[Job]!!.join() }
        // This also drains callbacks already queued by the flow.
        detach()
        control.shutdown()
    }
}
