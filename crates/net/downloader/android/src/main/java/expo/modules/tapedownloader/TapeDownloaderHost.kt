package expo.modules.tapedownloader

import android.content.Context
import uniffi.tapedownloader.DownloaderHost
import uniffi.tapedownloader.DownloadJob as NativeJob
import uniffi.tapedownloader.DownloadOutcome
import uniffi.tapedownloader.installDownloaderHost
import uniffi.tapedownloader.downloaderEvent

/** The control thread retains ordering and acknowledges only delivered outcomes. */
object TapeDownloaderHost : DownloaderHost {
    private lateinit var controller: DownloadController
    @Volatile private var attachedToken = 0L

    @Synchronized
    fun install(context: Context) {
        if (!::controller.isInitialized) controller = DownloadController(context.applicationContext)
        installDownloaderHost(this)
    }
    override fun attach(token: Long) {
        attachedToken = token
        controller.attachBlocking { outcome ->
            downloaderEvent(token, DownloadOutcome(outcome.id, outcome.success, outcome.reason))
        }
    }
    override fun submit(token: Long, jobs: List<NativeJob>): List<DownloadOutcome> =
        controller.submit(jobs.map { DownloadJob(it.id, it.url, it.destination, it.size.toLong()) })
            .map { DownloadOutcome(it.id, it.success, it.reason) }
    override fun cancel(token: Long, ids: List<String>) { controller.cancel(ids) }
    override fun active(token: Long): List<String>? = controller.active()
    override fun detach(token: Long) { if (attachedToken == token) controller.detach() }
}
