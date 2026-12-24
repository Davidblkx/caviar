package pt.davidpires.caviar.data.api.dto

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Money is always whole cents.

@Serializable
data class InvoiceDto(
    val id: String,
    val provider: String,
    val reference: String? = null,
    val description: String? = null,
    @SerialName("amount_cents") val amountCents: Long,
    @SerialName("paid_cents") val paidCents: Long = 0,
    val currency: String,
    @SerialName("invoice_date") val invoiceDate: String,
    @SerialName("due_date") val dueDate: String,
    @SerialName("paid_at") val paidAt: String? = null,
    /** `undefined`, `unpaid`, `partially_paid`, `paid`, `overdue` or `cancelled`. */
    val status: String,
    @SerialName("category_id") val categoryId: String? = null,
    @SerialName("user_id") val userId: String? = null,
    @SerialName("file_ids") val fileIds: List<String> = emptyList(),
    val allocations: List<InvoiceAllocationDto> = emptyList(),
)

@Serializable
data class InvoiceAllocationDto(
    @SerialName("ledger_row_id") val ledgerRowId: String,
    @SerialName("allocated_cents") val allocatedCents: Long,
    val date: String,
    val description: String = "",
)

/** Replaces every field of an invoice. */
@Serializable
data class InvoiceInput(
    val provider: String,
    val reference: String?,
    val description: String?,
    @SerialName("amount_cents") val amountCents: Long,
    val currency: String,
    @SerialName("invoice_date") val invoiceDate: String,
    @SerialName("due_date") val dueDate: String,
    @SerialName("category_id") val categoryId: String?,
    @SerialName("user_id") val userId: String?,
    @SerialName("file_ids") val fileIds: List<String>,
    val status: String?,
)

@Serializable
data class PayInvoiceRequest(
    @SerialName("account_id") val accountId: String,
    /** `null`: what is left to pay. */
    @SerialName("amount_cents") val amountCents: Long? = null,
    /** `null`: today. */
    val date: String? = null,
    val description: String? = null,
    /** `expense` or `transfer_out`. */
    val kind: String? = null,
)

@Serializable
data class PayInvoiceResponse(
    val invoice: InvoiceDto,
    @SerialName("ledger_row") val ledgerRow: LedgerRowDto,
)

@Serializable
data class LedgerRowDto(
    val id: String,
    /** `expense`, `income`, `transfer_out` or `transfer_in`. */
    val kind: String,
    @SerialName("amount_cents") val amountCents: Long,
    @SerialName("allocated_cents") val allocatedCents: Long = 0,
    val currency: String,
    val date: String,
    val description: String = "",
    val merchant: String? = null,
    val notes: String? = null,
    @SerialName("account_id") val accountId: String,
    @SerialName("category_id") val categoryId: String? = null,
    @SerialName("user_id") val userId: String? = null,
    @SerialName("external_fingerprint") val externalFingerprint: String? = null,
    @SerialName("excluded_from_budget") val excludedFromBudget: Boolean = false,
)

@Serializable
data class BudgetDto(
    val id: String,
    val name: String,
    @SerialName("amount_cents") val amountCents: Long,
    val currency: String,
    /** `daily`, `weekly`, `monthly` or `yearly`. */
    val frequency: String,
)

@Serializable
data class BudgetStatusDto(
    val budget: BudgetDto,
    @SerialName("period_start") val periodStart: String,
    @SerialName("period_end") val periodEnd: String,
    @SerialName("spent_cents") val spentCents: Long,
    @SerialName("remaining_cents") val remainingCents: Long,
    @SerialName("percent_used") val percentUsed: Double,
)

@Serializable
data class AccountDto(
    val id: String,
    val name: String,
    val bank: String = "",
    val currency: String,
)

@Serializable
data class CategoryDto(val id: String, val name: String, val color: String? = null)

@Serializable
data class FinanceUserDto(val id: String, val name: String)
