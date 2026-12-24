package pt.davidpires.caviar.ui.common

import java.math.BigDecimal
import java.text.DecimalFormat
import java.text.NumberFormat
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Currency
import java.util.Locale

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

    /** A calendar day (`YYYY-MM-DD`), which has no time zone. */
    fun date(iso: String): String = runCatching {
        LocalDate.parse(iso).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))
    }.getOrDefault(iso)

    /** Exact: the cents never become a floating-point number. */
    fun cents(cents: Long, currency: String, locale: Locale = Locale.getDefault()): String {
        val format = NumberFormat.getCurrencyInstance(locale) as DecimalFormat
        val known = runCatching { Currency.getInstance(currency) }.getOrNull()
        if (known != null) format.currency = known
        // The server counts hundredths in every currency.
        format.minimumFractionDigits = 2
        format.maximumFractionDigits = 2
        val text = format.format(BigDecimal.valueOf(cents, 2))
        return if (known != null) text else "${format.apply { applyPattern("#,##0.00") }.format(BigDecimal.valueOf(cents, 2))} $currency"
    }

    /** Cents of an amount typed by a person, or `null` if it is not one. Both `.` and `,` are decimal marks. */
    fun parseCents(text: String): Long? {
        val normal = text.trim().replace(',', '.')
        if (!Regex("""\d{1,12}([.]\d{0,2})?""").matches(normal)) return null
        return BigDecimal(normal.removeSuffix(".")).movePointRight(2).longValueExact()
    }

    fun duration(ms: Long): String = when {
        ms < 1000 -> "$ms ms"
        ms < 60_000 -> "%.1f s".format(ms / 1000.0)
        else -> "${ms / 60_000} min ${ms / 1000 % 60} s"
    }

    fun fileSize(bytes: Long): String = when {
        bytes < 1000 -> "$bytes B"
        bytes < 1_000_000 -> "${bytes / 1000} kB"
        else -> "%.1f MB".format(bytes / 1_000_000.0)
    }
}
