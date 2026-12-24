package pt.davidpires.caviar

import java.io.File
import java.io.IOException
import java.time.LocalDate
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import pt.davidpires.caviar.data.FinanceMeta
import pt.davidpires.caviar.data.FinanceRepository
import pt.davidpires.caviar.data.api.dto.AccountDto
import pt.davidpires.caviar.data.api.dto.BudgetStatusDto
import pt.davidpires.caviar.data.api.dto.InvoiceDto
import pt.davidpires.caviar.data.api.dto.InvoiceInput
import pt.davidpires.caviar.data.api.dto.LedgerRowDto
import pt.davidpires.caviar.data.api.dto.PayInvoiceRequest
import pt.davidpires.caviar.data.toPaidInput
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.finance.FinanceViewModel
import pt.davidpires.caviar.ui.finance.InvoiceFilter
import pt.davidpires.caviar.ui.finance.LedgerFilter
import pt.davidpires.caviar.ui.finance.PaymentForm
import pt.davidpires.caviar.ui.finance.canBePaid
import pt.davidpires.caviar.ui.finance.filtered

class FinanceViewModelTest {
    @get:Rule val main = MainDispatcherRule()

    private class FakeRepository : FinanceRepository {
        var answer: Result<Unit> = Result.success(Unit)
        val payments = mutableListOf<Pair<String, PayInvoiceRequest>>()
        override val invoices = MutableStateFlow(emptyList<InvoiceDto>())
        override val ledger = flowOf(emptyList<LedgerRowDto>())
        override val budgets = flowOf(emptyList<BudgetStatusDto>())
        override val financeMeta = flowOf(FinanceMeta())
        override suspend fun refreshFinance() = answer
        override suspend fun markInvoicePaid(id: String) = answer
        override suspend fun payInvoice(id: String, request: PayInvoiceRequest) = answer.also { payments += id to request }
        override suspend fun invoiceFile(fileId: String): Result<File> = Result.success(File(fileId))
    }

    private fun invoice(id: String, status: String, provider: String = "Water", reference: String? = null) = InvoiceDto(
        id = id, provider = provider, reference = reference, description = "d", amountCents = 1000, paidCents = 250,
        currency = "EUR", invoiceDate = "2026-07-01", dueDate = "2026-07-31", status = status, categoryId = "c",
        userId = "u", fileIds = listOf("f"),
    )

    private val invoices =
        listOf("undefined", "unpaid", "partially_paid", "paid", "overdue", "cancelled").map { invoice(it, it) }

    @Test
    fun `filters invoices`() {
        fun ids(filter: InvoiceFilter, query: String = "") = invoices.filtered(filter, query).map { it.id }
        assertEquals(invoices.map { it.id }, ids(InvoiceFilter.All))
        assertEquals(listOf("unpaid", "partially_paid", "overdue"), ids(InvoiceFilter.Open))
        assertEquals(listOf("paid"), ids(InvoiceFilter.Paid))
        assertEquals(listOf("undefined"), ids(InvoiceFilter.Undefined))
        assertTrue(ids(InvoiceFilter.All, "power").isEmpty())
        val other = invoice("x", "paid", "Power", "REF-1")
        assertEquals(listOf(other), (invoices + other).filtered(InvoiceFilter.All, " ref-1 "))
        assertEquals(setOf("paid", "cancelled"), invoices.filterNot { it.canBePaid }.map { it.id }.toSet())
    }

    @Test
    fun `filters the ledger`() {
        val rows = listOf("expense", "income", "transfer_out", "transfer_in").map {
            LedgerRowDto(id = it, kind = it, amountCents = 1, currency = "EUR", date = "2026-07-01", accountId = "a", merchant = "Shop")
        }
        assertEquals(listOf("transfer_out", "transfer_in"), rows.filtered(LedgerFilter.Transfers, "").map { it.id })
        assertEquals(listOf("expense"), rows.filtered(LedgerFilter.Expenses, "shop").map { it.id })
    }

    @Test
    fun `marking as paid keeps every other field`() {
        val expected = InvoiceInput("Water", "R", "d", 1000, "EUR", "2026-07-01", "2026-07-31", "c", "u", listOf("f"), "paid")
        assertEquals(expected, invoice("1", "unpaid", reference = "R").toPaidInput())
    }

    @Test
    fun `builds payments`() {
        val meta = FinanceMeta(accounts = listOf(AccountDto("a", "Main", currency = "EUR")))
        val form = PaymentForm.of(invoices[2], meta, LocalDate.of(2026, 7, 5))
        assertEquals(PayInvoiceRequest("a", 750, "2026-07-05", null, "expense"), form.toRequest().getOrThrow())
        val edited = form.copy(amount = "1,5", date = "", description = " x ", kind = "transfer_out")
        assertEquals(PayInvoiceRequest("a", 150, null, "x", "transfer_out"), edited.toRequest().getOrThrow())
        assertTrue(form.copy(accountId = "").toRequest().isFailure)
        assertTrue(form.copy(amount = "0").toRequest().isFailure)
    }

    @Test
    fun `the payment form stays open until it worked`() {
        val repository = FakeRepository()
        val viewModel = FinanceViewModel(repository, Messages())
        val form = PaymentForm("a", amount = "7.50", date = "2026-07-05")
        viewModel.startPayment("1")
        viewModel.pay(form.copy(amount = "x"))
        assertTrue(repository.payments.isEmpty())
        repository.answer = Result.failure(IOException())
        viewModel.pay(form)
        assertEquals("1", viewModel.paying.value)
        assertEquals("Could not reach the server", viewModel.paymentError.value)
        repository.answer = Result.success(Unit)
        viewModel.pay(form)
        assertNull(viewModel.paying.value)
        assertEquals(listOf("1", "1"), repository.payments.map { it.first })
        assertFalse(viewModel.busy.value)
    }
}
