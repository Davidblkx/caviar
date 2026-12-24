package pt.davidpires.caviar.ui.events

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.outlined.OfflinePin
import androidx.compose.material.icons.outlined.Place
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.koin.androidx.compose.koinViewModel
import pt.davidpires.caviar.data.CachedEvent
import pt.davidpires.caviar.data.api.dto.EventTicketDto
import pt.davidpires.caviar.ui.adaptive.CaviarListDetailScaffold
import pt.davidpires.caviar.ui.common.ChoiceChips
import pt.davidpires.caviar.ui.common.DetailColumn
import pt.davidpires.caviar.ui.common.FileViewer
import pt.davidpires.caviar.ui.common.GateHint
import pt.davidpires.caviar.ui.common.LabeledValue
import pt.davidpires.caviar.ui.common.ListPane
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.common.QrCodeCard
import pt.davidpires.caviar.ui.common.SearchInput
import pt.davidpires.caviar.ui.common.SecondaryText
import pt.davidpires.caviar.ui.common.SelectableRow
import pt.davidpires.caviar.ui.common.StatusChip
import pt.davidpires.caviar.ui.common.StatusPill
import pt.davidpires.caviar.ui.common.openWebPage
import pt.davidpires.caviar.ui.common.statusLabel
import pt.davidpires.caviar.ui.theme.LocalStatusColors

@Composable
fun EventsScreen(selected: String?, onSelect: (String?) -> Unit, viewModel: EventsViewModel = koinViewModel()) {
    val events by viewModel.events.collectAsStateWithLifecycle()
    val refreshing by viewModel.refreshing.collectAsStateWithLifecycle()
    val file by viewModel.openFile.collectAsStateWithLifecycle()
    var filter by rememberSaveable { mutableStateOf(EventFilter.Upcoming) }
    var category by rememberSaveable { mutableStateOf<String?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    val item = events?.find { it.event.id == selected }
    LaunchedEffect(selected, item == null) {
        // Opened from a link while the list was filtered.
        if (item != null && listOf(item).filtered(filter, category, query).isEmpty()) {
            filter = EventFilter.All
            category = null
            query = ""
        }
    }
    CaviarListDetailScaffold(
        selectedKey = item?.event?.id,
        onBack = { onSelect(null) },
        emptyDetailText = "Choose an event",
        list = {
            ListPane(
                events?.filtered(filter, category, query),
                key = { it.event.id },
                emptyText = if (events?.isEmpty() == true) "There are no events yet" else "No event matches",
                refreshing = refreshing,
                onRefresh = viewModel::refresh,
                filters = {
                    SearchInput(query, "Event or place") { query = it }
                    Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ChoiceChips(EventFilter.entries, filter, { it.name }, inset = 0.dp) { filter = it }
                        CategoryMenu(category) { category = it }
                    }
                },
            ) { EventRow(it, it.event.id == selected) { onSelect(it.event.id) } }
        },
        detail = item?.let { { EventDetail(it, viewModel) } },
    )
    file?.let { FileViewer(it, "Ticket", viewModel.messages, viewModel::closeFile) }
}

@Composable
private fun CategoryMenu(category: String?, onChange: (String?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        FilterChip(
            category != null,
            { open = true },
            { Text(category?.let(::statusLabel) ?: "Category") },
            trailingIcon = { Icon(Icons.Default.ArrowDropDown, contentDescription = null, Modifier.size(18.dp)) },
        )
        DropdownMenu(open, { open = false }) {
            (listOf(null) + EVENT_CATEGORIES).forEach {
                DropdownMenuItem({ Text(it?.let(::statusLabel) ?: "All categories") }, onClick = {
                    onChange(it)
                    open = false
                })
            }
        }
    }
}

@Composable
private fun EventRow(item: CachedEvent, selected: Boolean, onClick: () -> Unit) {
    val event = item.event
    SelectableRow(selected, onClick) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                event.title,
                Modifier.weight(1f),
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            StatusChip(event.status)
        }
        SecondaryText(event.whenText())
        event.location?.let { SecondaryText(it, maxLines = 1) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            StatusPill(statusLabel(event.category), LocalStatusColors.current.neutral)
            val count = event.tickets.size
            if (count > 0) SecondaryText(if (count == 1) "1 ticket" else "$count tickets")
            if (item.offlineReady) {
                Icon(
                    Icons.Outlined.OfflinePin,
                    contentDescription = "Tickets are saved on this device",
                    Modifier.size(18.dp),
                    tint = LocalStatusColors.current.good,
                )
            }
        }
    }
}

private fun Context.openMap(place: String, messages: Messages) {
    try {
        startActivity(Intent(Intent.ACTION_VIEW, "geo:0,0?q=${Uri.encode(place)}".toUri()))
    } catch (_: ActivityNotFoundException) {
        messages.show("No map app is installed")
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EventDetail(item: CachedEvent, viewModel: EventsViewModel) {
    val event = item.event
    val context = LocalContext.current
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val gate = LocalActionGate.current
    DetailColumn {
        SelectionContainer { Text(event.title, style = MaterialTheme.typography.headlineSmall) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            StatusPill(statusLabel(event.category), LocalStatusColors.current.neutral)
            StatusChip(event.status)
        }
        Text(event.whenText())
        event.location?.let { place ->
            TextButton({ context.openMap(place, viewModel.messages) }) {
                Icon(Icons.Outlined.Place, contentDescription = "Show on a map", Modifier.size(18.dp))
                Text(place, Modifier.padding(start = 8.dp))
            }
        }
        // First, because they are what the event is opened for at the door.
        event.tickets.sortedBy { it.position }.forEach { TicketCard(it, it.id in item.files, busy, viewModel) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            if (event.status == "upcoming") {
                OutlinedButton({ viewModel.markAttended(event.id) }, enabled = gate.enabled && !busy) {
                    Text("Mark attended")
                }
            }
            event.url?.let { url ->
                OutlinedButton({ context.openWebPage(url, viewModel.messages) }) { Text("Event page") }
            }
            event.invoiceId?.let { id -> OutlinedButton({ viewModel.openInvoice(id) }) { Text("Open invoice") } }
        }
        if (event.status == "upcoming") GateHint("change this")
        LabeledValue("Notes", event.notes)
    }
}

@Composable
private fun TicketCard(ticket: EventTicketDto, cached: Boolean, busy: Boolean, viewModel: EventsViewModel) {
    val context = LocalContext.current
    val title = listOfNotNull(ticket.label.ifBlank { null }, ticket.seat?.let { "Seat $it" })
        .joinToString(" · ").ifEmpty { "Ticket" }
    OutlinedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            when (ticket.kind) {
                "qr" -> QrCodeCard(ticket.qrContent.orEmpty(), title)
                "file" -> {
                    SecondaryText(
                        listOfNotNull(ticket.fileName, if (cached) "Saved on this device" else "Not downloaded yet")
                            .joinToString(" · "),
                    )
                    Button(
                        { viewModel.openTicket(ticket) },
                        enabled = !busy && (cached || LocalActionGate.current.online),
                    ) { Text(if (cached) "Open ticket" else "Download and open") }
                }
                "link" -> ticket.url?.let { url ->
                    Button({ context.openWebPage(url, viewModel.messages) }) { Text("Open ticket link") }
                }
                else -> SecondaryText("This version of the app cannot show this ticket. Use the web page.")
            }
        }
    }
}
