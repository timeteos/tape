package expo.modules.tapedownloader

import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.Locale

class ProgressTextTest {
    @Test fun sizesUseDecimalUnits() {
        assertEquals("0 B", readableSize(0, Locale.ROOT))
        assertEquals("999 B", readableSize(999, Locale.ROOT))
        assertEquals("1.0 kB", readableSize(1000, Locale.ROOT))
        assertEquals("24.3 MB", readableSize(24_264_882, Locale.ROOT))
        assertEquals("1.0 MB", readableSize(999_999, Locale.ROOT))
        assertEquals("2.5 GB", readableSize(2_500_000_000, Locale.ROOT))
    }

    @Test fun sizesFollowTheLocale() {
        assertEquals("24,3 MB", readableSize(24_264_882, Locale.FRANCE))
    }

    @Test fun percentNeverLeavesTheBar() {
        assertEquals(0, percentDone(0, 80))
        assertEquals(15, percentDone(12, 80))
        assertEquals(100, percentDone(80, 80))
        assertEquals(100, percentDone(81, 80))
        assertEquals(0, percentDone(0, 0))
    }

    @Test fun textShowsBothSizesAndThePercent() {
        assertEquals("12.0 MB / 80.0 MB · 15%", progressText(12_000_000, 80_000_000, Locale.ROOT))
    }
}
