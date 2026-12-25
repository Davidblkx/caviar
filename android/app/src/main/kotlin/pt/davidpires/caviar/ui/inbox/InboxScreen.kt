package pt.davidpires.caviar.ui.inbox

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import org.koin.androidx.compose.koinViewModel
import pt.davidpires.caviar.data.api.dto.NotificationDto
import pt.davidpires.caviar.ui.adaptive.CaviarListDetailScaffold
import pt.davidpires.caviar.ui.adaptive.EmptyState
import pt.davidpires.caviar.ui.common.ErrorBox
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.GateHint
import pt.davidpires.caviar.ui.common.DetailColumn
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.common.SecondaryText
import pt.davidpires.caviar.ui.common.SectionTitle
import pt.davidpires.caviar.ui.common.SelectableRow
import pt.davidpires.caviar.ui.common.StatusPill
import pt.davidpires.caviar.ui.common.rememberTopListState
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget
import pt.davidpires.caviar.ui.theme.LocalStatusColors

/** Keys of the entries, which are of two kinds. */
object InboxKeys {
    fun notification(id: String) = "notification:$id"
    fun job(id: String) = "job:$id"
}

private enum class InboxFilter { All, Action, Notifications }

@Composable
fun InboxScreen(selected: String?, onSelect: (String?) -> Unit, viewModel: InboxViewModel = koinViewModel()) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val notification = state.notifications?.find { InboxKeys.notification(it.id) == selected }
    val waiting = state.waiting?.find { InboxKeys.job(it.job.id) == selected }
    CaviarListDetailScaffold(
        // What is gone (deleted, answered) is not open any more.
        selectedKey = selected.takeIf { notification != null || waiting != null },
        onBack = { onSelect(null) },
        emptyDetailText = "Choose something from the inbox",
        list = { InboxList(state, selected, onSelect, viewModel) },
        detail = when {
            notification != null -> ({ NotificationDetail(notification, viewModel) })
            waiting != null -> ({ WaitingJobDetail(waiting, viewModel) })
            else -> null
        },
    )
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun InboxList(state: InboxState, selected: String?, onSelect: (String?) -> Unit, viewModel: InboxViewModel) {
    var filter by rememberSaveable { mutableStateOf(InboxFilter.All) }
    LaunchedEffect(selected) {
        if (selected != null) {
            val hidden = (filter == InboxFilter.Action && selected.startsWith("notification:")) ||
                (filter == InboxFilter.Notifications && selected.startsWith("job:"))
            if (hidden) filter = InboxFilter.All
        }
    }
    val refreshing by viewModel.refreshing.collectAsStateWithLifecycle()
    val gate = LocalActionGate.current
    val waiting = state.waiting ?: return
    val notifications = state.notifications ?: return
    Column {
        FlowRow(
            Modifier.padding(horizontal = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            FilterChip(filter == InboxFilter.All, { filter = InboxFilter.All }, { Text("All") })
            FilterChip(
                filter == InboxFilter.Action,
                { filter = InboxFilter.Action },
                { Text("Action needed (${waiting.size})") },
            )
            FilterChip(
                filter == InboxFilter.Notifications,
                { filter = InboxFilter.Notifications },
                { Text(if (state.unread > 0) "Notifications (${state.unread} unread)" else "Notifications") },
            )
            if (state.unread > 0 && filter != InboxFilter.Action) {
                TextButton(viewModel::markAllRead, enabled = gate.enabled) { Text("Mark all read") }
            }
        }
        PullToRefreshBox(refreshing, viewModel::refresh, Modifier.fillMaxSize()) {
            val showWaiting = filter != InboxFilter.Notifications && waiting.isNotEmpty()
            val showNotifications = filter != InboxFilter.Action && notifications.isNotEmpty()
            LazyColumn(Modifier.fillMaxSize(), rememberTopListState(state)) {
                if (showWaiting) {
                    item("waiting") { SectionTitle("Action needed") }
                    items(waiting, { InboxKeys.job(it.job.id) }) {
                        val key = InboxKeys.job(it.job.id)
                        WaitingRow(it, selected == key) { onSelect(key) }
                        HorizontalDivider()
                    }
                }
                if (showNotifications) {
                    item("notifications") { SectionTitle("Notifications") }
                    items(notifications, { InboxKeys.notification(it.id) }) {
                        val key = InboxKeys.notification(it.id)
                        SwipeableNotification(it, gate.enabled, viewModel) {
                            NotificationRow(it, selected == key) { onSelect(key) }
                        }
                        HorizontalDivider()
                    }
                }
                if (!showWaiting && !showNotifications) {
                    item("empty") {
                        EmptyState(
                            if (filter == InboxFilter.Action) "Nothing needs your attention" else "Your inbox is empty",
                            Modifier.fillParentMaxSize(),
                        )
                    }
                }
            }
        }
    }
}

private fun promptKind(kind: String?): String? = when (kind) {
    "validation" -> "Validation"
    "input" -> "Input"
    "file_upload" -> "Upload"
    else -> null
}

@Composable
private fun WaitingRow(item: WaitingJob, selected: Boolean, onClick: () -> Unit) {
    SelectableRow(selected, onClick) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                item.prompt?.title ?: item.job.waitingTitle ?: "Waiting for you",
                Modifier.weight(1f),
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            promptKind(item.prompt?.kind)?.let { StatusPill(it, LocalStatusColors.current.warning) }
        }
        SecondaryText("${item.job.workflowName} · ${Formatters.relativeTime(item.job.updatedAt)}", maxLines = 1)
    }
}

private data class Severity(val label: String, val icon: ImageVector, val color: Color)

@Composable
private fun severity(value: String): Severity {
    val colors = LocalStatusColors.current
    return when (value) {
        "warning" -> Severity("Warning", Icons.Outlined.WarningAmber, colors.warning)
        "error" -> Severity("Error", Icons.Outlined.ErrorOutline, colors.bad)
        "action" -> Severity("Action", Icons.Outlined.TouchApp, colors.good)
        else -> Severity("Info", Icons.Outlined.Info, colors.info)
    }
}

@Composable
private fun NotificationRow(item: NotificationDto, selected: Boolean, onClick: () -> Unit) {
    val severity = severity(item.severity)
    val unread = item.readAt == null
    SelectableRow(selected, onClick) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Icon(severity.icon, contentDescription = severity.label, Modifier.size(20.dp), tint = severity.color)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    item.title,
                    fontWeight = if (unread) FontWeight.SemiBold else FontWeight.Normal,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                SecondaryText(item.body, maxLines = 2)
                SecondaryText(Formatters.relativeTime(item.createdAt))
            }
            if (unread) {
                Box(
                    Modifier.padding(top = 6.dp).size(10.dp).background(MaterialTheme.colorScheme.primary, CircleShape)
                        .semantics { contentDescription = "Unread" },
                )
            }
        }
    }
}

/**
 * Right marks it as read, left deletes it. Both are also in the detail pane.
 *
 * Material's `SwipeToDismissBox` crashes ("Cannot round NaN value") when it first appears
 * while the panes of `ListDetailPaneScaffold` are animating.
 */
@Composable
private fun SwipeableNotification(
    item: NotificationDto,
    enabled: Boolean,
    viewModel: InboxViewModel,
    content: @Composable () -> Unit,
) {
    val offset = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val canMarkRead = enabled && item.readAt == null
    val threshold = with(LocalDensity.current) { 96.dp.toPx() }
    val drag = rememberDraggableState { delta ->
        val target = (offset.value + delta).coerceAtLeast(if (enabled) -2 * threshold else 0f)
            .coerceAtMost(if (canMarkRead) 2 * threshold else 0f)
        scope.launch { offset.snapTo(target) }
    }
    val deleting by remember { derivedStateOf { offset.value < 0 } }
    Box(
        Modifier.semantics {
            if (enabled) {
                customActions = listOfNotNull(
                    CustomAccessibilityAction("Delete") { viewModel.delete(item.id); true },
                    CustomAccessibilityAction("Mark read") { viewModel.markRead(item); true }.takeIf { canMarkRead },
                )
            }
        },
    ) {
        val color = if (deleting) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.primaryContainer
        Row(
            Modifier.matchParentSize().background(color).padding(horizontal = 20.dp).clearAndSetSemantics {},
            horizontalArrangement = if (deleting) Arrangement.End else Arrangement.Start,
            verticalAlignment = Alignment.CenterVertically,
        ) { Text(if (deleting) "Delete" else "Mark read") }
        Box(
            Modifier.offset { IntOffset(offset.value.roundToInt(), 0) }.draggable(
                drag,
                Orientation.Horizontal,
                enabled = enabled,
                onDragStopped = {
                    when {
                        offset.value <= -threshold -> viewModel.delete(item.id)
                        offset.value >= threshold -> viewModel.markRead(item)
                    }
                    // The row leaves the list once it is deleted; if that fails, it is back in place.
                    offset.animateTo(0f)
                },
            ),
        ) { content() }
    }
}

private fun linkLabel(target: DeepLinkTarget): String = when (target) {
    is DeepLinkTarget.Job -> "Open job"
    is DeepLinkTarget.Invoice -> "Open invoice"
    is DeepLinkTarget.Package -> "Open package"
    is DeepLinkTarget.Event -> "Open event"
    is DeepLinkTarget.Notification, DeepLinkTarget.Inbox -> "Open"
}

@Composable
private fun NotificationDetail(item: NotificationDto, viewModel: InboxViewModel) {
    val gate = LocalActionGate.current
    val severity = severity(item.severity)
    LaunchedEffect(item.id, gate.enabled) { if (gate.enabled) viewModel.markRead(item) }
    DetailColumn {
        SelectionContainer { Text(item.title, style = MaterialTheme.typography.headlineSmall) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            StatusPill(severity.label, severity.color)
            SecondaryText(Formatters.dateTime(item.createdAt))
        }
        SelectionContainer { Text(item.body) }
        DeepLinkTarget.fromLink(item.linkType, item.linkId)?.let { target ->
            Button({ viewModel.open(target) }) { Text(linkLabel(target)) }
        }
        OutlinedButton({ viewModel.delete(item.id) }, enabled = gate.enabled) {
            Icon(Icons.Outlined.Delete, contentDescription = null, Modifier.size(18.dp))
            Text("Delete", Modifier.padding(start = 8.dp))
        }
        GateHint("delete this")
    }
}

@Composable
private fun WaitingJobDetail(item: WaitingJob, viewModel: InboxViewModel) {
    val errors by viewModel.loadErrors.collectAsStateWithLifecycle()
    LaunchedEffect(item.job.id, item.job.updatedAt) { viewModel.loadPrompt(item.job.id) }
    // A new prompt (after a rejected answer, or the next step) starts with a new form.
    key(item.job.id, item.job.updatedAt) {
        DetailColumn {
            val prompt = item.prompt
            val error = errors[item.job.id]
            when {
                prompt != null -> PromptDetail(item.job, prompt, viewModel)
                error != null -> ErrorBox(error)
                else -> CircularProgressIndicator()
            }
        }
    }
}
