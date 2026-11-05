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
    private fun job(size: Long, name: String = UUID.randomUUID().toString()) = DownloadJob(
        "blake3:${name.replace("-", "").repeat(2)}", server.url("/t/token/blob").toString(), File(folder, name).absolutePath, size)
    private fun outcome(): Outcome = requireNotNull(outcomes.poll(30, TimeUnit.SECONDS)) { "no download outcome" }
    private fun waitFor(condition: () -> Boolean) {
        val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(20)
        while (!condition()) {
            check(System.nanoTime() < until) { "condition timed out" }
            Thread.sleep(20)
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
        assertTrue(WorkManager.getInstance(context).getWorkInfosForUniqueWork(job.id).get().isNotEmpty())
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
        waitFor { work.getWorkInfosForUniqueWork(job.id).get().any { it.state == WorkInfo.State.FAILED } }
        controller = DownloadController(context)
        controller.attach { outcomes.add(it); true }
        val ended = outcome()
        assertEquals(job.id, ended.id)
        assertFalse(ended.success)
        assertFalse(File(job.destination).exists())
        assertEquals(1, server.requestCount)
    }
    @Test fun outcomeSurvivesHostRestartAndIsNotDeliveredTwice() {
        server.enqueue(MockResponse().setBody("music").setBodyDelay(500, TimeUnit.MILLISECONDS))
        val job = job(5)
        controller.submit(listOf(job))
        controller.close()
        val work = WorkManager.getInstance(context)
        waitFor { work.getWorkInfosForUniqueWork(job.id).get().any { it.state == WorkInfo.State.SUCCEEDED } }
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
