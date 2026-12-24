package pt.davidpires.caviar.ui.navigation

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** What a notification or a link inside the app opens. */
sealed interface DeepLinkTarget {
    data class Notification(val id: String) : DeepLinkTarget
    data class Job(val id: String) : DeepLinkTarget
    data class Invoice(val id: String) : DeepLinkTarget
    data class Package(val id: String) : DeepLinkTarget
    data class Event(val id: String) : DeepLinkTarget
    data object Inbox : DeepLinkTarget

    companion object {
        const val EXTRA_LINK_TYPE = "link_type"
        const val EXTRA_LINK_ID = "link_id"
        const val EXTRA_NOTIFICATION_ID = "notification_id"

        /** `null` for an intent that is not from a notification. */
        fun fromExtras(linkType: String?, linkId: String?, notificationId: String?): DeepLinkTarget? =
            fromLink(linkType, linkId)
                ?: notificationId?.takeIf { it.isNotBlank() }?.let { Notification(it) }
                ?: Inbox.takeIf { linkType != null || linkId != null || notificationId != null }

        /** `null` when a link is missing, incomplete or of a kind this version does not know. */
        fun fromLink(linkType: String?, linkId: String?): DeepLinkTarget? {
            if (linkId.isNullOrBlank()) return null
            return when (linkType) {
                "job" -> Job(linkId)
                "invoice" -> Invoice(linkId)
                "package" -> Package(linkId)
                "event" -> Event(linkId)
                else -> null
            }
        }
    }
}

/** Keeps the latest target until the shell has opened it, even if that is after pairing. */
class DeepLinkBus {
    private val _target = MutableStateFlow<DeepLinkTarget?>(null)
    val target: StateFlow<DeepLinkTarget?> = _target

    fun open(target: DeepLinkTarget) {
        _target.value = target
    }

    fun consume(target: DeepLinkTarget) {
        _target.compareAndSet(target, null)
    }
}
