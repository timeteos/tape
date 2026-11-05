package expo.modules.tapeplayer

import org.junit.Assert.*
import org.junit.Test

class WindowEditsTest {
    private fun apply(before: List<String>, after: List<String>) {
        val work = before.toMutableList()
        for (edit in windowEdits(before, after)) {
            when (edit) {
                is WindowEdit.Remove -> {
                    assertFalse("retained occurrence removed", work[edit.index] in after)
                    work.removeAt(edit.index)
                }
                is WindowEdit.Insert -> work.add(edit.index, after[edit.index])
                is WindowEdit.Move -> work.add(edit.to, work.removeAt(edit.from))
            }
        }
        assertEquals(after, work)
    }
    @Test fun unchangedHasNoEdits() { assertTrue(windowEdits(listOf("1", "2"), listOf("1", "2")).isEmpty()) }
    @Test fun refillRetainsCurrent() { apply(listOf("1", "2", "3"), listOf("2", "4", "3", "5")) }
    @Test fun reorderAndRemove() { apply(listOf("1", "2", "3", "4"), listOf("4", "2", "5")) }
    @Test fun emptyWindows() { apply(emptyList(), listOf("1")); apply(listOf("1"), emptyList()) }
    @Test fun repeatedTracksHaveDistinctOccurrences() { apply(listOf("1", "2", "3"), listOf("2", "3", "4")) }
    @Test fun allSmallWindows() {
        fun permutations(values: List<String>): List<List<String>> =
            if (values.isEmpty()) listOf(emptyList()) else values.flatMap { head -> permutations(values - head).map { listOf(head) + it } }
        val windows = (0 until 16).flatMap { mask -> permutations((0..3).filter { mask and (1 shl it) != 0 }.map { it.toString() }) }
        windows.forEach { before -> windows.forEach { after -> apply(before, after) } }
    }
    @Test fun positionExtrapolatesOnlyWhilePlaying() {
        assertEquals(170L, PositionSnapshot(100, 1000, true, 200).positionAt(1070))
        assertEquals(100L, PositionSnapshot(100, 1000, false, 200).positionAt(1070))
    }
    @Test fun positionClampsAtDurationAndIgnoresEarlierClock() {
        assertEquals(200L, PositionSnapshot(100, 1000, true, 200).positionAt(5000))
        assertEquals(100L, PositionSnapshot(100, 1000, true, 200).positionAt(900))
    }
}
