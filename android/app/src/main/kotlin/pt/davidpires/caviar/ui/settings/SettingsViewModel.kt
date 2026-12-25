package pt.davidpires.caviar.ui.settings

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import pt.davidpires.caviar.data.SyncRepository
import pt.davidpires.caviar.data.api.CaviarApi
import pt.davidpires.caviar.data.api.apiCall
import pt.davidpires.caviar.data.auth.SessionStore
import pt.davidpires.caviar.data.auth.StoredSession
import pt.davidpires.caviar.data.auth.ThemePreference
import pt.davidpires.caviar.data.local.CacheUsage
import pt.davidpires.caviar.data.local.OfflineFileCache
import pt.davidpires.caviar.push.PushCoordinator
import pt.davidpires.caviar.push.PushStatus
import pt.davidpires.caviar.ui.common.Messages

class SettingsViewModel(
    private val sessions: SessionStore,
    private val api: CaviarApi,
    private val repository: SyncRepository,
    private val files: OfflineFileCache,
    private val push: PushCoordinator,
    val messages: Messages,
) : ViewModel() {
    val session: StateFlow<StoredSession?> =
        sessions.sessionFlow.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), null)
    val lastSync: StateFlow<String?> =
        sessions.lastSyncFlow.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), null)
    val theme: StateFlow<ThemePreference> =
        sessions.themeFlow.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), ThemePreference.System)

    val pushStatus: StateFlow<PushStatus> =
        push.status.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), PushStatus())

    private val _usage = MutableStateFlow(CacheUsage(0, 0))
    val usage: StateFlow<CacheUsage> = _usage

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy

    private fun action(block: suspend () -> Unit) {
        if (_busy.value) return
        _busy.value = true
        viewModelScope.launch {
            try {
                block()
            } finally {
                _busy.value = false
            }
        }
    }

    fun updateUsage() {
        viewModelScope.launch { _usage.value = withContext(Dispatchers.IO) { files.usage() } }
    }

    fun setTheme(theme: ThemePreference) {
        viewModelScope.launch { sessions.setTheme(theme) }
    }

    fun updatePushStatus() = push.updateStatus()

    fun useDistributor(packageName: String) = action { push.select(packageName) }

    fun testConnection() = action { messages.report(apiCall { api.me() }, "The server answered and the token works") }

    fun syncAll() = action {
        messages.report(repository.refreshAll(), "Everything is up to date")
        updateUsage()
    }

    fun clearCache() = action {
        withContext(Dispatchers.IO) { repository.clearFiles() }
        updateUsage()
        messages.show("Downloaded files deleted")
    }

    /** Forgets the server even if it cannot be told. */
    fun disconnect() = action {
        withTimeoutOrNull(5000) {
            sessions.pushDeviceId()?.let { id -> apiCall { api.deletePushDevice(id) } }
        }
        withContext(NonCancellable) {
            sessions.clearSession()
            push.stop()
            withContext(Dispatchers.IO) { repository.clearAllLocalData() }
        }
    }
}
