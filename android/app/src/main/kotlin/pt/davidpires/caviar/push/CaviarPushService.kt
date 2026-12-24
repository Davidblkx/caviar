package pt.davidpires.caviar.push

import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/** Placeholder until Task 06. */
class CaviarPushService : PushService() {
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) = Unit
    override fun onMessage(message: PushMessage, instance: String) = Unit
    override fun onRegistrationFailed(reason: FailedReason, instance: String) = Unit
    override fun onUnregistered(instance: String) = Unit
}
