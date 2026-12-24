package pt.davidpires.caviar.push

import android.content.Context
import android.os.Build
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.workDataOf
import java.util.concurrent.TimeUnit

/** The background work behind notifications. */
class PushScheduler(context: Context) {
    private val work = WorkManager.getInstance(context)
    private val online = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()

    fun syncNow() {
        val request = OneTimeWorkRequestBuilder<NotificationSyncWorker>()
            .setConstraints(online)
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 15, TimeUnit.SECONDS)
            // Before Android 12, expedited work needs a foreground service notification.
            .apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                }
            }
            .build()
        // A message during a sync may be about something that sync did not see.
        work.enqueueUniqueWork(SYNC, ExistingWorkPolicy.APPEND_OR_REPLACE, request)
    }

    fun registerEndpoint() {
        // Registering again keeps the device's id, so a late deletion would undo it.
        work.cancelUniqueWork(DELETE)
        val request = OneTimeWorkRequestBuilder<RegisterPushEndpointWorker>().setConstraints(online).build()
        work.enqueueUniqueWork(REGISTER, ExistingWorkPolicy.REPLACE, request)
    }

    fun deleteDevice(id: String) {
        val request = OneTimeWorkRequestBuilder<DeletePushDeviceWorker>()
            .setConstraints(online)
            .setInputData(workDataOf(DeletePushDeviceWorker.DEVICE_ID to id))
            .build()
        work.enqueueUniqueWork(DELETE, ExistingWorkPolicy.REPLACE, request)
    }

    fun startPolling() {
        val request = PeriodicWorkRequestBuilder<NotificationSyncWorker>(15, TimeUnit.MINUTES)
            .setConstraints(online)
            .build()
        work.enqueueUniquePeriodicWork(POLL, ExistingPeriodicWorkPolicy.KEEP, request)
    }

    fun stopPolling() {
        work.cancelUniqueWork(POLL)
    }

    fun cancelAll() {
        listOf(SYNC, REGISTER, DELETE, POLL).forEach(work::cancelUniqueWork)
    }

    private companion object {
        const val SYNC = "notification-sync"
        const val REGISTER = "push-register"
        const val DELETE = "push-delete"
        const val POLL = "notification-poll"
    }
}
