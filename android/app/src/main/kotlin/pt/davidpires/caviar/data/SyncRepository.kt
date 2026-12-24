package pt.davidpires.caviar.data

import androidx.room.withTransaction
import java.io.File
import java.time.Instant
import java.time.LocalDate
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import okhttp3.MultipartBody
import pt.davidpires.caviar.data.api.ApiException
import pt.davidpires.caviar.data.api.CaviarApi
import pt.davidpires.caviar.data.api.CaviarJson
import pt.davidpires.caviar.data.api.NotPairedException
import pt.davidpires.caviar.data.api.apiCall
import pt.davidpires.caviar.data.api.dto.*
import pt.davidpires.caviar.data.api.orThrow
import pt.davidpires.caviar.data.api.userMessage
import pt.davidpires.caviar.data.auth.SessionStore
import pt.davidpires.caviar.data.local.*

private inline fun <reified T> encode(value: T): String = CaviarJson.encodeToString(value)

/** Rows written by an older version of the app may no longer decode. */
private inline fun <reified T> decode(json: String?): T? =
    json?.let { runCatching { CaviarJson.decodeFromString<T>(it) }.getOrNull() }

/** The prompt of a [JobDetailDto], skipping its trace and results, which can be large. */
@Serializable
private data class PromptOnly(@SerialName("waiting_prompt") val prompt: UserPromptSpec? = null)

/** Keeps the offline copy in step with the server. */
class SyncRepository(
    private val api: CaviarApi,
    private val db: CaviarDatabase,
    private val files: OfflineFileCache,
    private val sessions: SessionStore,
) : SyncState, InboxRepository, JobsRepository, FinanceRepository, PackagesRepository, EventsRepository {
    private val running = MutableStateFlow(0)
    private val _status = MutableStateFlow(SyncStatus())
    override val status: StateFlow<SyncStatus> = _status

    /** Held while the copy is written or wiped. */
    private val writes = Mutex()

    // ------------------------------------------------------------ plumbing

    /** Writes to the copy, unless the app was disconnected or paired again since [server]. */
    private suspend fun store(server: String, write: suspend () -> Unit) {
        writes.withLock {
            if (sessions.current()?.serverUrl != server) throw NotPairedException()
            db.withTransaction { write() }
        }
    }

    private suspend fun server(): String = sessions.current()?.serverUrl ?: throw NotPairedException()

    private suspend fun refresh(block: suspend (server: String) -> Unit): Result<Unit> {
        running.update { it + 1 }
        _status.update { it.copy(refreshing = true) }
        try {
            val result = apiCall { block(server()) }
            result.onSuccess { sessions.setLastSync(Instant.now().toString()) }
            _status.update { it.copy(error = result.exceptionOrNull()?.userMessage()) }
            return result
        } finally {
            running.update { it - 1 }
            _status.update { it.copy(refreshing = running.value > 0) }
        }
    }

    override suspend fun refreshAll(): Result<Unit> = coroutineScope {
        val results = listOf(
            async { refreshInbox() },
            async { refreshFinance() },
            async { refreshPackages() },
            async { refreshJobs() },
            async { refreshEvents() },
        ).awaitAll()
        val failure = results.firstNotNullOfOrNull { it.exceptionOrNull() }
        // A section that worked must not hide one that did not.
        _status.update { it.copy(error = failure?.userMessage()) }
        failure?.let { Result.failure(it) } ?: Result.success(Unit)
    }

    suspend fun clearAllLocalData() {
        writes.withLock {
            db.clearAllTables()
            files.clearCache()
        }
        _status.update { it.copy(error = null) }
    }

    /** Deletes downloaded files only; they can be downloaded again. */
    suspend fun clearFiles() {
        writes.withLock {
            files.clearCache()
            db.events().forgetTicketFiles()
        }
    }

    // ------------------------------------------------------------ notifications

    override val notifications: Flow<List<NotificationDto>> =
        db.notifications().observe().map { rows -> rows.mapNotNull { decode(it.json) } }

    private fun NotificationDto.row(position: Int) =
        CachedNotificationEntity(id, position, createdAt, readAt != null, encode(this))

    private suspend fun fetchNotifications(server: String) {
        val list = api.notifications().notifications
        store(server) {
            db.notifications().clear()
            db.notifications().insert(list.mapIndexed { i, n -> n.row(i) })
        }
    }

    override suspend fun refreshInbox() = refresh { server ->
        coroutineScope {
            val notifications = async { fetchNotifications(server) }
            fetchJobs(server)
            notifications.await()
        }
    }

    override suspend fun markRead(id: String) = apiCall {
        api.markNotificationRead(id)
        fetchNotifications(server())
    }

    override suspend fun markAllRead() = apiCall {
        api.markAllNotificationsRead()
        fetchNotifications(server())
    }

    override suspend fun deleteNotification(id: String) = apiCall {
        api.deleteNotification(id).orThrowUnlessGone()
        store(server()) { db.notifications().delete(id) }
    }

    private fun retrofit2.Response<Unit>.orThrowUnlessGone() {
        if (code() != 404) orThrow()
    }

    // ------------------------------------------------------------ jobs

    override val jobs: Flow<List<JobSummaryDto>> =
        db.jobs().observeJobs().map { rows -> rows.mapNotNull { decode(it.json) } }

    override val prompts: Flow<Map<String, UserPromptSpec>> = db.jobs().observeJobs().map { rows ->
        rows.filter { it.status == "waiting_user" }
            .mapNotNull { row -> decode<PromptOnly>(row.detailJson)?.prompt?.let { row.id to it } }
            .toMap()
    }

    override val history: Flow<List<HistoryEntryDto>> =
        db.jobs().observeHistory().map { rows -> rows.mapNotNull { decode(it.json) } }

    /** Also fetches the prompts of waiting jobs, so they can be read offline. */
    private suspend fun fetchJobs(server: String) {
        val list = api.jobs().jobs.filter { it.status != "debug_paused" }
        val prompts = coroutineScope {
            list.filter { it.status == "waiting_user" }.take(MAX_PROMPTS)
                .map { job -> async { apiCall { api.job(job.id) }.getOrNull() } }
                .awaitAll().filterNotNull().associateBy { it.job.id }
        }
        store(server) {
            val dao = db.jobs()
            val details = dao.jobs().associate { it.id to it.detailJson }
            dao.clearJobs()
            dao.insertJobs(
                list.mapIndexed { i, job ->
                    val detail = prompts[job.id]?.let { encodeDetail(it) } ?: details[job.id]
                    CachedJobEntity(job.id, i, job.status, encode(job), detail)
                },
            )
        }
    }

    override suspend fun refreshJobs() = refresh { server ->
        fetchJobs(server)
        val list = api.history()
        store(server) {
            val dao = db.jobs()
            val details = dao.history().associate { it.id to it.detailJson }
            dao.clearHistory()
            dao.insertHistory(
                list.mapIndexed { i, e -> CachedHistoryEntity(e.id, i, e.status, encode(e), details[e.id]) },
            )
        }
    }

    // SQLite rows over 2 MB cannot be read back, and traces and results can be that large.
    private fun encodeDetail(detail: JobDetailDto): String =
        encode(detail).takeIf { it.length < MAX_DETAIL } ?: encode(detail.copy(trace = JsonNull, results = JsonNull))

    private fun encodeDetail(detail: HistoryDetailDto): String =
        encode(detail).takeIf { it.length < MAX_DETAIL } ?: encode(detail.copy(trace = JsonNull, results = JsonNull))

    /** Falls back to the copy unless the server says the record does not exist. */
    private suspend fun <T> loadOr(cached: suspend () -> T?, load: suspend () -> T): Result<Loaded<T>> {
        val result = apiCall { load() }
        val error = result.exceptionOrNull() ?: return result.map { Loaded(it, stale = false) }
        if (error is ApiException && error.status == 404) return Result.failure(error)
        return cached()?.let { Result.success(Loaded(it, stale = true)) } ?: Result.failure(error)
    }

    override suspend fun loadJob(id: String) =
        loadOr({ decode<JobDetailDto>(db.jobs().job(id)?.detailJson) }) {
            val server = server()
            val detail = api.job(id)
            store(server) {
                val position = db.jobs().job(id)?.position ?: -1
                val row = CachedJobEntity(id, position, detail.job.status, encode(detail.job), encodeDetail(detail))
                db.jobs().insertJobs(listOf(row))
            }
            detail
        }

    override suspend fun loadHistory(id: String) =
        loadOr({ decode<HistoryDetailDto>(db.jobs().historyEntry(id)?.detailJson) }) {
            val server = server()
            val detail = api.historyEntry(id)
            store(server) {
                val old = db.jobs().historyEntry(id)
                if (old != null) db.jobs().insertHistory(listOf(old.copy(detailJson = encodeDetail(detail))))
            }
            detail
        }

    /** Runs a job action, then fetches the jobs again; only the action can fail it. */
    private suspend fun jobAction(action: suspend () -> Unit): Result<Unit> =
        apiCall { action() }.onSuccess { refreshJobs() }

    override suspend fun respond(jobId: String, payload: JsonObject) = jobAction { api.resumeJob(jobId, payload) }

    override suspend fun respondWithFiles(jobId: String, files: List<MultipartBody.Part>) =
        jobAction { api.resumeJobWithFiles(jobId, files) }

    override suspend fun retry(id: String, mode: String) = jobAction { api.retryJob(id, RetryJobRequest(mode)) }

    override suspend fun cancel(id: String) = jobAction { api.cancelJob(id).orThrow() }

    override suspend fun dismiss(id: String) = jobAction { api.dismissJob(id).orThrow() }

    // ------------------------------------------------------------ finance

    override val invoices: Flow<List<InvoiceDto>> =
        db.finance().observeInvoices().map { rows -> rows.mapNotNull { decode(it.json) } }

    override val ledger: Flow<List<LedgerRowDto>> =
        db.finance().observeLedger().map { rows -> rows.mapNotNull { decode(it.json) } }

    override val budgets: Flow<List<BudgetStatusDto>> =
        db.finance().observeBudgets().map { rows -> rows.mapNotNull { decode(it.json) } }

    override val financeMeta: Flow<FinanceMeta> = db.finance().observeMeta().map { rows ->
        val json = rows.associate { it.kind to it.json }
        FinanceMeta(
            accounts = decode(json["accounts"]) ?: emptyList(),
            categories = decode(json["categories"]) ?: emptyList(),
            users = decode(json["users"]) ?: emptyList(),
        )
    }

    override suspend fun refreshFinance() = refresh { server ->
        coroutineScope {
            val invoices = async { api.invoices() }
            val ledger = async { api.ledger() }
            val budgets = async { api.budgetStatus() }
            val accounts = async { api.accounts() }
            val categories = async { api.categories() }
            val users = async { api.financeUsers() }
            val invoiceRows = invoices.await().mapIndexed { i, x -> CachedInvoiceEntity(x.id, i, x.status, encode(x)) }
            val ledgerRows = ledger.await().mapIndexed { i, x -> CachedLedgerRowEntity(x.id, i, x.date, encode(x)) }
            val budgetRows = budgets.await().mapIndexed { i, x -> CachedBudgetStatusEntity(x.budget.id, i, encode(x)) }
            val meta = listOf(
                CachedFinanceMetaEntity("accounts", encode(accounts.await())),
                CachedFinanceMetaEntity("categories", encode(categories.await())),
                CachedFinanceMetaEntity("users", encode(users.await())),
            )
            store(server) {
                val dao = db.finance()
                dao.clearInvoices()
                dao.insertInvoices(invoiceRows)
                dao.clearLedger()
                dao.insertLedger(ledgerRows)
                dao.clearBudgets()
                dao.insertBudgets(budgetRows)
                dao.insertMeta(meta)
            }
        }
    }

    /** The update replaces every field, so it starts from the server's version, not the copy. */
    override suspend fun markInvoicePaid(id: String) =
        apiCall { api.updateInvoice(id, api.invoice(id).toPaidInput()) }.map { }.onSuccess { refreshFinance() }

    override suspend fun payInvoice(id: String, request: PayInvoiceRequest) =
        apiCall { api.payInvoice(id, request) }.map { }.onSuccess { refreshFinance() }

    override suspend fun invoiceFile(fileId: String) = apiCall { files.invoiceFile(fileId) }

    // ------------------------------------------------------------ packages

    override val packages: Flow<List<PackageDto>> =
        db.packages().observe().map { rows -> rows.mapNotNull { decode(it.json) } }

    override suspend fun refreshPackages() = refresh { server ->
        val rows = api.packages().mapIndexed { i, p -> CachedPackageEntity(p.id, i, p.status, encode(p)) }
        store(server) {
            db.packages().clear()
            db.packages().insert(rows)
        }
    }

    override suspend fun markDelivered(id: String) =
        apiCall { api.updatePackageStatus(id, UpdatePackageStatusRequest("delivered")) }.map { }
            .onSuccess { refreshPackages() }

    // ------------------------------------------------------------ events

    override val events: Flow<List<CachedEvent>> =
        combine(db.events().observeEvents(), db.events().observeTickets()) { events, tickets ->
            val byEvent = tickets.groupBy { it.eventId }
            events.mapNotNull { row ->
                val own = byEvent[row.id].orEmpty()
                decode<TicketEventDto>(row.json)?.let { event ->
                    CachedEvent(
                        event.copy(tickets = own.mapNotNull { decode(it.json) }),
                        own.mapNotNull { t -> t.localFilePath?.let { t.id to File(it) } }
                            .filter { it.second.exists() }.toMap(),
                    )
                }
            }
        }

    override suspend fun refreshEvents(): Result<Unit> {
        var fetched = emptyList<TicketEventDto>()
        val result = refresh { server ->
            fetched = api.events()
            val events = fetched.mapIndexed { i, e ->
                CachedEventEntity(e.id, i, e.status, encode(e.copy(tickets = emptyList())))
            }
            val tickets = fetched.flatMap { it.tickets }.map { t ->
                val file = t.fileId?.let { files.getCachedTicketFile(it) }
                CachedTicketEntity(t.id, t.eventId, t.position, encode(t), file?.path)
            }
            store(server) {
                val dao = db.events()
                dao.clearEvents()
                dao.insertEvents(events)
                dao.clearTickets()
                dao.insertTickets(tickets)
                files.retainTickets(fetched.flatMap { it.tickets }.mapNotNull { it.fileId }.toSet())
            }
        }
        if (result.isSuccess) prefetchTickets(fetched)
        return result
    }

    /** Downloads the tickets of coming events, so they open without a connection at the venue. */
    private suspend fun prefetchTickets(events: List<TicketEventDto>) {
        val yesterday = LocalDate.now().minusDays(1).toString()
        events.filter { it.status == "upcoming" && (it.endDate ?: it.eventDate) >= yesterday }
            .flatMap { it.tickets }
            .filter { it.kind == "file" && it.fileId != null && files.getCachedTicketFile(it.fileId) == null }
            // One failure (too large, deleted) must not stop the others.
            .forEach { downloadTicket(it, MAX_PREFETCH_BYTES) }
    }

    private suspend fun downloadTicket(ticket: EventTicketDto, maxBytes: Long): Result<File> = apiCall {
        val fileId = ticket.fileId ?: throw ApiException(404, "not_found", "The ticket's file was deleted")
        val server = server()
        val file = files.downloadTicketFile(fileId, ticket.fileName, ticket.fileMimeType, maxBytes)
        try {
            store(server) { db.events().setTicketFile(ticket.id, file.path) }
        } catch (e: NotPairedException) {
            file.delete()
            throw e
        }
        file
    }

    override suspend fun ticketFile(ticket: EventTicketDto): Result<File> {
        val cached = ticket.fileId?.let { files.getCachedTicketFile(it) }
        return cached?.let { Result.success(it) } ?: downloadTicket(ticket, Long.MAX_VALUE)
    }

    override suspend fun markAttended(id: String) =
        apiCall { api.updateEventStatus(id, UpdateTicketEventStatusRequest("attended")) }.map { }
            .onSuccess { refreshEvents() }

    private companion object {
        const val MAX_PROMPTS = 20
        const val MAX_DETAIL = 500_000
        const val MAX_PREFETCH_BYTES = 20L * 1024 * 1024
    }
}

/** The same invoice, marked as paid by hand. */
fun InvoiceDto.toPaidInput() = InvoiceInput(
    provider = provider,
    reference = reference,
    description = description,
    amountCents = amountCents,
    currency = currency,
    invoiceDate = invoiceDate,
    dueDate = dueDate,
    categoryId = categoryId,
    userId = userId,
    fileIds = fileIds,
    status = "paid",
)
