package pt.davidpires.caviar.push

import kotlinx.coroutines.runBlocking
import org.koin.android.ext.android.inject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/**
 * Receives push events, also when the app is closed. The service may be stopped as soon as a
 * callback returns, so each one saves its state first and leaves network access to workers.
 */
class CaviarPushService : PushService() {
    private val coordinator: PushCoordinator by inject()

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) =
        runBlocking { coordinator.onNewEndpoint(endpoint) }

    /** The message only says that there is something new, so its content is not needed. */
    override fun onMessage(message: PushMessage, instance: String) = coordinator.onMessage()

    override fun onRegistrationFailed(reason: FailedReason, instance: String) =
        runBlocking { coordinator.onRegistrationFailed(reason) }

    override fun onUnregistered(instance: String) = runBlocking { coordinator.onUnregistered() }

    override fun onTempUnavailable(instance: String) = runBlocking { coordinator.pollInstead() }
}
