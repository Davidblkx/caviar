package pt.davidpires.caviar.ui.packages

import android.content.ClipData
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.launch
import org.koin.androidx.compose.koinViewModel
import pt.davidpires.caviar.data.api.dto.PackageDto
import pt.davidpires.caviar.ui.adaptive.CaviarListDetailScaffold
import pt.davidpires.caviar.ui.common.ChoiceChips
import pt.davidpires.caviar.ui.common.ConfirmDialog
import pt.davidpires.caviar.ui.common.DetailColumn
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.GateHint
import pt.davidpires.caviar.ui.common.LabeledValue
import pt.davidpires.caviar.ui.common.ListPane
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.common.SearchInput
import pt.davidpires.caviar.ui.common.SecondaryText
import pt.davidpires.caviar.ui.common.SelectableRow
import pt.davidpires.caviar.ui.common.StatusChip
import pt.davidpires.caviar.ui.common.openWebPage

@Composable
fun PackagesScreen(selected: String?, onSelect: (String?) -> Unit, viewModel: PackagesViewModel = koinViewModel()) {
    val packages by viewModel.packages.collectAsStateWithLifecycle()
    val refreshing by viewModel.refreshing.collectAsStateWithLifecycle()
    var filter by rememberSaveable { mutableStateOf(PackageFilter.Active) }
    var query by rememberSaveable { mutableStateOf("") }
    val item = packages?.find { it.id == selected }
    LaunchedEffect(selected, item == null) {
        // Opened from a link while the list was filtered.
        if (item != null && listOf(item).filtered(filter, query).isEmpty()) {
            filter = PackageFilter.All
            query = ""
        }
    }
    CaviarListDetailScaffold(
        selectedKey = item?.id,
        onBack = { onSelect(null) },
        emptyDetailText = "Choose a package",
        list = {
            ListPane(
                packages?.filtered(filter, query),
                key = { it.id },
                emptyText = if (filter == PackageFilter.Active && query.isBlank()) "Nothing is on its way" else "No package matches",
                refreshing = refreshing,
                onRefresh = viewModel::refresh,
                filters = {
                    SearchInput(query, "Description, carrier or tracking ID") { query = it }
                    ChoiceChips(PackageFilter.entries, filter, { it.name }) { filter = it }
                },
            ) { PackageRow(it, it.id == item?.id) { onSelect(it.id) } }
        },
        detail = item?.let { { PackageDetail(it, viewModel) } },
    )
}

/** When it arrived or should arrive. */
private fun PackageDto.arrival(): String? = when {
    deliveredAt != null -> "Delivered ${Formatters.relativeTime(deliveredAt)}"
    expectedDelivery != null && isActive -> "Expected ${Formatters.date(expectedDelivery)}"
    else -> null
}

@Composable
private fun PackageRow(item: PackageDto, selected: Boolean, onClick: () -> Unit) {
    SelectableRow(selected, onClick) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                item.description,
                Modifier.weight(1f),
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            StatusChip(item.status)
        }
        SecondaryText(listOfNotNull(item.provider, item.trackingId).joinToString(" · "), maxLines = 1)
        item.arrival()?.let { SecondaryText(it) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PackageDetail(item: PackageDto, viewModel: PackagesViewModel) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val gate = LocalActionGate.current
    var confirming by rememberSaveable(item.id) { mutableStateOf(false) }
    DetailColumn {
        SelectionContainer { Text(item.description, style = MaterialTheme.typography.headlineSmall) }
        StatusChip(item.status)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            item.url?.let { url ->
                Button({ context.openWebPage(url, viewModel.messages) }) { Text("Open tracking link") }
            }
            if (item.isActive) {
                OutlinedButton({ confirming = true }, enabled = gate.enabled && !busy) { Text("Mark delivered") }
            }
        }
        if (item.isActive) GateHint("change this")
        LabeledValue("Carrier", item.provider)
        item.trackingId?.let { id ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                androidx.compose.foundation.layout.Box(Modifier.weight(1f)) { LabeledValue("Tracking ID", id) }
                IconButton({
                    scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Tracking ID", id))) }
                }) { Icon(Icons.Outlined.ContentCopy, contentDescription = "Copy the tracking ID") }
            }
        }
        LabeledValue("Expected", item.expectedDelivery?.let(Formatters::date))
        LabeledValue("Delivered", item.deliveredAt?.let(Formatters::dateTime))
        LabeledValue("Notes", item.notes)
        item.invoiceId?.let { id -> OutlinedButton({ viewModel.openInvoice(id) }) { Text("Open invoice") } }
    }
    if (confirming) {
        ConfirmDialog(
            "Mark as delivered?",
            item.description,
            "Mark delivered",
            onDismiss = { confirming = false },
        ) { viewModel.markDelivered(item.id) }
    }
}
