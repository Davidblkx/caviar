package pt.davidpires.caviar.ui.adaptive

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.ExperimentalMaterial3AdaptiveApi
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfo
import androidx.compose.material3.adaptive.layout.AnimatedPane
import androidx.compose.material3.adaptive.layout.HingePolicy
import androidx.compose.material3.adaptive.layout.ListDetailPaneScaffold
import androidx.compose.material3.adaptive.layout.ListDetailPaneScaffoldDefaults
import androidx.compose.material3.adaptive.layout.ListDetailPaneScaffoldRole
import androidx.compose.material3.adaptive.layout.PaneAdaptedValue
import androidx.compose.material3.adaptive.layout.ThreePaneScaffoldDestinationItem
import androidx.compose.material3.adaptive.layout.calculatePaneScaffoldDirectiveWithTwoPanesOnMediumWidth
import androidx.compose.material3.adaptive.layout.calculateThreePaneScaffoldValue
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/**
 * A list and the detail of its selected item: one at a time on narrow screens (a phone, or a
 * foldable's cover screen), side by side on wider ones, split at the fold if there is one.
 *
 * The caller owns the selection, so folding and unfolding keeps it.
 */
@OptIn(ExperimentalMaterial3AdaptiveApi::class)
@Composable
fun CaviarListDetailScaffold(
    selectedKey: String?,
    onBack: () -> Unit,
    list: @Composable () -> Unit,
    /** `null` when nothing is selected. Has its own scrolling. */
    detail: (@Composable () -> Unit)?,
    emptyDetailText: String,
    modifier: Modifier = Modifier,
) {
    // The crease of a flat foldable does not "separate" the screen, but content on it is still
    // hard to read and QR codes do not scan, so it is always avoided.
    val directive = calculatePaneScaffoldDirectiveWithTwoPanesOnMediumWidth(
        currentWindowAdaptiveInfo(),
        HingePolicy.AlwaysAvoid,
    )
    val role = if (selectedKey != null) ListDetailPaneScaffoldRole.Detail else ListDetailPaneScaffoldRole.List
    val value = calculateThreePaneScaffoldValue(
        maxHorizontalPartitions = directive.maxHorizontalPartitions,
        adaptStrategies = ListDetailPaneScaffoldDefaults.adaptStrategies(),
        currentDestination = ThreePaneScaffoldDestinationItem<Nothing>(role),
    )
    val singlePane = value[ListDetailPaneScaffoldRole.List] == PaneAdaptedValue.Hidden ||
        value[ListDetailPaneScaffoldRole.Detail] == PaneAdaptedValue.Hidden
    BackHandler(enabled = singlePane && selectedKey != null, onBack = onBack)
    ListDetailPaneScaffold(
        directive = directive,
        value = value,
        modifier = modifier,
        // The scaffold focuses the first field of the pane it shows, which would open the
        // keyboard for the search. The pane itself takes the focus instead.
        listPane = { AnimatedPane { Box(Modifier.fillMaxSize().focusTarget()) { list() } } },
        detailPane = {
            AnimatedPane {
                Surface(Modifier.fillMaxSize().focusTarget(), color = MaterialTheme.colorScheme.surfaceContainerLow) {
                    Column {
                        if (singlePane) {
                            IconButton(onClick = onBack) {
                                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back to the list")
                            }
                        }
                        if (selectedKey != null && detail != null) detail() else EmptyState(emptyDetailText)
                    }
                }
            }
        },
    )
}

@Composable
fun EmptyState(text: String, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
        Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
    }
}

/** Says why the data shown may be old. */
@Composable
fun OfflineBanner(online: Boolean, error: String?, modifier: Modifier = Modifier) {
    val text = when {
        !online -> "Offline. Showing saved data."
        error != null -> "$error. Showing saved data."
        else -> return
    }
    Surface(modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.secondaryContainer) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Outlined.CloudOff, contentDescription = null, Modifier.size(16.dp))
            Text(text, Modifier.padding(start = 8.dp), style = MaterialTheme.typography.bodySmall)
        }
    }
}
