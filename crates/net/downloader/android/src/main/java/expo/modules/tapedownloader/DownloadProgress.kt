package expo.modules.tapedownloader

import kotlin.math.ceil

/** One aggregate for overlapping submissions. Work UUIDs identify attempts, not callbacks. */
internal class DownloadProgress(val jobs: MutableMap<String, Entry> = linkedMapOf()) {
    data class Entry(val size: Long, var bytes: Long = 0, var outcome: String? = null)
    data class Snapshot(val total: Int, val completed: Int, val failed: Int, val cancelled: Int,
                        val bytes: Long, val expected: Long, val remainingSeconds: Long?) {
        val running: Int get() = total - completed - failed - cancelled
    }
    private var sampleAt: Long? = null
    private var sampleBytes = 0L
    private var lastChange = 0L

    fun register(id: String, size: Long) {
        if (id in jobs) return
        require(size >= 0)
        if (jobs.values.none { it.outcome == null }) { jobs.clear(); resetRate() }
        jobs[id] = Entry(size)
    }
    fun begin(id: String) {
        jobs[id]?.takeIf { it.outcome == null }?.let {
            // A stopped WorkManager attempt restarts from zero, without adding a track.
            if (it.bytes > 0) { it.bytes = 0; resetRate() }
        }
    }
    fun progress(id: String, bytes: Long, now: Long) {
        val job = jobs[id]?.takeIf { it.outcome == null } ?: return
        if (sampleAt == null) { sampleAt = now; sampleBytes = transferred() }
        val next = bytes.coerceIn(job.bytes, job.size)
        if (next != job.bytes) lastChange = now
        job.bytes = next
    }
    fun complete(id: String, outcome: String) {
        val job = jobs[id]?.takeIf { it.outcome == null } ?: return
        require(outcome in listOf("success", "failed", "cancelled"))
        job.outcome = outcome
        if (outcome == "success") job.bytes = job.size
    }
    fun snapshot(now: Long): Snapshot {
        val elapsed = sampleAt?.let { now - it } ?: 0
        val bytes = transferred()
        val pending = jobs.values.filter { it.outcome == null }.sumOf { it.size - it.bytes }
        val delta = bytes - sampleBytes
        val eta = if (pending > 0 && elapsed >= 2_000 && delta > 0 && now - lastChange <= 10_000)
            ceil(pending.toDouble() * elapsed / delta / 1_000).toLong() else null
        return Snapshot(jobs.size, jobs.values.count { it.outcome == "success" },
            jobs.values.count { it.outcome == "failed" }, jobs.values.count { it.outcome == "cancelled" },
            bytes, jobs.values.sumOf { it.size }, eta)
    }
    private fun transferred() = jobs.values.sumOf { it.bytes }
    private fun resetRate() { sampleAt = null; sampleBytes = 0; lastChange = 0 }
}
