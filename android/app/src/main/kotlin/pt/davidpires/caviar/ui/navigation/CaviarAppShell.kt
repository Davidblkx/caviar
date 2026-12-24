package pt.davidpires.caviar.ui.navigation

import androidx.activity.compose.BackHandler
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
import androidx.compose.runtime.getValue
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
import pt.davidpires.caviar.ui.adaptive.EmptyState
import pt.davidpires.caviar.ui.adaptive.OfflineBanner
import pt.davidpires.caviar.ui.common.LocalActionGate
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
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    LaunchedEffect(lifecycle) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { viewModel.keepLive() } }
    LaunchedEffect(Unit) { viewModel.messages.flow.collect { snackbar.showSnackbar(it) } }
    LaunchedEffect(target) {
        val link = target ?: return@LaunchedEffect
        tab = openLink(link)
        showSettings = false
        viewModel.links.consume(link)
    }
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
                        tabStates.SaveableStateProvider(tab) { TabContent(tab) }
                    }
                }
            }
        }
    }
}

@Composable
private fun TabContent(tab: CaviarTab) {
    EmptyState("${tab.label} is not available yet.")
}

private fun openLink(link: DeepLinkTarget): CaviarTab = when (link) {
    is DeepLinkTarget.Notification, DeepLinkTarget.Inbox -> CaviarTab.Inbox
    is DeepLinkTarget.Invoice -> CaviarTab.Finance
    is DeepLinkTarget.Package -> CaviarTab.Packages
    is DeepLinkTarget.Event -> CaviarTab.Events
    is DeepLinkTarget.Job -> CaviarTab.Jobs
}
