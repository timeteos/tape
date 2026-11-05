package expo.modules.tapedownloader

import java.util.Locale

/** Percent done, for the notification's progress bar (0 when the size is unknown or 0). */
internal fun percentDone(bytes: Long, size: Long): Int =
    if (size > 0) (bytes.coerceIn(0, size) * 100 / size).toInt() else 0

/** The notification's text, such as "12.3 MB / 80.1 MB · 15%". */
internal fun progressText(bytes: Long, size: Long, locale: Locale = Locale.getDefault()): String =
    "${readableSize(bytes, locale)} / ${readableSize(size, locale)} · ${percentDone(bytes, size)}%"

/** Decimal units (1 kB = 1000 B), as Android shows file sizes. */
internal fun readableSize(bytes: Long, locale: Locale): String {
    val units = listOf("kB", "MB", "GB", "TB")
    if (bytes < 1000) return "$bytes B"
    var value = bytes / 1000.0
    var unit = 0
    while (value >= 999.95 && unit < units.lastIndex) {
        value /= 1000
        unit++
    }
    return String.format(locale, "%.1f %s", value, units[unit])
}
