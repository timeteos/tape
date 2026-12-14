package expo.modules.tapedownloader

import android.content.Context
import uniffi.tapedownloader.DownloaderHost
import uniffi.tapedownloader.DownloadFailureKind
import uniffi.tapedownloader.DownloadJob as NativeJob
import uniffi.tapedownloader.DownloadOutcome
import uniffi.tapedownloader.installDownloaderHost
import uniffi.tapedownloader.downloaderEvent
import uniffi.tapedownloader.downloaderProgress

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
        controller.attachBlocking(
            { outcome -> downloaderEvent(token, native(outcome)) },
            { blob, bytes -> downloaderProgress(token, blob, bytes.toULong()) })
    }
    override fun submit(token: Long, jobs: List<NativeJob>): List<DownloadOutcome> =
        controller.submit(jobs.map { DownloadJob(it.id, it.url, it.destination, it.size.toLong(), it.silent) })
            .map(::native)
    override fun cancel(token: Long, ids: List<String>) { controller.cancel(ids) }
    override fun active(token: Long): List<String>? = controller.active()
    override fun detach(token: Long) { if (attachedToken == token) controller.detach() }

    private fun native(outcome: Outcome) = DownloadOutcome(outcome.id, outcome.success, outcome.reason,
        when (outcome.kind) {
            FailureKind.LOCAL -> DownloadFailureKind.LOCAL
            FailureKind.NO_SPACE -> DownloadFailureKind.NO_SPACE
            FailureKind.CANCELLED -> DownloadFailureKind.CANCELLED
            else -> DownloadFailureKind.PEER
        })
}
