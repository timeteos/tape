package expo.modules.tapedownloader

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException

class ExactCopyTest {
    @Test fun exactSizeAndProgress() {
        val output = ByteArrayOutputStream()
        val progress = mutableListOf<Long>()
        copyExact(ByteArrayInputStream(byteArrayOf(1, 2, 3)), output, 3, { false }, progress::add)
        assertArrayEquals(byteArrayOf(1, 2, 3), output.toByteArray())
        assertEquals(listOf(3L), progress)
    }
    @Test fun oversizedChunkIsNeverWritten() {
        val output = ByteArrayOutputStream()
        assertThrows(IOException::class.java) {
            copyExact(ByteArrayInputStream(ByteArray(20)), output, 19, { false }, {})
        }
        assertEquals(0, output.size())
    }
    @Test fun shortFileFails() {
        assertThrows(IOException::class.java) {
            copyExact(ByteArrayInputStream(ByteArray(2)), ByteArrayOutputStream(), 3, { false }, {})
        }
    }
    @Test fun cancellationBeforeReading() {
        val output = ByteArrayOutputStream()
        assertThrows(IOException::class.java) {
            copyExact(ByteArrayInputStream(ByteArray(2)), output, 2, { true }, {})
        }
        assertEquals(0, output.size())
    }
    @Test fun emptyFile() {
        copyExact(ByteArrayInputStream(byteArrayOf()), ByteArrayOutputStream(), 0, { false }, {})
    }
}
