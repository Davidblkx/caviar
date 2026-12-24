package pt.davidpires.caviar.ui.navigation

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import pt.davidpires.caviar.data.ConnectivityMonitor
import pt.davidpires.caviar.data.InboxRepository
import pt.davidpires.caviar.data.LiveSync
import pt.davidpires.caviar.data.SyncState
import pt.davidpires.caviar.data.SyncStatus
import pt.davidpires.caviar.data.auth.SessionStore
import pt.davidpires.caviar.data.auth.StoredSession
import pt.davidpires.caviar.data.auth.ThemePreference
import pt.davidpires.caviar.push.PushCoordinator
import pt.davidpires.caviar.ui.common.ActionGate
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.inbox.InboxKeys

/** `loading` until the saved credentials were read, so the pairing screen does not flash. */
data class SessionState(val loading: Boolean, val session: StoredSession?)

class ShellViewModel(
    private val sessions: SessionStore,
    connectivity: ConnectivityMonitor,
    private val sync: SyncState,
    private val inbox: InboxRepository,
    private val liveSync: LiveSync,
    private val push: PushCoordinator,
    val links: DeepLinkBus,
    val messages: Messages,
) : ViewModel() {
    private fun <T> kotlinx.coroutines.flow.Flow<T>.state(initial: T): StateFlow<T> =
        stateIn(viewModelScope, SharingStarted.Eagerly, initial)

    private val _session = MutableStateFlow(SessionState(loading = true, session = null))
    val session: StateFlow<SessionState> = _session

    init {
        viewModelScope.launch {
            sessions.sessionFlow.collect {
                _session.value = SessionState(false, it)
                if (it != null) push.start(it)
            }
        }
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

    suspend fun shouldAskForNotifications(): Boolean = sessions.takeNotificationQuestion()

    /** The tab a link belongs to, and the key of the item to open there. */
    suspend fun resolve(target: DeepLinkTarget): Pair<CaviarTab, String?> = when (target) {
        is DeepLinkTarget.Notification -> CaviarTab.Inbox to InboxKeys.notification(target.id)
        is DeepLinkTarget.Invoice -> CaviarTab.Finance to target.id
        is DeepLinkTarget.Package -> CaviarTab.Packages to target.id
        is DeepLinkTarget.Event -> CaviarTab.Events to target.id
        is DeepLinkTarget.Job -> {
            // The job may have changed since the notification: only the inbox can answer prompts.
            withTimeoutOrNull(3000) { inbox.loadJob(target.id) }
            val waiting = inbox.jobs.first().any { it.id == target.id && it.status == "waiting_user" }
            if (waiting) CaviarTab.Inbox to InboxKeys.job(target.id) else CaviarTab.Jobs to target.id
        }
        DeepLinkTarget.Inbox -> CaviarTab.Inbox to null
    }

    /** Keeps the data live until cancelled. */
    suspend fun keepLive() = liveSync.run()
}
