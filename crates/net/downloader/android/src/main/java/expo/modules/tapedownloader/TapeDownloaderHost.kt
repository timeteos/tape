package expo.modules.tapedownloader

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

/** JNI protocol, mirrored by crates/net/downloader/src/android.rs:
 * operations ATTACH=0, SUBMIT=1, CANCEL=2, ACTIVE=3, DETACH=4;
 * events FINISHED=0, FAILED=1. Jobs and ids cross as JSON; ids include blake3:.
 * SUBMIT replies with the jobs WorkManager did not record ([{"id","reason"}]);
 * ACTIVE fails the call when the running set is unknown. Callbacks only
 * enqueue Rust events. They never call the transfer engine. */
object TapeDownloaderHost {
    private const val ATTACH = 0
    private const val SUBMIT = 1
    private const val CANCEL = 2
    private const val ACTIVE = 3
    private const val DETACH = 4
    private const val FINISHED = 0
    private const val FAILED = 1
    private lateinit var controller: DownloadController
    @Volatile private var attachedToken = 0L

    @Synchronized
    fun install(context: Context) {
        if (!::controller.isInitialized) controller = DownloadController(context.applicationContext)
        nativeInstall()
    }

    fun dispatch(token: Long, operation: Int, data: String): String {
        when (operation) {
            ATTACH -> {
                attachedToken = token
                controller.attachBlocking { outcome ->
                    nativeEvent(token, if (outcome.success) FINISHED else FAILED, outcome.id, outcome.reason)
                }
            }
            SUBMIT -> {
                val array = JSONArray(data)
                val failures = controller.submit((0 until array.length()).map { index ->
                    val job = array.getJSONObject(index)
                    DownloadJob(job.getString("id"), job.getString("url"), job.getString("destination"), job.getLong("size"))
                })
                return JSONArray(failures.map { failure ->
                    JSONObject().put("id", failure.id).put("reason", failure.reason)
                }).toString()
            }
            CANCEL -> controller.cancel(ids(data))
            ACTIVE -> return JSONArray(controller.active()).toString()
            DETACH -> if (attachedToken == token) controller.detach()
            else -> error("unknown downloader operation $operation")
        }
        return ""
    }

    private fun ids(data: String): List<String> {
        val array = JSONArray(data)
        return (0 until array.length()).map { array.getString(it) }
    }
    private external fun nativeInstall()
    private external fun nativeEvent(token: Long, kind: Int, id: String, reason: String): Boolean
}
