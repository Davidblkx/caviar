package pt.davidpires.caviar.ui.common

import java.time.Duration
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/** Text for dates, times and amounts. Unreadable input is shown as it is. */
object Formatters {
    private fun instant(iso: String): Instant? = runCatching { OffsetDateTime.parse(iso).toInstant() }.getOrNull()

    fun dateTime(iso: String, zone: ZoneId = ZoneId.systemDefault()): String =
        instant(iso)?.atZone(zone)
            ?.format(DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)) ?: iso

    /** "5 min ago"; the date once it is over a week old. */
    fun relativeTime(iso: String, now: Instant = Instant.now(), zone: ZoneId = ZoneId.systemDefault()): String {
        val then = instant(iso) ?: return iso
        val age = Duration.between(then, now)
        return when {
            // Also when this device's clock is a little behind the server's.
            age < Duration.ofMinutes(1) -> "just now"
            age < Duration.ofHours(1) -> "${age.toMinutes()} min ago"
            age < Duration.ofDays(1) -> "${age.toHours()} h ago"
            age < Duration.ofDays(7) -> "${age.toDays()} d ago"
            else -> then.atZone(zone).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))
        }
    }

    fun fileSize(bytes: Long): String = when {
        bytes < 1000 -> "$bytes B"
        bytes < 1_000_000 -> "${bytes / 1000} kB"
        else -> "%.1f MB".format(bytes / 1_000_000.0)
    }
}
