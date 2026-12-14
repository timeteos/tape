package expo.modules.tapedownloader

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.work.WorkInfo
import androidx.work.WorkManager
import java.io.File
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import org.junit.*
import org.junit.Assert.*
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class DownloadTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private lateinit var server: MockWebServer
    private lateinit var controller: DownloadController
    private val outcomes = LinkedBlockingQueue<Outcome>()
    private lateinit var folder: File

    @Before fun open() {
        folder = File(context.cacheDir, "download-test-${UUID.randomUUID()}").apply { mkdirs() }
        val certificate = HeldCertificate.Builder().commonName("self signed test").build()
        val tls = HandshakeCertificates.Builder().heldCertificate(certificate).build()
        server = MockWebServer().apply { useHttps(tls.sslSocketFactory(), false); start() }
        controller = DownloadController(context)
        controller.attach { outcomes.add(it); true }
    }
    @After fun close() {
        controller.cancel(controller.active())
        controller.close()
        server.shutdown()
        folder.deleteRecursively()
    }
    private fun job(size: Long, name: String = UUID.randomUUID().toString(), silent: Boolean = false) = DownloadJob(
        "blake3:${name.replace("-", "").repeat(2)}", server.url("/t/token/blob").toString(), File(folder, name).absolutePath, size, silent)
    private fun outcome(): Outcome = requireNotNull(outcomes.poll(30, TimeUnit.SECONDS)) { "no download outcome" }
    private fun waitFor(condition: () -> Boolean) {
        val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(20)
        while (!condition()) {
            check(System.nanoTime() < until) { "condition timed out" }
            Thread.sleep(20)
        }
    }
    @Test fun batchProgressIncludesQueuedFilesAndOutlivesTheRustHost() {
        val size = 64 * 1024L
        val jobs = List(6) { job(size) }
        repeat(jobs.size) {
            server.enqueue(MockResponse().setBody("x".repeat(size.toInt()))
                .throttleBody(4096, 100, TimeUnit.MILLISECONDS))
        }
        assertTrue(controller.submit(jobs).isEmpty())
        val notifications = DownloadNotifications.get(context)
        waitFor { notifications.snapshot().bytes > 0 }
        val snapshot = notifications.snapshot()
        assertEquals(6, snapshot.total)
        assertEquals(6 * size, snapshot.expected)
        val manager = context.getSystemService(android.content.Context.NOTIFICATION_SERVICE)
            as android.app.NotificationManager
        waitFor {
            manager.activeNotifications.any { it.id == DownloadNotifications.ID &&
                it.notification.extras.getCharSequence("android.text").toString().contains("/ 6 files") }
        }
        assertEquals(1, manager.activeNotifications.count { it.id == DownloadNotifications.ID })
        val stored = org.json.JSONArray(notifications.storedSnapshot())
        assertEquals(6, stored.length())
        controller.close()
        controller = DownloadController(context)
        controller.attach { outcomes.add(it); true }
        val ended = List(6) { outcome() }
        assertEquals(jobs.map { it.id }.toSet(), ended.map { it.id }.toSet())
        assertTrue(ended.all { it.success })
        waitFor { notifications.snapshot().running == 0 }
        assertEquals(6, notifications.snapshot().completed)
        assertEquals(6 * size, notifications.snapshot().bytes)
        // Foreground cleanup must not leave a permanent aggregate notification.
        waitFor { manager.activeNotifications.none { it.id == DownloadNotifications.ID } }
    }
    @Test fun batchFailuresDoNotResetTheTotalOrCountAsCompletedFiles() {
        server.enqueue(MockResponse().setBody("music"))
        server.enqueue(MockResponse().setBody("too long"))
        val jobs = listOf(job(5), job(5))
        controller.submit(jobs)
        val ended = List(2) { outcome() }
        assertEquals(1, ended.count { it.success })
        val snapshot = DownloadNotifications.get(context).snapshot()
        assertEquals(2, snapshot.total)
        assertEquals(1, snapshot.completed)
        assertEquals(1, snapshot.failed)
        assertEquals(0, snapshot.running)
    }
    @Test fun everyOutcomeOfABatchIsDelivered() {
        // Works ending while a delivered one is being pruned must not be
        // pruned with it: their outcome would never reach Rust. A race: the
        // bodies take a while, so that workers report progress (queued on
        // WorkManager's serial executor, ahead of a prune) as others end.
        val size = 16 * 1024L
        repeat(3) {
            val jobs = List(40) { job(size) }
            repeat(jobs.size) { index ->
                server.enqueue(MockResponse().setBody("x".repeat(size.toInt()))
                    .throttleBody(1024L * (1 + index % 4), 20, TimeUnit.MILLISECONDS))
            }
            assertTrue(controller.submit(jobs).isEmpty())
            val ended = List(jobs.size) { outcome() }
            assertEquals(jobs.map { it.id }.toSet(), ended.map { it.id }.toSet())
            assertTrue(ended.all { it.success })
            waitFor { DownloadNotifications.get(context).snapshot().running == 0 }
        }
    }
    @Test fun selfSignedHttpsSuccessAndHttp11() {
        server.enqueue(MockResponse().setBody("music"))
        val job = job(5)
        controller.submit(listOf(job))
        assertEquals(Outcome(job.id, true, ""), outcome())
        assertEquals("music", File(job.destination).readText())
        assertTrue(controller.active().isEmpty())
        assertEquals("GET /t/token/blob HTTP/1.1", server.takeRequest(5, TimeUnit.SECONDS)!!.requestLine)
        assertNull(outcomes.poll(200, TimeUnit.MILLISECONDS))
    }
    @Test fun wrongSizesFailAndDeleteFiles() {
        for (expected in listOf(2L, 20L)) {
            server.enqueue(MockResponse().setBody("music"))
            val job = job(expected)
            controller.submit(listOf(job))
            val ended = outcome()
            assertEquals(job.id, ended.id)
            assertFalse(ended.success)
            assertFalse(File(job.destination).exists())
        }
    }
    @Test fun cancelWaitsForIoAndSendsFailureBeforeReturning() {
        server.enqueue(MockResponse().setBody("x".repeat(1024 * 1024)).throttleBody(1024, 100, TimeUnit.MILLISECONDS))
        val job = job(1024 * 1024L)
        controller.submit(listOf(job))
        waitFor { File(job.destination).length() > 0 }
        assertEquals(listOf(job.id), controller.active())
        controller.cancel(listOf(job.id))
        val ended = outcomes.poll() ?: error("cancel returned before Failed")
        assertEquals(job.id, ended.id)
        assertFalse(ended.success)
        assertFalse(File(job.destination).exists())
        assertTrue(controller.active().isEmpty())
        Thread.sleep(200)
        assertFalse(File(job.destination).exists())
        assertNull(outcomes.poll())
    }
    @Test fun cancellingEveryDownloadStopsThemAllAndStartsNoOther() {
        val size = 64 * 1024L
        val jobs = List(60) { job(size) }
        repeat(jobs.size) {
            server.enqueue(MockResponse().setBody("x".repeat(size.toInt()))
                .throttleBody(1024, 100, TimeUnit.MILLISECONDS))
        }
        assertTrue(controller.submit(jobs).isEmpty())
        waitFor { jobs.any { File(it.destination).length() > 0 } }
        val started = System.nanoTime()
        controller.cancel(jobs.map { it.id })
        android.util.Log.i("TapeDownloadTest",
            "cancel_all count=${jobs.size} elapsed_ms=${TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started)}")
        val requests = server.requestCount
        val ended = List(jobs.size) { outcomes.poll() ?: error("cancel returned before every Failed") }
        assertEquals(jobs.map { it.id }.toSet(), ended.map { it.id }.toSet())
        assertTrue(ended.none { it.success })
        assertTrue(controller.active().isEmpty())
        Thread.sleep(300)
        assertEquals(requests, server.requestCount)
        assertTrue(jobs.none { File(it.destination).exists() })
    }
    @Test fun cancellingSomeDownloadsLeavesTheOthers() {
        // Those to cancel are slow, so that none ends before the cancel (a
        // submit takes a while, and workers start meanwhile).
        val slow = 64 * 1024L
        val fast = 16 * 1024L
        fun named(size: Long) = job(size).let { it.copy(url = server.url("/t/token/${it.id}").toString()) }
        val jobs = List(12) { index -> named(if (index % 2 == 1) slow else fast) }
        val (cancelled, kept) = jobs.partition { it.size == slow }
        server.dispatcher = object : okhttp3.mockwebserver.Dispatcher() {
            override fun dispatch(request: okhttp3.mockwebserver.RecordedRequest): MockResponse {
                val job = jobs.first { request.path!!.endsWith(it.id) }
                return MockResponse().setBody("x".repeat(job.size.toInt()))
                    .throttleBody(1024, if (job.size == slow) 100 else 5, TimeUnit.MILLISECONDS)
            }
        }
        assertTrue(controller.submit(jobs).isEmpty())
        controller.cancel(cancelled.map { it.id })
        val ended = List(jobs.size) { outcome() }.associateBy { it.id }
        assertTrue(cancelled.none { ended.getValue(it.id).success })
        assertTrue(kept.all { ended.getValue(it.id).success })
        assertTrue(cancelled.none { File(it.destination).exists() })
    }
    @Test fun duplicateSubmitKeepsOriginalAndActiveListsIt() {
        server.enqueue(MockResponse().setBody("x".repeat(4096)).throttleBody(1024, 100, TimeUnit.MILLISECONDS))
        val job = job(4096)
        val duplicate = job.copy(destination = File(folder, "ignored").absolutePath)
        controller.submit(listOf(job, duplicate))
        assertEquals(listOf(job.id), controller.active())
        assertTrue(outcome().success)
        assertEquals(1, server.requestCount)
        assertEquals(4096L, File(job.destination).length())
        assertFalse(File(duplicate.destination).exists())
        assertNull(outcomes.poll(200, TimeUnit.MILLISECONDS))
    }
    @Test fun cancelledBlobCanBeSubmittedAgainWithoutAnOldOutcome() {
        server.enqueue(MockResponse().setBody("x".repeat(8192)).throttleBody(1024, 100, TimeUnit.MILLISECONDS))
        val job = job(8192)
        controller.submit(listOf(job))
        waitFor { File(job.destination).length() > 0 }
        controller.cancel(listOf(job.id))
        assertFalse(outcome().success)
        controller.close()
        controller = DownloadController(context)
        controller.attach { outcomes.add(it); true }
        server.enqueue(MockResponse().setBody("music"))
        controller.submit(listOf(job.copy(size = 5)))
        assertEquals(Outcome(job.id, true, ""), outcome())
        assertEquals("music", File(job.destination).readText())
        assertNull(outcomes.poll(200, TimeUnit.MILLISECONDS))
    }
    @Test fun cancellingBeforeTheWorkerStartsLeavesNoFile() {
        server.enqueue(MockResponse().setBody("music").setBodyDelay(500, TimeUnit.MILLISECONDS))
        val job = job(5)
        controller.submit(listOf(job))
        controller.cancel(listOf(job.id))
        assertFalse(outcomes.poll()!!.success)
        assertFalse(File(job.destination).exists())
        Thread.sleep(200)
        assertFalse(File(job.destination).exists())
        assertNull(outcomes.poll())
    }
    @Test fun cancelledQueuedIoCannotTouchTheNextAttemptsFile() {
        val occupied = CountDownLatch(3)
        val release = CountDownLatch(1)
        repeat(3) { DownloadIo.executor.execute { occupied.countDown(); release.await() } }
        assertTrue(occupied.await(5, TimeUnit.SECONDS))
        val job = job(5)
        try {
            controller.submit(listOf(job))
            waitFor { (DownloadIo.executor as ThreadPoolExecutor).queue.isNotEmpty() }
            controller.cancel(listOf(job.id))
            assertFalse(outcomes.poll()!!.success)
            assertFalse(File(job.destination).exists())
            server.enqueue(MockResponse().setBody("music"))
            controller.submit(listOf(job))
        } finally {
            release.countDown()
        }
        assertEquals(Outcome(job.id, true, ""), outcome())
        assertEquals("music", File(job.destination).readText())
        assertEquals(1, server.requestCount)
        assertNull(outcomes.poll(200, TimeUnit.MILLISECONDS))
    }
    @Test fun submitIsRecordedBeforeReturning() {
        server.enqueue(MockResponse().setBody("x".repeat(4096)).throttleBody(1024, 100, TimeUnit.MILLISECONDS))
        val job = job(4096)
        val failures = controller.submit(listOf(job))
        assertTrue(failures.isEmpty())
        // No waiting: WorkManager already holds the job when submit returns.
        assertTrue(WorkManager.getInstance(context).getWorkInfosByTag(DownloadWorker.BLOB_TAG + job.id).get().isNotEmpty())
        assertEquals(listOf(job.id), controller.active())
        assertTrue(outcome().success)
    }
    @Test fun brokenWorkCannotBlockActiveReportingOrCancellingOthers() {
        // A work carrying our tag but no blob/path tags, as a corrupt or
        // legacy database row would: active() must fail (unknown), while
        // submit/cancel of well-formed jobs still work.
        val work = WorkManager.getInstance(context)
        server.enqueue(MockResponse().setBody("x".repeat(4096)).throttleBody(1024, 100, TimeUnit.MILLISECONDS))
        val broken = androidx.work.OneTimeWorkRequestBuilder<DownloadWorker>()
            .setInputData(androidx.work.workDataOf(DownloadWorker.URL to server.url("/t/token/blob").toString(),
                DownloadWorker.DESTINATION to File(folder, "broken.bin").absolutePath, DownloadWorker.SIZE to 4096L))
            .addTag(DownloadWorker.TAG).build()
        work.enqueue(broken).result.get()
        waitFor { work.getWorkInfoById(broken.id).get()?.state == WorkInfo.State.RUNNING }
        try {
            assertThrows(Exception::class.java) { controller.active() }
            server.enqueue(MockResponse().setBody("x".repeat(4096)).throttleBody(1024, 100, TimeUnit.MILLISECONDS))
            val job = job(4096)
            assertTrue(controller.submit(listOf(job)).isEmpty())
            waitFor { File(job.destination).length() > 0 }
            controller.cancel(listOf(job.id))
            assertFalse(outcomes.poll()!!.success)
            assertFalse(File(job.destination).exists())
        } finally {
            // The broken row is never acknowledged, so prune it directly or
            // it would poison every later test in this process.
            work.cancelWorkById(broken.id).result.get()
            // Once the progress journal saw it end: a pruned work is never seen.
            waitFor { DownloadNotifications.get(context).snapshot().running == 0 }
            work.pruneWork().result.get()
        }
    }
    @Test fun plainHttpIsRejected() {
        val job = job(5).copy(url = "http://127.0.0.1:1234/t/token/blob")
        controller.submit(listOf(job))
        assertFalse(outcome().success)
        assertFalse(File(job.destination).exists())
        assertEquals(0, server.requestCount)
    }
    @Test fun failureSurvivesHostRestart() {
        server.enqueue(MockResponse().setBody("music").setBodyDelay(500, TimeUnit.MILLISECONDS))
        val job = job(2)
        controller.submit(listOf(job))
        controller.close()
        val work = WorkManager.getInstance(context)
        waitFor { work.getWorkInfosByTag(DownloadWorker.BLOB_TAG + job.id).get().any { it.state == WorkInfo.State.FAILED } }
        controller = DownloadController(context)
        controller.attach { outcomes.add(it); true }
        val ended = outcome()
        assertEquals(job.id, ended.id)
        assertFalse(ended.success)
        assertFalse(File(job.destination).exists())
        assertEquals(1, server.requestCount)
    }
    @Test fun silentDownloadsShowNoNotificationOrProgress() {
        val size = 32 * 1024L
        server.enqueue(MockResponse().setBody("x".repeat(size.toInt()))
            .throttleBody(4096, 50, TimeUnit.MILLISECONDS))
        val cover = job(size).copy(silent = true)
        val notifications = DownloadNotifications.get(context)
        val beforeTotal = notifications.snapshot().total
        assertTrue(controller.submit(listOf(cover)).isEmpty())
        val manager = context.getSystemService(android.content.Context.NOTIFICATION_SERVICE)
            as android.app.NotificationManager
        assertTrue(manager.activeNotifications.none { it.id == DownloadNotifications.ID })
        assertEquals(Outcome(cover.id, true, ""), outcome())
        assertEquals(beforeTotal, notifications.snapshot().total)
        assertTrue(manager.activeNotifications.none { it.id == DownloadNotifications.ID })
    }
    @Test fun outcomeSurvivesHostRestartAndIsNotDeliveredTwice() {
        server.enqueue(MockResponse().setBody("music").setBodyDelay(500, TimeUnit.MILLISECONDS))
        val job = job(5)
        controller.submit(listOf(job))
        controller.close()
        val work = WorkManager.getInstance(context)
        waitFor { work.getWorkInfosByTag(DownloadWorker.BLOB_TAG + job.id).get().any { it.state == WorkInfo.State.SUCCEEDED } }
        controller = DownloadController(context)
        controller.attach { outcomes.add(it); true }
        assertEquals(Outcome(job.id, true, ""), outcome())
        controller.close()
        controller = DownloadController(context)
        controller.attach { outcomes.add(it); true }
        assertTrue(controller.active().isEmpty())
        assertNull(outcomes.poll(500, TimeUnit.MILLISECONDS))
    }
}
