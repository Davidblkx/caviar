package pt.davidpires.caviar.push

import android.content.Context
import android.os.Build
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import org.koin.core.component.KoinComponent
import org.koin.core.component.inject
import pt.davidpires.caviar.data.api.ApiException
import pt.davidpires.caviar.data.api.CaviarApi
import pt.davidpires.caviar.data.api.apiCall
import pt.davidpires.caviar.data.api.dto.RegisterPushDeviceRequest
import pt.davidpires.caviar.data.api.orThrow
import pt.davidpires.caviar.data.auth.SessionStore

/** Tries again later, unless the server refused the request itself. */
private fun CoroutineWorker.resultOf(result: Result<*>): androidx.work.ListenableWorker.Result {
    val error = result.exceptionOrNull() ?: return androidx.work.ListenableWorker.Result.success()
    val refused = error is ApiException && error.status in 400..499 && error.status != 429
    return if (refused || runAttemptCount >= 8) {
        androidx.work.ListenableWorker.Result.failure()
    } else {
        androidx.work.ListenableWorker.Result.retry()
    }
}

/** Shows new notifications, after a push message or every 15 minutes. */
class NotificationSyncWorker(context: Context, params: WorkerParameters) :
    CoroutineWorker(context, params), KoinComponent {
    private val sync: NotificationSync by inject()

    override suspend fun doWork(): Result = resultOf(sync.run())
}

/** Tells the server where to send this device's push messages. */
class RegisterPushEndpointWorker(context: Context, params: WorkerParameters) :
    CoroutineWorker(context, params), KoinComponent {
    private val api: CaviarApi by inject()
    private val sessions: SessionStore by inject()
    private val scheduler: PushScheduler by inject()

    override suspend fun doWork(): Result {
        val endpoint = sessions.pushEndpoint() ?: return Result.success()
        val session = sessions.current() ?: return Result.success()
        val body = RegisterPushDeviceRequest(
            clientDeviceId = sessions.clientDeviceId(),
            deviceName = "${Build.MANUFACTURER} ${Build.MODEL}",
            endpoint = endpoint.url,
            p256dh = endpoint.p256dh,
            auth = endpoint.auth,
        )
        val registered = apiCall { api.registerPushDevice(body) }
        registered.onSuccess {
            // Unpaired or paired with another server in the meantime.
            if (sessions.current()?.serverUrl != session.serverUrl) return Result.success()
            sessions.setPushDeviceId(it.id)
            scheduler.stopPolling()
            // Anything sent while there was no registration.
            scheduler.syncNow()
        }
        return resultOf(registered)
    }
}

/** Removes a push registration the distributor ended. */
class DeletePushDeviceWorker(context: Context, params: WorkerParameters) :
    CoroutineWorker(context, params), KoinComponent {
    private val api: CaviarApi by inject()

    override suspend fun doWork(): Result {
        val id = inputData.getString(DEVICE_ID) ?: return Result.failure()
        return resultOf(apiCall { api.deletePushDevice(id).orThrow() })
    }

    companion object {
        const val DEVICE_ID = "device_id"
    }
}
