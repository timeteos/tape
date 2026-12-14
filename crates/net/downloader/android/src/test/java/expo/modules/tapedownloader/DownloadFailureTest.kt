package expo.modules.tapedownloader

import java.io.IOException
import java.io.OutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class DownloadFailureTest {
    private class Full : OutputStream() {
        override fun write(b: Int) {
            throw IOException("write failed: ENOSPC (No space left on device)")
        }
    }

    @Test fun fileWriteFailuresAreThisDevicesAndAFullDiskIsToldApart() {
        val error = assertThrows(LocalFileException::class.java) {
            DeviceOutput(Full()).write(ByteArray(4), 0, 4)
        }
        assertEquals(FailureKind.NO_SPACE, failureKind(error, stopped = false))
        val quota = LocalFileException(IOException("write failed: EDQUOT (Disk quota exceeded)"))
        assertEquals(FailureKind.NO_SPACE, failureKind(quota, stopped = false))
        val denied = LocalFileException(IOException("EACCES (Permission denied)"))
        assertEquals(FailureKind.LOCAL, failureKind(denied, stopped = false))
    }

    @Test fun networkFailuresAreThePeersAndStopsAreCancellations() {
        assertEquals(FailureKind.PEER, failureKind(IOException("unexpected end of stream"), stopped = false))
        assertEquals(FailureKind.PEER, failureKind(IllegalStateException("HTTP 404"), stopped = false))
        assertEquals(FailureKind.CANCELLED, failureKind(IOException("cancelled"), stopped = false))
        assertEquals(FailureKind.CANCELLED, failureKind(IOException("socket closed"), stopped = true))
    }

    @Test fun aLocalFailureIsNotWrappedTwice() {
        val inner = LocalFileException(IOException("disk"))
        val error = assertThrows(LocalFileException::class.java) { onDevice<Unit> { throw inner } }
        assertEquals(inner, error)
    }
}
