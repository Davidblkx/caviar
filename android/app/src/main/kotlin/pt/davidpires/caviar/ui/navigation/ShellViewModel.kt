package pt.davidpires.caviar.ui.navigation

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import pt.davidpires.caviar.data.ConnectivityMonitor
import pt.davidpires.caviar.data.InboxRepository
import pt.davidpires.caviar.data.LiveSync
import pt.davidpires.caviar.data.SyncState
import pt.davidpires.caviar.data.SyncStatus
import pt.davidpires.caviar.data.auth.SessionStore
import pt.davidpires.caviar.data.auth.StoredSession
import pt.davidpires.caviar.data.auth.ThemePreference
import pt.davidpires.caviar.ui.common.ActionGate
import pt.davidpires.caviar.ui.common.Messages

/** `loading` until the saved credentials were read, so the pairing screen does not flash. */
data class SessionState(val loading: Boolean, val session: StoredSession?)

class ShellViewModel(
    sessions: SessionStore,
    connectivity: ConnectivityMonitor,
    private val sync: SyncState,
    inbox: InboxRepository,
    private val liveSync: LiveSync,
    val links: DeepLinkBus,
    val messages: Messages,
) : ViewModel() {
    private fun <T> kotlinx.coroutines.flow.Flow<T>.state(initial: T): StateFlow<T> =
        stateIn(viewModelScope, SharingStarted.Eagerly, initial)

    private val _session = MutableStateFlow(SessionState(loading = true, session = null))
    val session: StateFlow<SessionState> = _session

    init {
        viewModelScope.launch { sessions.sessionFlow.collect { _session.value = SessionState(false, it) } }
    }

    val theme: StateFlow<ThemePreference> = sessions.themeFlow.state(ThemePreference.System)
    val status: StateFlow<SyncStatus> = sync.status
    val gate: StateFlow<ActionGate> = combine(connectivity.online, session) { online, state ->
        ActionGate(online, state.session?.canWrite ?: true)
    }.state(ActionGate())

    /** Unread notifications plus jobs waiting for a person. */
    val inboxCount: StateFlow<Int> = combine(inbox.notifications, inbox.jobs) { notifications, jobs ->
        notifications.count { it.readAt == null } + jobs.count { it.status == "waiting_user" }
    }.state(0)

    fun refresh() {
        viewModelScope.launch { sync.refreshAll() }
    }

    /** Keeps the data live until cancelled. */
    suspend fun keepLive() = liveSync.run()
}
