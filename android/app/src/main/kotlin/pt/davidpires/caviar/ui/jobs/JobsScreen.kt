package pt.davidpires.caviar.ui.jobs

import android.content.ClipData
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.launch
import org.koin.androidx.compose.koinViewModel
import pt.davidpires.caviar.ui.adaptive.CaviarListDetailScaffold
import pt.davidpires.caviar.ui.common.ChoiceChips
import pt.davidpires.caviar.ui.common.ConfirmDialog
import pt.davidpires.caviar.ui.common.DetailColumn
import pt.davidpires.caviar.ui.common.ErrorBox
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.GateHint
import pt.davidpires.caviar.ui.common.JsonBlock
import pt.davidpires.caviar.ui.common.LabeledValue
import pt.davidpires.caviar.ui.common.ListPane
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.common.SecondaryText
import pt.davidpires.caviar.ui.common.SelectableRow
import pt.davidpires.caviar.ui.common.StatusChip
import pt.davidpires.caviar.ui.common.StatusPill
import pt.davidpires.caviar.ui.common.statusLabel
import pt.davidpires.caviar.ui.theme.LocalStatusColors

@Composable
fun JobsScreen(selected: String?, onSelect: (String?) -> Unit, viewModel: JobsViewModel = koinViewModel()) {
    val jobs by viewModel.jobs.collectAsStateWithLifecycle()
    val detail by viewModel.detail.collectAsStateWithLifecycle()
    val refreshing by viewModel.refreshing.collectAsStateWithLifecycle()
    var filter by rememberSaveable { mutableStateOf(JobFilter.All) }
    val item = jobs?.find { it.id == selected }
    // Again whenever the job moves on.
    LaunchedEffect(selected, item?.status, item?.changedAt, jobs == null) {
        if (selected != null && jobs != null) viewModel.open(selected)
    }
    CaviarListDetailScaffold(
        // Links may lead to jobs that are too old for the list.
        selectedKey = selected,
        onBack = { onSelect(null) },
        emptyDetailText = "Choose a job",
        list = {
            ListPane(
                jobs?.filter(filter::matches),
                key = { it.id },
                emptyText = if (filter == JobFilter.Errors) "Nothing has failed" else "There are no jobs here",
                refreshing = refreshing,
                onRefresh = viewModel::refresh,
                filters = { ChoiceChips(JobFilter.entries, filter, { it.label }) { filter = it } },
            ) { JobRow(it, it.id == selected) { onSelect(it.id) } }
        },
        detail = selected?.let { id -> { key(id) { JobDetail(id, detail.takeIf { it?.id == id }, item, viewModel) } } },
    )
}

@Composable
private fun JobRow(item: JobItem, selected: Boolean, onClick: () -> Unit) {
    SelectableRow(selected, onClick) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                item.workflowName,
                Modifier.weight(1f),
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            StatusChip(item.status)
        }
        SecondaryText("${statusLabel(item.triggerKind)} · ${Formatters.relativeTime(item.changedAt)}")
        item.error?.let {
            Text(
                it,
                color = LocalStatusColors.current.bad,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun CopyButton(what: String, text: String) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    IconButton({ scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText(what, text))) } }) {
        Icon(Icons.Outlined.ContentCopy, contentDescription = "Copy the $what")
    }
}

@Composable
private fun JobDetail(id: String, detail: JobDetailState?, listed: JobItem?, viewModel: JobsViewModel) {
    // The list is updated first when a job changes.
    val item = listed ?: detail?.item
    DetailColumn {
        if (item == null) {
            if (detail?.error != null) ErrorBox(detail.error) else CircularProgressIndicator()
            return@DetailColumn
        }
        SelectionContainer { Text(item.workflowName, style = MaterialTheme.typography.headlineSmall) }
        StatusChip(item.status)
        item.error?.let { error ->
            Row(verticalAlignment = Alignment.Top) {
                ErrorBox(error, Modifier.weight(1f))
                CopyButton("error", error)
            }
        }
        if (item.live) JobActions(item, viewModel)
        LabeledValue("Trigger", listOf(statusLabel(item.triggerKind), item.triggerSource)
            .filter { it.isNotBlank() }.distinctBy { it.lowercase() }.joinToString(" · "))
        LabeledValue("Started", Formatters.dateTime(item.startedAt))
        LabeledValue(if (item.live) "Updated" else "Finished", Formatters.dateTime(item.changedAt))
        LabeledValue("Next run", item.nextRunAt?.let(Formatters::dateTime))
        LabeledValue("Current step", item.currentNode)
        LabeledValue("Attempt", item.attempt.takeIf { it > 0 }?.let { (it + 1).toString() })
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { LabeledValue("Job ID", id) }
            CopyButton("job ID", id)
        }
        Text("Steps", style = MaterialTheme.typography.titleMedium)
        when {
            detail == null || (detail.item == null && detail.error == null) -> CircularProgressIndicator()
            detail.error != null -> SecondaryText("Could not load the steps: ${detail.error}")
            detail.steps.isEmpty() -> SecondaryText("No steps recorded")
            else -> detail.steps.forEachIndexed { index, step -> key(index) { StepCard(step) } }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun JobActions(item: JobItem, viewModel: JobsViewModel) {
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val gate = LocalActionGate.current
    val enabled = gate.enabled && !busy
    var cancelling by rememberSaveable { mutableStateOf(false) }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        if (item.status == "waiting_user") {
            // Also offline, where the prompt can be read.
            Button({ viewModel.respond(item.id) }) { Text("Respond in Inbox") }
        }
        if (item.status == "failed") {
            Button({ viewModel.retryStep(item.id) }, enabled = enabled) { Text("Retry step") }
            OutlinedButton({ viewModel.restart(item.id) }, enabled = enabled) { Text("Retry latest") }
            OutlinedButton({ viewModel.dismiss(item.id) }, enabled = enabled) { Text("Dismiss") }
        } else {
            OutlinedButton({ cancelling = true }, enabled = enabled) { Text("Cancel job") }
        }
    }
    if (item.status == "failed") {
        SecondaryText("“Retry step” runs the failed step again; “Retry latest” restarts with the latest workflow version.")
    }
    GateHint("change this")
    if (cancelling) {
        ConfirmDialog(
            "Cancel this job?",
            "It is archived as cancelled, and its files are deleted.",
            "Cancel job",
            onDismiss = { cancelling = false },
        ) { viewModel.cancel(item.id) }
    }
}

@Composable
private fun outcomeColor(outcome: String) = with(LocalStatusColors.current) {
    when (outcome) {
        "next", "complete" -> good
        "fail" -> bad
        "retry", "wait_user" -> warning
        else -> info
    }
}

@Composable
private fun StepCard(item: TraceItem) {
    val step = item.step
    OutlinedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(step.nodeId, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                StatusPill(statusLabel(step.outcome), outcomeColor(step.outcome))
            }
            SecondaryText(
                listOfNotNull(
                    step.nodeKey.ifEmpty { null },
                    step.branch?.let { "→ $it" },
                    step.durationMs?.let(Formatters::duration),
                    step.startedAt?.let(Formatters::dateTime),
                    step.attempt.takeIf { it > 0 }?.let { "attempt ${it + 1}" },
                ).joinToString(" · "),
            )
            step.error?.let {
                SelectionContainer {
                    Text(it, color = LocalStatusColors.current.bad, style = MaterialTheme.typography.bodySmall)
                }
            }
            item.output?.let { JsonBlock("output", it) }
        }
    }
}
