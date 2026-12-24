package pt.davidpires.caviar.ui.common

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import pt.davidpires.caviar.ui.adaptive.EmptyState

/**
 * List state that shows new entries added at the top while the list is at the top. By default
 * a list stays at the entry that was first, which would leave the new ones out of sight.
 */
@Composable
fun rememberTopListState(content: Any?): LazyListState {
    val state = rememberLazyListState()
    val shown = remember { arrayOf(content) }
    // After the composition and before the layout, which would otherwise move the list.
    SideEffect {
        if (shown[0] !== content) {
            shown[0] = content
            if (state.firstVisibleItemIndex == 0 && state.firstVisibleItemScrollOffset == 0) state.requestScrollToItem(0)
        }
    }
    return state
}

/** A list that can be pulled to refresh, under its filters. `items` is `null` until they were read. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun <T : Any> ListPane(
    items: List<T>?,
    key: (T) -> String,
    emptyText: String,
    refreshing: Boolean,
    onRefresh: () -> Unit,
    filters: @Composable () -> Unit,
    row: @Composable (T) -> Unit,
) {
    Column {
        filters()
        PullToRefreshBox(refreshing, onRefresh, Modifier.fillMaxSize()) {
            LazyColumn(Modifier.fillMaxSize(), rememberTopListState(items)) {
                items(items.orEmpty(), key) {
                    row(it)
                    HorizontalDivider()
                }
                if (items?.isEmpty() == true) item { EmptyState(emptyText, Modifier.fillParentMaxSize()) }
            }
        }
    }
}

/** One choice out of a few. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun <T> ChoiceChips(
    options: List<T>,
    selected: T,
    label: (T) -> String,
    inset: Dp = 16.dp,
    onSelect: (T) -> Unit,
) {
    FlowRow(Modifier.padding(horizontal = inset), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        options.forEach { FilterChip(it == selected, { onSelect(it) }, { Text(label(it)) }) }
    }
}

/** Whether any of the texts contains the search text. */
fun matchesSearch(query: String, vararg texts: String?): Boolean =
    query.isBlank() || texts.any { it?.contains(query.trim(), ignoreCase = true) == true }
