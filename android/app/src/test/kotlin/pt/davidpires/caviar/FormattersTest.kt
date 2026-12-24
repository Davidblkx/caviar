package pt.davidpires.caviar

import java.time.Instant
import java.time.ZoneOffset
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import pt.davidpires.caviar.ui.common.Formatters

class FormattersTest {
    private fun us(cents: Long, currency: String) = Formatters.cents(cents, currency, Locale.US)

    @Test
    fun `formats money`() {
        assertEquals("€12.50", us(1250, "EUR"))
        assertEquals("$0.00", us(0, "USD"))
        assertEquals("-$45.00", us(-4500, "USD"))
        assertEquals("£1,234,567.89", us(123456789, "GBP"))
        assertEquals("-€0.05", us(-5, "EUR"))
        assertEquals("no rounding", "€90,071,992,547,409.93", us(9007199254740993, "EUR"))
        assertEquals("12.50 ???", us(1250, "???"))
        assertEquals("12,50 €", Formatters.cents(1250, "EUR", Locale.GERMANY).replace('\u00a0', ' '))
    }

    @Test
    fun `reads typed amounts`() {
        assertEquals(1250L, Formatters.parseCents(" 12,5 "))
        assertEquals(1250L, Formatters.parseCents("12.50"))
        assertEquals(1200L, Formatters.parseCents("12."))
        assertEquals(29L, Formatters.parseCents("0.29"))
        for (bad in listOf("", "-1", "1.234", "1,234.50", "1e3", "abc", ".")) assertNull(bad, Formatters.parseCents(bad))
    }

    @Test
    fun `describes how long ago`() {
        val now = Instant.parse("2026-07-10T12:00:00Z")
        fun ago(iso: String) = Formatters.relativeTime(iso, now, ZoneOffset.UTC)
        assertEquals("just now", ago("2026-07-10T11:59:30Z"))
        assertEquals("the clocks differ", "just now", ago("2026-07-10T12:00:20Z"))
        assertEquals("5 min ago", ago("2026-07-10T11:55:00Z"))
        assertEquals("2 h ago", ago("2026-07-10T11:00:00+01:00"))
        assertEquals("3 d ago", ago("2026-07-07T11:00:00Z"))
        assertEquals("soon", ago("soon"))
        assertEquals("not a date", Formatters.date("not a date"))
    }
}
