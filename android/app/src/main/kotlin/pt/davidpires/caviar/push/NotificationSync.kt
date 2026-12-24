package pt.davidpires.caviar.push

import java.time.Instant
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import pt.davidpires.caviar.data.InboxRepository
import pt.davidpires.caviar.data.api.CaviarApi
import pt.davidpires.caviar.data.api.apiCall
import pt.davidpires.caviar.data.api.dto.NotificationDto
import pt.davidpires.caviar.data.auth.SessionStore

/** What to show, oldest first, and the cursor to save afterwards. */
data class SyncPlan(val show: List<NotificationDto>, val cursor: String?)

private fun instant(iso: String): Instant? = runCatching { Instant.parse(iso) }.getOrNull()

/**
 * Picks the unread notifications created after `cursor`. Without a cursor (just paired) only
 * the latest few are shown, not everything that was ever left unread.
 */
fun planSync(unread: List<NotificationDto>, cursor: String?): SyncPlan {
    val seen = cursor?.let(::instant)
    // As instants: "…00Z" is before "…00.5Z", but not as text.
    val fresh = unread.asSequence()
        .filter { it.readAt == null }
        .mapNotNull { n -> instant(n.createdAt)?.let { it to n } }
        .filter { (at, _) -> seen == null || at > seen }
        .distinctBy { (_, n) -> n.id }
        .sortedBy { (at, _) -> at }
        .map { (_, n) -> n }
        .toList()
    return SyncPlan(
        show = if (seen == null) fresh.takeLast(FIRST_SYNC_LIMIT) else fresh,
        cursor = fresh.lastOrNull()?.createdAt ?: cursor,
    )
}

private const val FIRST_SYNC_LIMIT = 5

/** Fetches new notifications and shows them; used by push and by polling. */
class NotificationSync(
    private val api: CaviarApi,
    private val sessions: SessionStore,
    private val inbox: InboxRepository,
    private val poster: NotificationPoster,
) {
    private val running = Mutex()

    suspend fun run(): Result<Unit> = running.withLock {
        if (sessions.current() == null) return Result.success(Unit)
        apiCall {
            val cursor = sessions.notificationCursor()
            val plan = planSync(api.notifications(unreadOnly = true, since = cursor).notifications, cursor)
            plan.show.forEach(poster::show)
            if (plan.cursor != null && plan.cursor != cursor) sessions.setNotificationCursor(plan.cursor)
            // What the notification is about should be there when it is tapped without a signal.
            if (plan.show.isNotEmpty()) inbox.refreshInbox()
        }
    }
}
