package pt.davidpires.caviar.push

import android.Manifest
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import java.time.Instant
import pt.davidpires.caviar.MainActivity
import pt.davidpires.caviar.R
import pt.davidpires.caviar.data.api.dto.NotificationDto
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget

/** Shows Caviar's notifications in Android's notification shade. */
class NotificationPoster(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)

    fun createChannels() {
        manager.createNotificationChannelsCompat(
            CHANNELS.values.map { (id, name, importance) ->
                NotificationChannelCompat.Builder(id, importance).setName(name).build()
            },
        )
    }

    fun show(notification: NotificationDto) {
        val allowed = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED
        if (!allowed) return
        val id = shadeId(notification.id)
        val open = Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(DeepLinkTarget.EXTRA_LINK_TYPE, notification.linkType)
            .putExtra(DeepLinkTarget.EXTRA_LINK_ID, notification.linkId)
            .putExtra(DeepLinkTarget.EXTRA_NOTIFICATION_ID, notification.id)
        val channel = CHANNELS[notification.severity] ?: CHANNELS.getValue("info")
        val urgent = channel.importance == NotificationManagerCompat.IMPORTANCE_HIGH
        val built = NotificationCompat.Builder(context, channel.id)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(notification.title)
            .setContentText(notification.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(notification.body))
            .setWhen(
                runCatching { Instant.parse(notification.createdAt).toEpochMilli() }
                    .getOrDefault(System.currentTimeMillis()),
            )
            .setShowWhen(true)
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .setPriority(if (urgent) NotificationCompat.PRIORITY_HIGH else NotificationCompat.PRIORITY_DEFAULT)
            .setContentIntent(
                PendingIntent.getActivity(
                    context,
                    id,
                    open,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
            .build()
        manager.notify(id, built)
    }

    fun cancel(notificationId: String) = manager.cancel(shadeId(notificationId))

    fun cancelAll() = manager.cancelAll()

    private data class Channel(val id: String, val name: String, val importance: Int)

    private companion object {
        /** The same notification always replaces itself. */
        fun shadeId(notificationId: String) = notificationId.hashCode()

        val CHANNELS = mapOf(
            "info" to Channel("caviar_info", "General", NotificationManagerCompat.IMPORTANCE_DEFAULT),
            "warning" to Channel("caviar_warning", "Warnings", NotificationManagerCompat.IMPORTANCE_DEFAULT),
            "error" to Channel("caviar_error", "Errors", NotificationManagerCompat.IMPORTANCE_HIGH),
            "action" to Channel("caviar_action", "Action required", NotificationManagerCompat.IMPORTANCE_HIGH),
        )
    }
}
