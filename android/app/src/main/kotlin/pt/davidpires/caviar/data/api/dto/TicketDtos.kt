package pt.davidpires.caviar.data.api.dto

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class TicketEventDto(
    val id: String,
    val title: String,
    /** `concert`, `festival`, `cinema`, `theater`, `sports`, `travel`, `conference` or `other`. */
    val category: String,
    /** `upcoming`, `attended` or `cancelled`. */
    val status: String,
    @SerialName("event_date") val eventDate: String,
    @SerialName("start_time") val startTime: String? = null,
    @SerialName("end_date") val endDate: String? = null,
    @SerialName("end_time") val endTime: String? = null,
    val location: String? = null,
    val url: String? = null,
    val notes: String? = null,
    @SerialName("invoice_id") val invoiceId: String? = null,
    val tickets: List<EventTicketDto> = emptyList(),
)

@Serializable
data class EventTicketDto(
    val id: String,
    @SerialName("event_id") val eventId: String,
    /** `file`, `qr` or `link`. */
    val kind: String,
    val label: String = "",
    val seat: String? = null,
    @SerialName("file_id") val fileId: String? = null,
    @SerialName("file_name") val fileName: String? = null,
    @SerialName("file_mime_type") val fileMimeType: String? = null,
    @SerialName("qr_content") val qrContent: String? = null,
    val url: String? = null,
    val position: Long = 0,
)

@Serializable
data class UpdateTicketEventStatusRequest(val status: String)
