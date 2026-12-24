package pt.davidpires.caviar.ui.finance

import androidx.lifecycle.viewModelScope
import java.time.LocalDate
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import pt.davidpires.caviar.data.FinanceMeta
import pt.davidpires.caviar.data.FinanceRepository
import pt.davidpires.caviar.data.api.dto.BudgetStatusDto
import pt.davidpires.caviar.data.api.dto.InvoiceDto
import pt.davidpires.caviar.data.api.dto.LedgerRowDto
import pt.davidpires.caviar.data.api.dto.PayInvoiceRequest
import pt.davidpires.caviar.data.api.userMessage
import pt.davidpires.caviar.ui.common.ActionViewModel
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.common.matchesSearch

enum class InvoiceFilter(val label: String) {
    All("All"),
    Open("Unpaid / Overdue"),
    Paid("Paid"),
    Undefined("Undefined"),
    ;

    fun matches(invoice: InvoiceDto): Boolean = when (this) {
        All -> true
        Open -> invoice.status in setOf("unpaid", "overdue", "partially_paid")
        Paid -> invoice.status == "paid"
        Undefined -> invoice.status == "undefined"
    }
}

enum class LedgerFilter(val label: String) {
    All("All"),
    Expenses("Expenses"),
    Income("Income"),
    Transfers("Transfers"),
    ;

    fun matches(row: LedgerRowDto): Boolean = when (this) {
        All -> true
        Expenses -> row.kind == "expense"
        Income -> row.kind == "income"
        Transfers -> row.kind.startsWith("transfer")
    }
}

fun List<InvoiceDto>.filtered(filter: InvoiceFilter, query: String) =
    filter { filter.matches(it) && matchesSearch(query, it.provider, it.reference) }

fun List<LedgerRowDto>.filtered(filter: LedgerFilter, query: String) =
    filter { filter.matches(it) && matchesSearch(query, it.merchant, it.description) }

val InvoiceDto.remainingCents get() = (amountCents - paidCents).coerceAtLeast(0)
val InvoiceDto.canBePaid get() = status != "paid" && status != "cancelled"

/** What the "Pay from account" form holds. */
data class PaymentForm(
    val accountId: String = "",
    val kind: String = "expense",
    val amount: String,
    val date: String,
    val description: String = "",
) {
    /** The request, or what is wrong with the form. */
    fun toRequest(): Result<PayInvoiceRequest> {
        val cents = Formatters.parseCents(amount)
        val problem = when {
            accountId.isEmpty() -> "Choose an account"
            cents == null || cents == 0L -> "Enter an amount, such as 12.50"
            else -> return Result.success(
                PayInvoiceRequest(accountId, cents, date.ifEmpty { null }, description.trim().ifEmpty { null }, kind),
            )
        }
        return Result.failure(IllegalArgumentException(problem))
    }

    companion object {
        fun of(invoice: InvoiceDto, meta: FinanceMeta, today: LocalDate) = PaymentForm(
            accountId = meta.accounts.singleOrNull()?.id.orEmpty(),
            amount = java.math.BigDecimal.valueOf(invoice.remainingCents, 2).toPlainString(),
            date = today.toString(),
        )
    }
}

/** `null` lists: not read from the offline copy yet. */
data class FinanceState(
    val invoices: List<InvoiceDto>? = null,
    val ledger: List<LedgerRowDto>? = null,
    val budgets: List<BudgetStatusDto>? = null,
    val meta: FinanceMeta = FinanceMeta(),
) {
    fun category(id: String?) = meta.categories.find { it.id == id }
    fun account(id: String?) = meta.accounts.find { it.id == id }?.name
    fun user(id: String?) = meta.users.find { it.id == id }?.name
}

class FinanceViewModel(private val repository: FinanceRepository, messages: Messages) : ActionViewModel(messages) {
    val state: StateFlow<FinanceState> =
        combine(repository.invoices, repository.ledger, repository.budgets, repository.financeMeta, ::FinanceState)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), FinanceState())

    /** Id of the invoice being paid in the form. */
    private val _paying = MutableStateFlow<String?>(null)
    val paying: StateFlow<String?> = _paying
    private val _paymentError = MutableStateFlow<String?>(null)
    val paymentError: StateFlow<String?> = _paymentError

    override suspend fun load() = repository.refreshFinance()

    fun openInvoiceFile(fileId: String) = openFile { repository.invoiceFile(fileId) }

    fun markPaid(id: String) = act("Marked as paid") { repository.markInvoicePaid(id) }

    fun startPayment(id: String) {
        _paymentError.value = null
        _paying.value = id
    }

    fun closePayment() {
        _paying.value = null
    }

    /** The form stays open, with the reason, until the payment worked. */
    fun pay(form: PaymentForm) {
        val id = paying.value ?: return
        val request = form.toRequest().getOrElse {
            _paymentError.value = it.message
            return
        }
        _paymentError.value = null
        act(null) {
            val result = repository.payInvoice(id, request)
            result.fold(
                {
                    _paying.value = null
                    messages.show("Payment recorded")
                },
                { _paymentError.value = it.userMessage() },
            )
            Result.success(Unit)
        }
    }
}
