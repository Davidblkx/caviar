package pt.davidpires.caviar.ui.finance

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.graphics.toColorInt
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import java.time.LocalDate
import kotlin.math.roundToInt
import org.koin.androidx.compose.koinViewModel
import pt.davidpires.caviar.data.api.dto.BudgetStatusDto
import pt.davidpires.caviar.data.api.dto.CategoryDto
import pt.davidpires.caviar.data.api.dto.InvoiceDto
import pt.davidpires.caviar.data.api.dto.LedgerRowDto
import pt.davidpires.caviar.ui.adaptive.CaviarListDetailScaffold
import pt.davidpires.caviar.ui.adaptive.EmptyState
import pt.davidpires.caviar.ui.common.ChoiceChips
import pt.davidpires.caviar.ui.common.ConfirmDialog
import pt.davidpires.caviar.ui.common.DateInput
import pt.davidpires.caviar.ui.common.DetailColumn
import pt.davidpires.caviar.ui.common.ErrorBox
import pt.davidpires.caviar.ui.common.FileViewer
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.GateHint
import pt.davidpires.caviar.ui.common.LabeledValue
import pt.davidpires.caviar.ui.common.ListPane
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.common.SearchInput
import pt.davidpires.caviar.ui.common.SecondaryText
import pt.davidpires.caviar.ui.common.SelectInput
import pt.davidpires.caviar.ui.common.SelectableRow
import pt.davidpires.caviar.ui.common.StatusChip
import pt.davidpires.caviar.ui.common.statusLabel
import pt.davidpires.caviar.ui.theme.LocalStatusColors

private enum class FinanceSection { Invoices, Ledger, Budgets }

/** Selection keys: an invoice's id as it is (links use it), a ledger row's with this prefix. */
private const val LEDGER = "ledger:"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FinanceScreen(selected: String?, onSelect: (String?) -> Unit, viewModel: FinanceViewModel = koinViewModel()) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val file by viewModel.openFile.collectAsStateWithLifecycle()
    var section by rememberSaveable { mutableStateOf(FinanceSection.Invoices) }
    LaunchedEffect(selected) {
        if (selected != null) {
            section = if (selected.startsWith(LEDGER)) FinanceSection.Ledger else FinanceSection.Invoices
        }
    }
    Column {
        PrimaryTabRow(section.ordinal) {
            FinanceSection.entries.forEach {
                Tab(
                    section == it,
                    onClick = {
                        if (section != it) onSelect(null)
                        section = it
                    },
                    text = { Text(it.name) },
                )
            }
        }
        when (section) {
            FinanceSection.Invoices -> Invoices(state, selected, onSelect, viewModel)
            FinanceSection.Ledger -> Ledger(state, selected, onSelect, viewModel)
            FinanceSection.Budgets -> Budgets(state.budgets, viewModel)
        }
    }
    file?.let { FileViewer(it, "Invoice file", viewModel.messages, viewModel::closeFile) }
}

// ---------------------------------------------------------------- invoices

@Composable
private fun Invoices(state: FinanceState, selected: String?, onSelect: (String?) -> Unit, viewModel: FinanceViewModel) {
    var filter by rememberSaveable { mutableStateOf(InvoiceFilter.All) }
    var query by rememberSaveable { mutableStateOf("") }
    val refreshing by viewModel.refreshing.collectAsStateWithLifecycle()
    val invoice = state.invoices?.find { it.id == selected }
    LaunchedEffect(selected, invoice == null) {
        // Opened from a link while the list was filtered.
        if (invoice != null && listOf(invoice).filtered(filter, query).isEmpty()) {
            filter = InvoiceFilter.All
            query = ""
        }
    }
    CaviarListDetailScaffold(
        selectedKey = invoice?.id,
        onBack = { onSelect(null) },
        emptyDetailText = "Choose an invoice",
        list = {
            ListPane(
                state.invoices?.filtered(filter, query),
                key = { it.id },
                emptyText = if (state.invoices?.isEmpty() == true) "There are no invoices yet" else "No invoice matches",
                refreshing = refreshing,
                onRefresh = viewModel::refresh,
                filters = {
                    SearchInput(query, "Provider or reference") { query = it }
                    ChoiceChips(InvoiceFilter.entries, filter, { it.label }) { filter = it }
                },
            ) { InvoiceRow(it, state.category(it.categoryId), selected == it.id) { onSelect(it.id) } }
        },
        detail = invoice?.let { { InvoiceDetail(it, state, onSelect, viewModel) } },
    )
}

@Composable
private fun CategoryLabel(category: CategoryDto?) {
    if (category == null) return
    val color = category.color
        ?.let { runCatching { Color(it.toColorInt()) }.getOrNull() }
        ?: LocalStatusColors.current.neutral
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).background(color, CircleShape))
        SecondaryText(category.name, maxLines = 1)
    }
}

/** A name on the left and an amount on the right. */
@Composable
private fun AmountLine(name: String, amount: String, color: Color = Color.Unspecified) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(amount, fontWeight = FontWeight.SemiBold, color = color, maxLines = 1)
    }
}

@Composable
private fun InvoiceRow(invoice: InvoiceDto, category: CategoryDto?, selected: Boolean, onClick: () -> Unit) {
    SelectableRow(selected, onClick) {
        AmountLine(invoice.provider, Formatters.cents(invoice.amountCents, invoice.currency))
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                SecondaryText(
                    listOfNotNull("Due ${Formatters.date(invoice.dueDate)}", invoice.reference).joinToString(" · "),
                    maxLines = 1,
                )
                CategoryLabel(category)
            }
            StatusChip(invoice.status)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun InvoiceDetail(
    invoice: InvoiceDto,
    state: FinanceState,
    onSelect: (String?) -> Unit,
    viewModel: FinanceViewModel,
) {
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val paying by viewModel.paying.collectAsStateWithLifecycle()
    val gate = LocalActionGate.current
    var confirming by rememberSaveable(invoice.id) { mutableStateOf(false) }
    fun money(cents: Long) = Formatters.cents(cents, invoice.currency)
    DetailColumn {
        SelectionContainer { Text(invoice.provider, style = MaterialTheme.typography.headlineSmall) }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(money(invoice.amountCents), style = MaterialTheme.typography.titleLarge)
            StatusChip(invoice.status)
        }
        if (invoice.status == "partially_paid" && invoice.amountCents > 0) {
            LinearProgressIndicator(
                { (invoice.paidCents.toFloat() / invoice.amountCents).coerceIn(0f, 1f) },
                Modifier.fillMaxWidth(),
            )
            SecondaryText("${money(invoice.paidCents)} paid, ${money(invoice.remainingCents)} left")
        }
        if (invoice.canBePaid) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Button({ viewModel.startPayment(invoice.id) }, enabled = gate.enabled && !busy) {
                    Text("Pay from account…")
                }
                // The server works out the status of an invoice with payments by itself.
                if (invoice.allocations.isEmpty()) {
                    OutlinedButton({ confirming = true }, enabled = gate.enabled && !busy) { Text("Mark as paid") }
                }
            }
            GateHint("pay this")
        }
        LabeledValue("Due", Formatters.date(invoice.dueDate))
        LabeledValue("Invoice date", Formatters.date(invoice.invoiceDate))
        LabeledValue("Paid on", invoice.paidAt?.let(Formatters::dateTime))
        LabeledValue("Reference", invoice.reference)
        LabeledValue("Category", state.category(invoice.categoryId)?.name)
        LabeledValue("Person", state.user(invoice.userId))
        LabeledValue("Description", invoice.description)
        if (invoice.fileIds.isNotEmpty()) {
            Text("Files", style = MaterialTheme.typography.titleMedium)
            invoice.fileIds.forEachIndexed { index, id ->
                OutlinedButton({ viewModel.openInvoiceFile(id) }, enabled = !busy) {
                    Icon(Icons.Outlined.Description, contentDescription = null, Modifier.size(18.dp))
                    val name = if (invoice.fileIds.size == 1) "View file" else "View file ${index + 1}"
                    Text(name, Modifier.padding(start = 8.dp))
                }
            }
        }
        if (invoice.allocations.isNotEmpty()) {
            Text("Payments", style = MaterialTheme.typography.titleMedium)
            invoice.allocations.forEach { payment ->
                OutlinedCard({ onSelect(LEDGER + payment.ledgerRowId) }, Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp)) {
                        AmountLine(payment.description.ifBlank { "Payment" }, money(payment.allocatedCents))
                        SecondaryText(Formatters.date(payment.date))
                    }
                }
            }
        }
    }
    if (confirming) {
        ConfirmDialog(
            "Mark as paid?",
            "${invoice.provider}, ${money(invoice.amountCents)}. No payment is added to the ledger.",
            "Mark as paid",
            onDismiss = { confirming = false },
        ) { viewModel.markPaid(invoice.id) }
    }
    if (paying == invoice.id) PaymentSheet(invoice, state, viewModel)
}

private val PaymentFormSaver = listSaver<PaymentForm, String>(
    save = { listOf(it.accountId, it.kind, it.amount, it.date, it.description) },
    restore = { PaymentForm(it[0], it[1], it[2], it[3], it[4]) },
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PaymentSheet(invoice: InvoiceDto, state: FinanceState, viewModel: FinanceViewModel) {
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val error by viewModel.paymentError.collectAsStateWithLifecycle()
    var form by rememberSaveable(invoice.id, stateSaver = PaymentFormSaver) {
        mutableStateOf(PaymentForm.of(invoice, state.meta, LocalDate.now()))
    }
    ModalBottomSheet(viewModel::closePayment, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).imePadding().padding(horizontal = 20.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Pay ${invoice.provider}", style = MaterialTheme.typography.titleLarge)
            error?.let { ErrorBox(it) }
            SelectInput(
                "Account",
                form.accountId,
                state.meta.accounts.map { it.id to "${it.name} (${it.currency})" },
                error = null,
            ) { form = form.copy(accountId = it) }
            ChoiceChips(listOf("expense", "transfer_out"), form.kind, ::statusLabel, inset = 0.dp) { form = form.copy(kind = it) }
            OutlinedTextField(
                form.amount,
                { form = form.copy(amount = it) },
                Modifier.fillMaxWidth(),
                label = { Text("Amount (${invoice.currency})") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            )
            DateInput("Date", form.date, withTime = false, error = null) { form = form.copy(date = it) }
            OutlinedTextField(
                form.description,
                { form = form.copy(description = it) },
                Modifier.fillMaxWidth(),
                label = { Text("Description (optional)") },
            )
            Row(Modifier.padding(bottom = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Button({ viewModel.pay(form) }, enabled = !busy) { Text("Record payment") }
                TextButton(viewModel::closePayment) { Text("Cancel") }
            }
        }
    }
}

// ---------------------------------------------------------------- ledger

private fun LedgerRowDto.signedAmount(): String {
    val incoming = kind == "income" || kind == "transfer_in"
    return (if (incoming) "+" else "-") + Formatters.cents(amountCents, currency)
}

@Composable
private fun LedgerRowDto.amountColor(): Color =
    if (kind == "income") LocalStatusColors.current.good else Color.Unspecified

private val LedgerRowDto.title get() = merchant?.ifBlank { null } ?: description.ifBlank { statusLabel(kind) }

@Composable
private fun Ledger(state: FinanceState, selected: String?, onSelect: (String?) -> Unit, viewModel: FinanceViewModel) {
    var filter by rememberSaveable { mutableStateOf(LedgerFilter.All) }
    var query by rememberSaveable { mutableStateOf("") }
    val refreshing by viewModel.refreshing.collectAsStateWithLifecycle()
    val row = state.ledger?.find { LEDGER + it.id == selected }
    LaunchedEffect(selected, row == null) {
        // Opened from an invoice's linked payment while the list was filtered.
        if (row != null && listOf(row).filtered(filter, query).isEmpty()) {
            filter = LedgerFilter.All
            query = ""
        }
    }
    CaviarListDetailScaffold(
        selectedKey = row?.id,
        onBack = { onSelect(null) },
        emptyDetailText = "Choose an entry",
        list = {
            ListPane(
                state.ledger?.filtered(filter, query),
                key = { it.id },
                emptyText = if (state.ledger?.isEmpty() == true) "The ledger is empty" else "No entry matches",
                refreshing = refreshing,
                onRefresh = viewModel::refresh,
                filters = {
                    SearchInput(query, "Merchant or description") { query = it }
                    ChoiceChips(LedgerFilter.entries, filter, { it.label }) { filter = it }
                },
            ) { entry ->
                SelectableRow(entry.id == row?.id, { onSelect(LEDGER + entry.id) }) {
                    AmountLine(entry.title, entry.signedAmount(), entry.amountColor())
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            SecondaryText(
                                listOfNotNull(Formatters.date(entry.date), state.account(entry.accountId)).joinToString(" · "),
                                maxLines = 1,
                            )
                            CategoryLabel(state.category(entry.categoryId))
                        }
                        StatusChip(entry.kind)
                    }
                }
            }
        },
        detail = row?.let { { LedgerDetail(it, state) } },
    )
}

@Composable
private fun LedgerDetail(row: LedgerRowDto, state: FinanceState) {
    DetailColumn {
        SelectionContainer { Text(row.title, style = MaterialTheme.typography.headlineSmall) }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(row.signedAmount(), style = MaterialTheme.typography.titleLarge, color = row.amountColor())
            StatusChip(row.kind)
        }
        if (row.excludedFromBudget) SecondaryText("Not counted in budgets")
        LabeledValue("Date", Formatters.date(row.date))
        LabeledValue("Account", state.account(row.accountId))
        LabeledValue("Merchant", row.merchant)
        LabeledValue("Description", row.description)
        LabeledValue("Category", state.category(row.categoryId)?.name)
        LabeledValue("Person", state.user(row.userId))
        LabeledValue("Paid invoices", if (row.allocatedCents == 0L) null else Formatters.cents(row.allocatedCents, row.currency))
        LabeledValue("Notes", row.notes)
        LabeledValue("Fingerprint", row.externalFingerprint)
    }
}

// ---------------------------------------------------------------- budgets

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Budgets(budgets: List<BudgetStatusDto>?, viewModel: FinanceViewModel) {
    val refreshing by viewModel.refreshing.collectAsStateWithLifecycle()
    PullToRefreshBox(refreshing, viewModel::refresh, Modifier.fillMaxSize()) {
        LazyVerticalGrid(
            GridCells.Adaptive(260.dp),
            Modifier.fillMaxSize().padding(horizontal = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(24.dp),
        ) {
            items(budgets.orEmpty(), { it.budget.id }) { BudgetCard(it) }
            if (budgets?.isEmpty() == true) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    EmptyState("There are no budgets yet", Modifier.padding(top = 64.dp))
                }
            }
        }
    }
}

@Composable
private fun BudgetCard(status: BudgetStatusDto) {
    val colors = LocalStatusColors.current
    val color = when {
        status.percentUsed > 100 -> colors.bad
        status.percentUsed >= 80 -> colors.warning
        else -> colors.good
    }
    fun money(cents: Long) = Formatters.cents(cents, status.budget.currency)
    OutlinedCard(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(status.budget.name, style = MaterialTheme.typography.titleMedium)
            SecondaryText(
                "${statusLabel(status.budget.frequency)} · ${Formatters.date(status.periodStart)} – " +
                    Formatters.date(status.periodEnd),
            )
            LinearProgressIndicator(
                { (status.percentUsed / 100).toFloat().coerceIn(0f, 1f) },
                Modifier.fillMaxWidth(),
                color = color,
                drawStopIndicator = {},
            )
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("${money(status.spentCents)} of ${money(status.budget.amountCents)}", Modifier.weight(1f))
                Text("${status.percentUsed.roundToInt()}%", color = color, fontWeight = FontWeight.SemiBold)
            }
            // The server reports 0 left once the budget is exceeded.
            val over = status.spentCents - status.budget.amountCents
            SecondaryText(if (over > 0) "${money(over)} over the limit" else "${money(status.remainingCents)} left")
        }
    }
}
