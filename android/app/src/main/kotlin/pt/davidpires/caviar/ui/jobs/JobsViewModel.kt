package pt.davidpires.caviar.ui.jobs

import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import pt.davidpires.caviar.data.JobsRepository
import pt.davidpires.caviar.data.api.ApiException
import pt.davidpires.caviar.data.api.dto.HistoryEntryDto
import pt.davidpires.caviar.data.api.dto.JobSummaryDto
import pt.davidpires.caviar.data.api.userMessage
import pt.davidpires.caviar.ui.common.ActionViewModel
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget

/** A job of the queue or of the history, which share ids: a job moves to the history when it ends. */
data class JobItem(
    val id: String,
    val workflowName: String,
    val status: String,
    val live: Boolean,
    val triggerKind: String,
    val triggerSource: String,
    val error: String?,
    val startedAt: String,
    /** Last change of a live job, end of an archived one. */
    val changedAt: String,
    val attempt: Int = 0,
    val currentNode: String? = null,
    val nextRunAt: String? = null,
)

fun JobSummaryDto.toItem() = JobItem(
    id, workflowName, status, live = true, triggerKind, triggerSource, lastError, createdAt, updatedAt, attempt,
    currentNodeId.ifEmpty { null }, nextRunAt,
)

fun HistoryEntryDto.toItem() =
    JobItem(id, workflowName, status, live = false, triggerKind, triggerSource, lastError, startedAt, finishedAt)

/** Live jobs, then the history. */
fun mergeJobs(live: List<JobSummaryDto>, history: List<HistoryEntryDto>): List<JobItem> {
    val archived = history.map { it.id }.toSet()
    return live.filterNot { it.id in archived }.map { it.toItem() } + history.map { it.toItem() }
}

enum class JobFilter(val label: String) {
    All("All"),
    Errors("Errors"),
    Active("Active / Waiting"),
    Completed("Completed"),
    ;

    fun matches(item: JobItem): Boolean = when (this) {
        All -> true
        Errors -> item.status == "failed"
        Active -> item.live && item.status != "failed"
        Completed -> item.status == "completed"
    }
}

data class JobDetailState(
    val id: String,
    val item: JobItem? = null,
    val steps: List<TraceItem> = emptyList(),
    val error: String? = null,
)

class JobsViewModel(
    private val repository: JobsRepository,
    private val links: DeepLinkBus,
    messages: Messages,
) : ActionViewModel(messages) {
    /** `null` until read from the offline copy. */
    val jobs: StateFlow<List<JobItem>?> = combine(repository.jobs, repository.history, ::mergeJobs)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), null)

    private val _detail = MutableStateFlow<JobDetailState?>(null)
    val detail: StateFlow<JobDetailState?> = _detail
    private var loading: Job? = null

    override suspend fun load() = repository.refreshJobs()

    /** Loads a job wherever it is; it may have ended since the list or the link was made. */
    fun open(id: String) {
        // What is shown stays until the new version arrives.
        if (_detail.value?.id != id) _detail.value = JobDetailState(id)
        loading?.cancel()
        loading = viewModelScope.launch {
            val archived = jobs.value?.find { it.id == id }?.live == false
            val live = if (archived) null else repository.loadJob(id)
            val job = live?.getOrNull()?.value
            if (job != null) {
                _detail.value = JobDetailState(id, job.job.toItem(), parseTrace(job.trace, job.results))
                return@launch
            }
            val failure = live?.exceptionOrNull()
            val result = repository.loadHistory(id)
            _detail.value = result.fold(
                { JobDetailState(id, it.value.entry.toItem(), parseTrace(it.value.trace, it.value.results)) },
                {
                    val missing = it is ApiException && it.status == 404
                    // The first error says more, unless it only sent us to the history.
                    val shown = failure?.takeUnless { first -> first is ApiException && first.status == 404 } ?: it
                    JobDetailState(id, error = if (missing) "This job no longer exists" else shown.userMessage())
                },
            )
        }
    }

    fun respond(id: String) = links.open(DeepLinkTarget.Job(id))

    fun retryStep(id: String) = act("Retrying the failed step") { repository.retry(id, "step") }

    fun restart(id: String) = act("Restarted on the latest workflow version") { repository.retry(id, "latest") }

    fun cancel(id: String) = act("Job cancelled") { repository.cancel(id) }

    fun dismiss(id: String) = act("Moved to history") { repository.dismiss(id) }
}
