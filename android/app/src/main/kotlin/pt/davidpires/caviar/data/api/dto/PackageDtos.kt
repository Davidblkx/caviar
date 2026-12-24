package pt.davidpires.caviar.data.api.dto

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class PackageDto(
    val id: String,
    val description: String,
    val provider: String,
    @SerialName("tracking_id") val trackingId: String? = null,
    val url: String? = null,
    /** `ordered`, `shipped`, `in_transit`, `out_for_delivery`, `delivered` or `cancelled`. */
    val status: String,
    @SerialName("invoice_id") val invoiceId: String? = null,
    @SerialName("expected_delivery") val expectedDelivery: String? = null,
    @SerialName("delivered_at") val deliveredAt: String? = null,
    val notes: String? = null,
) {
    val isActive get() = status != "delivered" && status != "cancelled"
}

@Serializable
data class UpdatePackageStatusRequest(val status: String)
