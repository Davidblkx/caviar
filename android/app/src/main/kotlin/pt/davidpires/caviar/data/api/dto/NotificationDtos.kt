package pt.davidpires.caviar.data.api.dto

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class NotificationDto(
    val id: String,
    val title: String,
    val body: String,
    /** `info`, `warning`, `error` or `action`. */
    val severity: String = "info",
    /** `job`, `invoice`, `package` or `event`. */
    @SerialName("link_type") val linkType: String? = null,
    @SerialName("link_id") val linkId: String? = null,
    @SerialName("job_id") val jobId: String? = null,
    @SerialName("read_at") val readAt: String? = null,
    @SerialName("created_at") val createdAt: String,
)

@Serializable
data class NotificationListResponse(
    val notifications: List<NotificationDto>,
    @SerialName("unread_count") val unreadCount: Long,
)

@Serializable
data class MarkAllReadResponse(val updated: Long)

@Serializable
data class RegisterPushDeviceRequest(
    @SerialName("client_device_id") val clientDeviceId: String,
    @SerialName("device_name") val deviceName: String,
    val endpoint: String,
    val p256dh: String? = null,
    val auth: String? = null,
)

@Serializable
data class PushDeviceDto(
    val id: String,
    @SerialName("client_device_id") val clientDeviceId: String,
    @SerialName("device_name") val deviceName: String,
    @SerialName("endpoint_host") val endpointHost: String,
    @SerialName("last_error") val lastError: String? = null,
)
