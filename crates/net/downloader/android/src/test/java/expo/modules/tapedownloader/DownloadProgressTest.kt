package expo.modules.tapedownloader

import org.junit.Assert.*
import org.junit.Test

class DownloadProgressTest {
    @Test fun queuedFilesAndConcurrentWorkersShareOneDenominator() {
        val progress = DownloadProgress()
        repeat(12) { progress.register("$it", 1_000) }
        progress.progress("0", 400, 0)
        progress.progress("1", 600, 0)
        progress.complete("0", "success")
        val snapshot = progress.snapshot(500)
        assertEquals(12, snapshot.total)
        assertEquals(1, snapshot.completed)
        assertEquals(11, snapshot.running)
        assertEquals(12_000L, snapshot.expected)
        assertEquals(1_600L, snapshot.bytes)
        // Starting another track never replaces progress with that track's zero.
        progress.begin("2")
        assertEquals(1_600L, progress.snapshot(1_000).bytes)
    }
    @Test fun estimatesUseCombinedThroughputAndDisappearWhenStalled() {
        val progress = DownloadProgress()
        progress.register("a", 10_000)
        progress.register("b", 10_000)
        progress.progress("a", 1_000, 0)
        assertNull(progress.snapshot(500).remainingSeconds)
        progress.progress("b", 4_000, 2_000)
        assertEquals(6L, progress.snapshot(2_000).remainingSeconds)
        assertNull(progress.snapshot(13_000).remainingSeconds)
    }
    @Test fun replayAndLateProgressCannotReviveFinishedAttempts() {
        val progress = DownloadProgress()
        progress.register("a", 100)
        progress.complete("a", "success")
        progress.complete("a", "failed")
        progress.progress("a", 1, 100)
        progress.register("a", 100)
        assertEquals(1, progress.snapshot(100).completed)
        assertEquals(100L, progress.snapshot(100).bytes)
        progress.register("b", 200)
        assertEquals(1, progress.snapshot(200).total)
        assertEquals(200L, progress.snapshot(200).expected)
        assertEquals(0L, progress.snapshot(200).bytes)
    }
    @Test fun errorsCancellationAndRestartKeepTheBatchHonest() {
        val progress = DownloadProgress()
        repeat(3) { progress.register("$it", 100) }
        progress.progress("0", 200, 0)
        progress.complete("0", "success")
        progress.complete("1", "failed")
        progress.complete("2", "cancelled")
        val restored = DownloadProgress(progress.jobs.mapValues { it.value.copy() }.toMutableMap())
        assertEquals(progress.snapshot(0), restored.snapshot(0))
        assertEquals(1, restored.snapshot(0).failed)
        assertEquals(1, restored.snapshot(0).cancelled)
        assertEquals(0, restored.snapshot(0).running)
        assertNull(restored.snapshot(0).remainingSeconds)
    }
    @Test fun retryingAStoppedWorkerResetsOnlyItsPartialBytes() {
        val progress = DownloadProgress()
        progress.register("a", 100)
        progress.register("b", 200)
        progress.progress("a", 50, 0)
        progress.progress("b", 150, 3_000)
        progress.begin("a")
        assertEquals(150L, progress.snapshot(4_000).bytes)
        assertEquals(2, progress.snapshot(4_000).total)
        assertNull(progress.snapshot(4_000).remainingSeconds)
    }
    @Test fun estimatesAndHugeByteCountsAreFormattedWithoutOverflow() {
        assertEquals(50, percentDone(Long.MAX_VALUE / 2, Long.MAX_VALUE))
        assertEquals("less than a minute", remainingTime(59))
        assertEquals("2 min", remainingTime(61))
        assertEquals("1 h 1 min", remainingTime(3_601))
    }
}
