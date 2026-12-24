package pt.davidpires.caviar.data

import java.io.File
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.JsonObject
import okhttp3.MultipartBody
import pt.davidpires.caviar.data.api.dto.*

// What the screens use. Flows read the offline copy; the other functions talk to the server
// and update the copy, which stays as it was when they fail.

data class SyncStatus(val refreshing: Boolean = false, val error: String? = null)

interface SyncState {
    val status: StateFlow<SyncStatus>
    suspend fun refreshAll(): Result<Unit>
}

interface JobActions {
    val jobs: Flow<List<JobSummaryDto>>

    /** The job with its prompt and trace; the offline copy when the server cannot be reached. */
    suspend fun loadJob(id: String): Result<Loaded<JobDetailDto>>
}

/** `stale`: from the offline copy. */
data class Loaded<T>(val value: T, val stale: Boolean)

interface InboxRepository : JobActions {
    val notifications: Flow<List<NotificationDto>>

    /** Prompts of the jobs waiting for a person, by job id. */
    val prompts: Flow<Map<String, UserPromptSpec>>
    suspend fun refreshInbox(): Result<Unit>
    suspend fun markRead(id: String): Result<Unit>
    suspend fun markAllRead(): Result<Unit>
    suspend fun deleteNotification(id: String): Result<Unit>
    suspend fun respond(jobId: String, payload: JsonObject): Result<Unit>
    suspend fun respondWithFiles(jobId: String, files: List<MultipartBody.Part>): Result<Unit>
}

interface JobsRepository : JobActions {
    val history: Flow<List<HistoryEntryDto>>
    suspend fun refreshJobs(): Result<Unit>
    suspend fun loadHistory(id: String): Result<Loaded<HistoryDetailDto>>
    suspend fun retry(id: String, mode: String): Result<Unit>
    suspend fun cancel(id: String): Result<Unit>
    suspend fun dismiss(id: String): Result<Unit>
}

data class FinanceMeta(
    val accounts: List<AccountDto> = emptyList(),
    val categories: List<CategoryDto> = emptyList(),
    val users: List<FinanceUserDto> = emptyList(),
)

interface FinanceRepository {
    val invoices: Flow<List<InvoiceDto>>
    val ledger: Flow<List<LedgerRowDto>>
    val budgets: Flow<List<BudgetStatusDto>>
    val financeMeta: Flow<FinanceMeta>
    suspend fun refreshFinance(): Result<Unit>
    suspend fun markInvoicePaid(id: String): Result<Unit>
    suspend fun payInvoice(id: String, request: PayInvoiceRequest): Result<Unit>
    suspend fun invoiceFile(fileId: String): Result<File>
}

interface PackagesRepository {
    val packages: Flow<List<PackageDto>>
    suspend fun refreshPackages(): Result<Unit>
    suspend fun markDelivered(id: String): Result<Unit>
}

/** `files`: ticket id → the ticket's file on this device. */
data class CachedEvent(val event: TicketEventDto, val files: Map<String, File>) {
    private val fileTickets get() = event.tickets.filter { it.kind == "file" }

    /** Every ticket file is on this device. */
    val offlineReady get() = fileTickets.isNotEmpty() && fileTickets.all { it.id in files }
}

interface EventsRepository {
    val events: Flow<List<CachedEvent>>
    suspend fun refreshEvents(): Result<Unit>
    suspend fun markAttended(id: String): Result<Unit>
    suspend fun ticketFile(ticket: EventTicketDto): Result<File>
}
