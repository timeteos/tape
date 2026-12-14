package expo.modules.tapeplayer

/** Edits keep retained occurrences in the playlist, including the current one. */
sealed class WindowEdit {
    data class Remove(val index: Int) : WindowEdit()
    data class Insert(val index: Int) : WindowEdit()
    data class Move(val from: Int, val to: Int) : WindowEdit()
}

fun windowEdits(before: List<String>, after: List<String>): List<WindowEdit> {
    require(before.distinct().size == before.size && after.distinct().size == after.size)
    val working = before.toMutableList()
    val edits = mutableListOf<WindowEdit>()
    for (index in working.indices.reversed()) {
        if (working[index] !in after) {
            edits += WindowEdit.Remove(index)
            working.removeAt(index)
        }
    }
    after.forEachIndexed { index, id ->
        val old = working.indexOf(id)
        if (old < 0) {
            edits += WindowEdit.Insert(index)
            working.add(index, id)
        } else if (old != index) {
            edits += WindowEdit.Move(old, index)
            working.add(index, working.removeAt(old))
        }
    }
    return edits
}

/** Immutable snapshot: readers need neither the application looper nor a lock. */
data class PositionSnapshot(
    val position: Long = 0,
    val at: Long = 0,
    val playing: Boolean = false,
    val duration: Long = Long.MAX_VALUE,
) {
    fun positionAt(now: Long): Long =
        (position + if (playing) (now - at).coerceAtLeast(0) else 0).coerceIn(0, duration)
}
