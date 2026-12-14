package expo.modules.tapedownloader

import java.io.InputStream
import java.io.OutputStream
import java.io.IOException

/** Never writes a byte beyond the ticket's expected size. */
internal fun copyExact(input: InputStream, output: OutputStream, size: Long,
                       stopped: () -> Boolean, progress: (Long) -> Unit) {
    require(size >= 0)
    val buffer = ByteArray(64 * 1024)
    var received = 0L
    while (true) {
        if (stopped()) throw IOException("cancelled")
        val count = input.read(buffer)
        if (count == -1) break
        if (count.toLong() > size - received) throw IOException("file exceeds expected size")
        output.write(buffer, 0, count)
        received += count
        progress(received)
    }
    if (received != size) throw IOException("file shorter than expected size")
}
