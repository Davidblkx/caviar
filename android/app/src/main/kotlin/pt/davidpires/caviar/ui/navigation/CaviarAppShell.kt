package pt.davidpires.caviar.ui.navigation

import android.Manifest
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Badge
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfo
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.window.core.layout.WindowSizeClass
import pt.davidpires.caviar.ui.adaptive.OfflineBanner
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.events.EventsScreen
import pt.davidpires.caviar.ui.finance.FinanceScreen
import pt.davidpires.caviar.ui.inbox.InboxScreen
import pt.davidpires.caviar.ui.jobs.JobsScreen
import pt.davidpires.caviar.ui.packages.PackagesScreen
import pt.davidpires.caviar.ui.settings.SettingsScreen

/** A rail on anything wider than a phone (an unfolded foldable, a tablet), else a bottom bar. */
@Composable
private fun navigationType(): NavigationSuiteType {
    val wide = currentWindowAdaptiveInfo().windowSizeClass
        .isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND)
    return if (wide) NavigationSuiteType.NavigationRail else NavigationSuiteType.NavigationBar
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CaviarAppShell(viewModel: ShellViewModel) {
    var tab by rememberSaveable { mutableStateOf(CaviarTab.Inbox) }
    var showSettings by rememberSaveable { mutableStateOf(false) }
    val gate by viewModel.gate.collectAsStateWithLifecycle()
    val status by viewModel.status.collectAsStateWithLifecycle()
    val inboxCount by viewModel.inboxCount.collectAsStateWithLifecycle()
    val target by viewModel.links.target.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    val tabStates = rememberSaveableStateHolder()
    // Kept here so that links can open an item, and so that it stays open after unfolding.
    val selections = CaviarTab.entries.associateWith { key(it) { rememberSaveable { mutableStateOf<String?>(null) } } }
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    LaunchedEffect(lifecycle) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { viewModel.keepLive() } }
    LaunchedEffect(Unit) { viewModel.messages.flow.collect { snackbar.showSnackbar(it) } }
    LaunchedEffect(target) {
        val link = target ?: return@LaunchedEffect
        val (linkTab, key) = viewModel.resolve(link)
        tab = linkTab
        showSettings = false
        if (key != null) selections.getValue(linkTab).value = key
        viewModel.links.consume(link)
    }
    AskForNotifications(viewModel)
    // Declared before the screens, whose own handlers go first.
    BackHandler(enabled = !showSettings && tab != CaviarTab.Inbox) { tab = CaviarTab.Inbox }
    BackHandler(enabled = showSettings) { showSettings = false }

    NavigationSuiteScaffold(
        layoutType = navigationType(),
        navigationSuiteItems = {
            CaviarTab.entries.forEach { entry ->
                val count = if (entry == CaviarTab.Inbox) inboxCount else 0
                item(
                    selected = tab == entry && !showSettings,
                    onClick = {
                        tab = entry
                        showSettings = false
                    },
                    icon = { Icon(entry.icon, contentDescription = null) },
                    label = { Text(entry.label) },
                    badge = if (count == 0) {
                        null
                    } else {
                        {
                            Badge(Modifier.semantics { contentDescription = "$count new" }) {
                                Text(if (count > 99) "99+" else count.toString())
                            }
                        }
                    },
                )
            }
        },
    ) {
        Scaffold(
            topBar = {
                TopAppBar(
                    title = { Text(if (showSettings) "Settings" else tab.label) },
                    navigationIcon = {
                        if (showSettings) {
                            IconButton({ showSettings = false }) {
                                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Close settings")
                            }
                        }
                    },
                    actions = {
                        IconButton(viewModel::refresh, enabled = !status.refreshing && gate.online) {
                            if (status.refreshing) {
                                CircularProgressIndicator(
                                    Modifier.size(20.dp).semantics { contentDescription = "Refreshing" },
                                    strokeWidth = 2.dp,
                                )
                            } else {
                                Icon(Icons.Outlined.Refresh, contentDescription = "Refresh")
                            }
                        }
                        if (!showSettings) {
                            IconButton({ showSettings = true }) {
                                Icon(Icons.Outlined.Settings, contentDescription = "Settings")
                            }
                        }
                    },
                )
            },
            snackbarHost = { SnackbarHost(snackbar) },
        ) { padding ->
            Column(Modifier.fillMaxSize().padding(padding)) {
                OfflineBanner(gate.online, status.error, Modifier.fillMaxWidth())
                CompositionLocalProvider(LocalActionGate provides gate) {
                    if (showSettings) {
                        SettingsScreen()
                    } else {
                        tabStates.SaveableStateProvider(tab) { TabContent(tab, selections.getValue(tab)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun TabContent(tab: CaviarTab, selection: MutableState<String?>) {
    var selected by selection
    when (tab) {
        CaviarTab.Inbox -> InboxScreen(selected, { selected = it })
        CaviarTab.Finance -> FinanceScreen(selected, { selected = it })
        CaviarTab.Packages -> PackagesScreen(selected, { selected = it })
        CaviarTab.Events -> EventsScreen(selected, { selected = it })
        CaviarTab.Jobs -> JobsScreen(selected, { selected = it })
    }
}

/** Asks once, right after pairing; later it is in the settings. */
@Composable
private fun AskForNotifications(viewModel: ShellViewModel) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(Unit) {
        if (viewModel.shouldAskForNotifications()) request.launch(Manifest.permission.POST_NOTIFICATIONS)
    }
}
