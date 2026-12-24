package pt.davidpires.caviar.push

import android.content.Context
import android.content.pm.PackageManager
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import pt.davidpires.caviar.data.auth.PushEndpointInfo
import pt.davidpires.caviar.data.auth.SessionStore
import pt.davidpires.caviar.data.auth.StoredSession

/** An app that delivers push messages, e.g. Sunup or ntfy. */
data class Distributor(val packageName: String, val label: String)

data class PushStatus(
    val distributors: List<Distributor> = emptyList(),
    /** Package name of the one in use. */
    val selected: String? = null,
    /** The server sends push messages to this device. Otherwise the app polls. */
    val active: Boolean = false,
    val error: String? = null,
)

/** Chooses between push messages (UnifiedPush) and polling, and handles the push events. */
class PushCoordinator(
    private val context: Context,
    private val sessions: SessionStore,
    private val scheduler: PushScheduler,
    private val poster: NotificationPoster,
) {
    private data class Local(val distributors: List<Distributor>, val selected: String?, val error: String?)

    private val local = MutableStateFlow(Local(emptyList(), null, null))

    val status: Flow<PushStatus> = combine(local, sessions.pushDeviceIdFlow) { local, deviceId ->
        PushStatus(local.distributors, local.selected, deviceId != null && local.selected != null, local.error)
    }

    /** Looks for distributors again: one may have been installed or removed. */
    fun updateStatus() {
        val found = UnifiedPush.getDistributors(context).filter { it != context.packageName }
        local.value = Local(
            found.map { Distributor(it, label(it)) }.sortedBy { it.label },
            UnifiedPush.getSavedDistributor(context)?.takeIf { it in found },
            local.value.error,
        )
    }

    private fun label(packageName: String): String = try {
        val packages = context.packageManager
        packages.getApplicationLabel(packages.getApplicationInfo(packageName, 0)).toString()
    } catch (_: PackageManager.NameNotFoundException) {
        packageName
    }

    /** Called when the app opens and after pairing. */
    suspend fun start(session: StoredSession) {
        updateStatus()
        val status = local.value
        // With several distributors, the person chooses in the settings.
        val distributor = status.selected ?: status.distributors.singleOrNull()?.packageName
        if (!session.canWrite || distributor == null) {
            // Perhaps the distributor was uninstalled, which it cannot report.
            pushEnded()
            return
        }
        if (sessions.pushDeviceId() == null) scheduler.startPolling()
        // Also when registered: the server may have dropped an endpoint that stopped working.
        register(distributor)
    }

    /** Uses this distributor from now on. */
    suspend fun select(packageName: String) {
        if (packageName != local.value.selected) {
            UnifiedPush.unregister(context)
            sessions.clearPush()
        }
        scheduler.startPolling()
        register(packageName)
    }

    private fun register(packageName: String) {
        local.value = local.value.copy(error = null)
        UnifiedPush.saveDistributor(context, packageName)
        // The answer arrives in CaviarPushService.
        UnifiedPush.register(context, messageForDistributor = "Caviar notifications")
        updateStatus()
    }

    /** Called when disconnecting from the server. */
    fun stop() {
        UnifiedPush.unregister(context)
        scheduler.cancelAll()
        poster.cancelAll()
        local.value = local.value.copy(error = null)
        updateStatus()
    }

    // ------------------------------------------------------------ push events

    suspend fun onNewEndpoint(endpoint: PushEndpoint) {
        if (sessions.current()?.canWrite != true) return
        local.value = local.value.copy(error = null)
        val keys = endpoint.pubKeySet
        sessions.savePushEndpoint(PushEndpointInfo(endpoint.url, keys?.pubKey, keys?.auth))
        scheduler.registerEndpoint()
    }

    fun onMessage() = scheduler.syncNow()

    suspend fun onRegistrationFailed(reason: FailedReason) {
        val text = when (reason) {
            FailedReason.NETWORK -> "The push app has no connection"
            FailedReason.ACTION_REQUIRED -> "The push app needs your attention: open it"
            FailedReason.VAPID_REQUIRED -> "This push app needs a server key (VAPID), which Caviar does not support"
            FailedReason.INTERNAL_ERROR -> "The push app could not register"
        }
        local.value = local.value.copy(error = text)
        pushEnded()
    }

    suspend fun onUnregistered() = pushEnded()

    private suspend fun pushEnded() {
        sessions.pushDeviceId()?.let(scheduler::deleteDevice)
        sessions.clearPush()
        pollInstead()
    }

    suspend fun pollInstead() {
        if (sessions.current() != null) scheduler.startPolling()
    }
}
