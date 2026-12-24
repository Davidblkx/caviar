package pt.davidpires.caviar

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import pt.davidpires.caviar.data.CachedEvent
import pt.davidpires.caviar.data.api.dto.EventTicketDto
import pt.davidpires.caviar.data.api.dto.TicketEventDto
import pt.davidpires.caviar.ui.events.EventFilter
import pt.davidpires.caviar.ui.events.filtered
import pt.davidpires.caviar.ui.events.whenText

class EventsViewModelTest {
    private fun event(id: String, date: String, status: String = "upcoming", category: String = "concert") =
        TicketEventDto(id = id, title = "Event $id", category = category, status = status, eventDate = date, location = "Lisbon")

    private fun ticket(id: String, kind: String) = EventTicketDto(id = id, eventId = "1", kind = kind, fileId = "f$id")

    private val events = listOf(
        event("late", "2026-09-01"),
        event("soon", "2026-07-01", category = "travel"),
        event("past", "2026-01-01", status = "attended"),
        event("off", "2026-08-01", status = "cancelled"),
    ).map { CachedEvent(it, emptyMap()) }

    @Test
    fun `filters and sorts events`() {
        fun ids(filter: EventFilter, category: String? = null, query: String = "") =
            events.filtered(filter, category, query).map { it.event.id }
        assertEquals("the next one first", listOf("soon", "late"), ids(EventFilter.Upcoming))
        assertEquals("the latest first", listOf("late", "off", "soon", "past"), ids(EventFilter.All))
        assertEquals(listOf("soon"), ids(EventFilter.Upcoming, "travel"))
        assertEquals(listOf("past"), ids(EventFilter.All, "concert", "PAST"))
        assertEquals(4, ids(EventFilter.All, query = "lisbon").size)
        assertTrue(ids(EventFilter.All, "sports").isEmpty())
    }

    @Test
    fun `is ready offline once every file is here`() {
        val event = event("1", "2026-07-01").copy(tickets = listOf(ticket("a", "file"), ticket("b", "file"), ticket("c", "qr")))
        val file = File("x")
        assertFalse(CachedEvent(event, mapOf("a" to file)).offlineReady)
        assertTrue(CachedEvent(event, mapOf("a" to file, "b" to file)).offlineReady)
        assertFalse("no files", CachedEvent(event.copy(tickets = listOf(ticket("c", "qr"))), emptyMap()).offlineReady)
    }

    @Test
    fun `describes when it is`() {
        val event = event("1", "2026-07-01").copy(startTime = "21:00")
        val start = event.whenText()
        assertTrue(start, start.endsWith(", 21:00"))
        assertEquals("$start – 23:00", event.copy(endTime = "23:00", endDate = "2026-07-01").whenText())
        assertEquals(3, event.copy(endDate = "2026-07-05").whenText().split("2026").size)
    }
}
