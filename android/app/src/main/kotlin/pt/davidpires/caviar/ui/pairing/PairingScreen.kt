package pt.davidpires.caviar.ui.pairing

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.koin.androidx.compose.koinViewModel

@Composable
fun PairingScreen(viewModel: PairingViewModel = koinViewModel()) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    var scanning by rememberSaveable { mutableStateOf(false) }
    Surface(Modifier.fillMaxSize()) {
        if (scanning) {
            QrScannerScreen(
                onScanned = {
                    scanning = false
                    viewModel.onScanned(it)
                },
                onClose = { scanning = false },
            )
        } else {
            PairingForm(state, viewModel, onScan = { scanning = true })
        }
    }
    state.limitedScope?.let { scope ->
        AlertDialog(
            onDismissRequest = viewModel::dismissLimitedScope,
            title = { Text("Limited token") },
            text = {
                Text(
                    "This token has the “$scope” scope. You can look at everything, but not approve prompts, " +
                        "make changes or register for push notifications. A Full-scope token can.",
                )
            },
            confirmButton = { TextButton(viewModel::acceptLimitedScope) { Text("Continue read-only") } },
            dismissButton = { TextButton(viewModel::dismissLimitedScope) { Text("Use another token") } },
        )
    }
}

@Composable
private fun PairingForm(state: PairingState, viewModel: PairingViewModel, onScan: () -> Unit) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).safeDrawingPadding().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text("Connect to Caviar", style = MaterialTheme.typography.headlineMedium)
        Text(
            "Create a Full-scope token on your server, in Settings → API Tokens.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        state.error?.let {
            Text(it, Modifier.widthIn(max = 880.dp), color = MaterialTheme.colorScheme.error)
        }
        BoxWithConstraints(Modifier.widthIn(max = 880.dp)) {
            if (maxWidth >= 600.dp) {
                // The gap between the equal halves leaves a foldable's crease free.
                Row(horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                    ScanCard(state, onScan, Modifier.weight(1f))
                    ManualCard(state, viewModel, Modifier.weight(1f))
                }
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    ScanCard(state, onScan, Modifier.fillMaxWidth())
                    ManualCard(state, viewModel, Modifier.fillMaxWidth())
                }
            }
        }
    }
}

@Composable
private fun ScanCard(state: PairingState, onScan: () -> Unit, modifier: Modifier) {
    OutlinedCard(modifier) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Scan", style = MaterialTheme.typography.titleMedium)
            Text("The web page shows a QR code right after it creates a token.")
            Button(onScan, Modifier.fillMaxWidth(), enabled = !state.connecting) {
                Icon(Icons.Default.QrCodeScanner, contentDescription = null)
                Text("Scan QR code", Modifier.padding(start = 8.dp))
            }
        }
    }
}

@Composable
private fun ManualCard(state: PairingState, viewModel: PairingViewModel, modifier: Modifier) {
    var showToken by rememberSaveable { mutableStateOf(false) }
    OutlinedCard(modifier) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Enter by hand", style = MaterialTheme.typography.titleMedium)
            OutlinedTextField(
                value = state.serverUrl,
                onValueChange = viewModel::setServerUrl,
                modifier = Modifier.fillMaxWidth(),
                label = { Text("Server URL") },
                placeholder = { Text("https://caviar.example.com") },
                singleLine = true,
                enabled = !state.connecting,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next),
            )
            OutlinedTextField(
                value = state.token,
                onValueChange = viewModel::setToken,
                modifier = Modifier.fillMaxWidth(),
                label = { Text("API token") },
                singleLine = true,
                enabled = !state.connecting,
                visualTransformation = if (showToken) VisualTransformation.None else PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { viewModel.connect() }),
                trailingIcon = {
                    IconButton({ showToken = !showToken }) {
                        Icon(
                            if (showToken) Icons.Default.VisibilityOff else Icons.Default.Visibility,
                            contentDescription = if (showToken) "Hide the token" else "Show the token",
                        )
                    }
                },
            )
            Button(viewModel::connect, Modifier.fillMaxWidth(), enabled = !state.connecting) {
                if (state.connecting) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                } else {
                    Text("Connect")
                }
            }
        }
    }
}
