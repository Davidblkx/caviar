package pt.davidpires.caviar

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.launch
import org.koin.android.ext.android.inject
import org.koin.androidx.compose.koinViewModel
import pt.davidpires.caviar.data.InboxRepository
import pt.davidpires.caviar.ui.navigation.CaviarAppShell
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget
import pt.davidpires.caviar.ui.navigation.ShellViewModel
import pt.davidpires.caviar.ui.pairing.PairingScreen
import pt.davidpires.caviar.ui.theme.CaviarTheme
import pt.davidpires.caviar.ui.theme.isDark

class MainActivity : ComponentActivity() {
    private val links: DeepLinkBus by inject()
    private val inbox: InboxRepository by inject()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Recreated (unfolded, rotated): the link was already followed.
        if (savedInstanceState == null) follow(intent)
        setContent {
            val viewModel: ShellViewModel = koinViewModel()
            val theme by viewModel.theme.collectAsStateWithLifecycle()
            val state by viewModel.session.collectAsStateWithLifecycle()
            val dark = theme.isDark()
            LaunchedEffect(dark) {
                val style = if (dark) {
                    SystemBarStyle.dark(Color.TRANSPARENT)
                } else {
                    SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
                }
                enableEdgeToEdge(style, style)
            }
            CaviarTheme(dark) {
                when {
                    state.loading -> Surface(Modifier.fillMaxSize()) {}
                    state.session == null -> PairingScreen()
                    else -> CaviarAppShell(viewModel)
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        follow(intent)
    }

    private fun follow(intent: Intent) {
        // Opened again from the recent apps, with the intent of a notification from long ago.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        DeepLinkTarget.fromExtras(
            intent.getStringExtra(DeepLinkTarget.EXTRA_LINK_TYPE),
            intent.getStringExtra(DeepLinkTarget.EXTRA_LINK_ID),
            intent.getStringExtra(DeepLinkTarget.EXTRA_NOTIFICATION_ID),
        )?.let(links::open)
        // A link opens something else, which would leave the notification unread.
        intent.getStringExtra(DeepLinkTarget.EXTRA_NOTIFICATION_ID)?.let { id ->
            lifecycleScope.launch { inbox.markRead(id) }
        }
    }
}
