package pt.davidpires.caviar.ui.settings

import android.Manifest
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.koin.androidx.compose.koinViewModel
import pt.davidpires.caviar.BuildConfig
import pt.davidpires.caviar.data.auth.ThemePreference
import pt.davidpires.caviar.push.PushStatus
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.common.openWebPage

@Composable
fun SettingsScreen(viewModel: SettingsViewModel = koinViewModel()) {
    LaunchedEffect(Unit) { viewModel.updateUsage() }
    // One column on a phone, two on an unfolded foldable.
    LazyVerticalStaggeredGrid(
        columns = StaggeredGridCells.Adaptive(260.dp),
        modifier = Modifier.padding(horizontal = 16.dp),
        verticalItemSpacing = 16.dp,
        horizontalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        item { ConnectionCard(viewModel) }
        item { NotificationsCard(viewModel) }
        item { CacheCard(viewModel) }
        item { AppearanceCard(viewModel) }
    }
}

@Composable
private fun SettingsCard(title: String, content: @Composable ColumnScope.() -> Unit) {
    OutlinedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            content()
        }
    }
}

@Composable
private fun Detail(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Buttons(content: @Composable () -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) { content() }
}

@Composable
private fun ConnectionCard(viewModel: SettingsViewModel) {
    val session by viewModel.session.collectAsStateWithLifecycle()
    val lastSync by viewModel.lastSync.collectAsStateWithLifecycle()
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val gate = LocalActionGate.current
    var confirming by rememberSaveable { mutableStateOf(false) }
    SettingsCard("Connection") {
        Text(session?.serverUrl.orEmpty())
        Detail("Token scope: ${session?.scope.orEmpty()}")
        Detail("Last sync: ${lastSync?.let { Formatters.dateTime(it) } ?: "never"}")
        Buttons {
            OutlinedButton(viewModel::testConnection, enabled = !busy && gate.online) { Text("Test connection") }
            TextButton({ confirming = true }, enabled = !busy) { Text("Disconnect") }
        }
    }
    if (confirming) {
        AlertDialog(
            onDismissRequest = { confirming = false },
            title = { Text("Disconnect from this server?") },
            text = {
                Text(
                    "The token and all saved data, tickets included, are deleted from this device. " +
                        "The token itself stays valid until you revoke it on the server.",
                )
            },
            confirmButton = {
                TextButton({
                    confirming = false
                    viewModel.disconnect()
                }) { Text("Disconnect") }
            },
            dismissButton = { TextButton({ confirming = false }) { Text("Stay connected") } },
        )
    }
}

@Composable
private fun NotificationsCard(viewModel: SettingsViewModel) {
    val status by viewModel.pushStatus.collectAsStateWithLifecycle()
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var allowed by remember { mutableStateOf(NotificationManagerCompat.from(context).areNotificationsEnabled()) }
    LifecycleResumeEffect(Unit) {
        allowed = NotificationManagerCompat.from(context).areNotificationsEnabled()
        viewModel.updatePushStatus()
        onPauseOrDispose { }
    }
    val gate = LocalActionGate.current
    val openSettings = {
        val intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
        context.startActivity(intent)
    }
    // Once refused twice, Android no longer asks: go to its settings instead.
    val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        allowed = granted
        if (!granted) openSettings()
    }
    SettingsCard("Notifications") {
        Text(if (allowed) "Notifications are allowed" else "Notifications are blocked")
        Buttons {
            if (allowed || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                OutlinedButton(openSettings) { Text("Android settings") }
            } else {
                Button({ request.launch(Manifest.permission.POST_NOTIFICATIONS) }) { Text("Allow notifications") }
            }
        }
        PushDelivery(status, enabled = !busy && gate.canWrite, viewModel::useDistributor)
        TextButton({ context.openWebPage(UNIFIED_PUSH_HELP, viewModel.messages) }) { Text("About UnifiedPush") }
    }
}

private const val UNIFIED_PUSH_HELP = "https://unifiedpush.org/users/distributors/"

/** How notifications arrive, and the choice between push apps. */
@Composable
private fun PushDelivery(status: PushStatus, enabled: Boolean, onUse: (String) -> Unit) {
    val current = status.distributors.find { it.packageName == status.selected }
    Text(
        if (status.active) "Delivered instantly through ${current?.label}" else "Checked every 15 minutes in the background",
    )
    status.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (status.distributors.isEmpty()) {
        Detail("Install a UnifiedPush app such as Sunup or ntfy to get notifications instantly.")
        return
    }
    Detail("Push app")
    Buttons {
        status.distributors.forEach {
            FilterChip(
                selected = it.packageName == status.selected,
                onClick = { onUse(it.packageName) },
                label = { Text(it.label) },
                enabled = enabled,
            )
        }
        if (current != null) TextButton({ onUse(current.packageName) }, enabled = enabled) { Text("Register again") }
    }
}

@Composable
private fun CacheCard(viewModel: SettingsViewModel) {
    val usage by viewModel.usage.collectAsStateWithLifecycle()
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val gate = LocalActionGate.current
    SettingsCard("Offline data") {
        val tickets = if (usage.ticketFiles == 1) "1 ticket file" else "${usage.ticketFiles} ticket files"
        Text("$tickets, ${Formatters.fileSize(usage.bytes)} of files")
        Detail("Files of upcoming events are downloaded automatically, up to 20 MB each.")
        Buttons {
            OutlinedButton(viewModel::syncAll, enabled = !busy && gate.online) { Text("Sync all now") }
            TextButton(viewModel::clearCache, enabled = !busy && usage.bytes > 0) { Text("Delete files") }
        }
    }
}

@Composable
private fun AppearanceCard(viewModel: SettingsViewModel) {
    val theme by viewModel.theme.collectAsStateWithLifecycle()
    SettingsCard("Appearance") {
        Buttons {
            ThemePreference.entries.forEach {
                FilterChip(selected = theme == it, onClick = { viewModel.setTheme(it) }, label = { Text(it.name) })
            }
        }
        Detail("Caviar for Android ${BuildConfig.VERSION_NAME}")
    }
}
