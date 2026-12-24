package pt.davidpires.caviar.ui.events

import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.stateIn
import pt.davidpires.caviar.data.CachedEvent
import pt.davidpires.caviar.data.EventsRepository
import pt.davidpires.caviar.data.api.dto.EventTicketDto
import pt.davidpires.caviar.data.api.dto.TicketEventDto
import pt.davidpires.caviar.ui.common.ActionViewModel
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.common.matchesSearch
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget

enum class EventFilter { Upcoming, All }

val EVENT_CATEGORIES = listOf("concert", "festival", "cinema", "theater", "sports", "travel", "conference", "other")

/** Upcoming events start with the next one, all events with the latest. `category` `null`: any. */
fun List<CachedEvent>.filtered(filter: EventFilter, category: String?, query: String): List<CachedEvent> {
    val found = filter { (event) ->
        (filter == EventFilter.All || event.status == "upcoming") &&
            (category == null || event.category == category) &&
            matchesSearch(query, event.title, event.location)
    }
    val byStart = compareBy<CachedEvent>({ it.event.eventDate }, { it.event.startTime.orEmpty() })
    return found.sortedWith(if (filter == EventFilter.Upcoming) byStart else byStart.reversed())
}

/** "Jul 1, 2026, 21:00 – 23:00", "Jul 1, 2026 – Jul 5, 2026". Times are those at the venue. */
fun TicketEventDto.whenText(): String {
    fun text(date: String, time: String?) = listOfNotNull(Formatters.date(date), time).joinToString(", ")
    val lastDay = endDate?.takeIf { it != eventDate }
    val end = if (lastDay != null) text(lastDay, endTime) else endTime
    return listOfNotNull(text(eventDate, startTime), end).joinToString(" – ")
}

class EventsViewModel(
    private val repository: EventsRepository,
    private val links: DeepLinkBus,
    messages: Messages,
) : ActionViewModel(messages) {
    /** `null` until read from the offline copy. */
    val events: StateFlow<List<CachedEvent>?> =
        repository.events.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), null)

    override suspend fun load() = repository.refreshEvents()

    fun markAttended(id: String) = act("Marked as attended") { repository.markAttended(id) }

    fun openTicket(ticket: EventTicketDto) = openFile { repository.ticketFile(ticket) }

    fun openInvoice(id: String) = links.open(DeepLinkTarget.Invoice(id))
}
