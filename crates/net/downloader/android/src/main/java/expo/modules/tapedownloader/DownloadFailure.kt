package expo.modules.tapedownloader

import android.system.ErrnoException
import android.system.OsConstants
import java.io.FilterOutputStream
import java.io.IOException
import java.io.OutputStream

/** Whose side a download failed on, as Rust's `DownloadFailureKind` (ADR 0005):
 * only a peer failure makes Rust ask another device. */
internal object FailureKind {
    const val PEER = "peer"
    const val LOCAL = "local"
    const val NO_SPACE = "nospace"
    const val CANCELLED = "cancelled"
}

/** Creating or writing the destination failed: this device's side. */
internal class LocalFileException(cause: IOException) : IOException(cause.message, cause)

/** Runs file IO, marking its failures as this device's. */
internal inline fun <T> onDevice(body: () -> T): T = try {
    body()
} catch (error: IOException) {
    throw (error as? LocalFileException ?: LocalFileException(error))
}

/** The destination file, its write failures marked as this device's. */
internal class DeviceOutput(out: OutputStream) : FilterOutputStream(out) {
    override fun write(b: Int) = onDevice { out.write(b) }
    override fun write(b: ByteArray, off: Int, len: Int) = onDevice { out.write(b, off, len) }
    override fun flush() = onDevice { out.flush() }
    override fun close() = onDevice { out.close() }
}

/** Everything that is not the file's IO or a cancellation is the peer's:
 * network, TLS, HTTP status, wrong size. */
internal fun failureKind(error: Throwable, stopped: Boolean): String = when {
    stopped || error.message == "cancelled" -> FailureKind.CANCELLED
    error is LocalFileException -> if (isNoSpace(error)) FailureKind.NO_SPACE else FailureKind.LOCAL
    else -> FailureKind.PEER
}

/** ENOSPC or EDQUOT, by errno when Android gives it, else by its message. */
internal fun isNoSpace(error: Throwable): Boolean = generateSequence(error) { it.cause }.any {
    (it is ErrnoException && (it.errno == OsConstants.ENOSPC || it.errno == OsConstants.EDQUOT)) ||
        it.message?.let { message ->
            listOf("ENOSPC", "No space left", "EDQUOT", "quota exceeded")
                .any { sign -> message.contains(sign, ignoreCase = true) }
        } == true
}
