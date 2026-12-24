package pt.davidpires.caviar.ui.inbox

import android.content.ContentResolver
import android.net.Uri
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import okhttp3.MediaType
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.MultipartBody
import okhttp3.RequestBody
import okio.BufferedSink
import okio.source
import pt.davidpires.caviar.data.InboxRepository
import pt.davidpires.caviar.data.api.dto.JobSummaryDto
import pt.davidpires.caviar.data.api.dto.NotificationDto
import pt.davidpires.caviar.data.api.dto.UserPromptSpec
import pt.davidpires.caviar.data.api.userMessage
import pt.davidpires.caviar.push.NotificationPoster
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget

/** A job waiting for an answer. */
data class WaitingJob(val job: JobSummaryDto, val prompt: UserPromptSpec?)

/** `null` lists: not read from the offline copy yet. */
data class InboxState(val waiting: List<WaitingJob>? = null, val notifications: List<NotificationDto>? = null) {
    val unread get() = notifications.orEmpty().count { it.readAt == null }
}

/** A file chosen for upload. */
data class PickedFile(val uri: Uri, val name: String, val size: Long?)

/** Reads the file while sending it, so large ones do not fill the memory. */
private class UriRequestBody(private val resolver: ContentResolver, private val file: PickedFile) : RequestBody() {
    override fun contentType(): MediaType? = resolver.getType(file.uri)?.toMediaTypeOrNull()

    override fun contentLength(): Long = file.size ?: -1

    override fun writeTo(sink: BufferedSink) {
        val stream = resolver.openInputStream(file.uri) ?: throw java.io.FileNotFoundException(file.name)
        stream.source().use(sink::writeAll)
    }
}

class InboxViewModel(
    private val repository: InboxRepository,
    private val poster: NotificationPoster,
    private val links: DeepLinkBus,
    val messages: Messages,
) : ViewModel() {
    /** Job id → `updated_at` of the prompt that was answered: hidden even if the refresh failed. */
    private val answered = MutableStateFlow(emptyMap<String, String>())

    val state: StateFlow<InboxState> =
        combine(repository.jobs, repository.prompts, repository.notifications, answered) { jobs, prompts, notes, done ->
            InboxState(
                jobs.filter { it.status == "waiting_user" && done[it.id] != it.updatedAt }
                    .map { WaitingJob(it, prompts[it.id]) },
                notes,
            )
        }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), InboxState())

    private val _refreshing = MutableStateFlow(false)
    val refreshing: StateFlow<Boolean> = _refreshing

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy

    /** Why the prompt of a job could not be loaded, by job id. */
    private val _loadErrors = MutableStateFlow(emptyMap<String, String>())
    val loadErrors: StateFlow<Map<String, String>> = _loadErrors
    private var loading: Job? = null

    fun refresh() {
        viewModelScope.launch {
            _refreshing.value = true
            repository.refreshInbox()
            _refreshing.value = false
        }
    }

    /** Fetches the job's prompt again; the list shows it once it is in the offline copy. */
    fun loadPrompt(jobId: String) {
        loading?.cancel()
        loading = viewModelScope.launch {
            val error = repository.loadJob(jobId).exceptionOrNull()?.userMessage()
            _loadErrors.update { if (error == null) it - jobId else it + (jobId to error) }
        }
    }

    fun markRead(notification: NotificationDto) {
        poster.cancel(notification.id)
        if (notification.readAt != null) return
        // Done by just looking at it, so failing is not worth a message.
        viewModelScope.launch { repository.markRead(notification.id) }
    }

    fun markAllRead() {
        poster.cancelAll()
        viewModelScope.launch { messages.report(repository.markAllRead(), null) }
    }

    fun delete(id: String) {
        poster.cancel(id)
        viewModelScope.launch { messages.report(repository.deleteNotification(id), null) }
    }

    fun open(target: DeepLinkTarget) = links.open(target)

    fun answer(job: JobSummaryDto, payload: JsonObject, done: String) =
        send(job, done) { repository.respond(job.id, payload) }

    fun upload(job: JobSummaryDto, files: List<PickedFile>, resolver: ContentResolver) =
        send(job, if (files.size == 1) "File uploaded" else "${files.size} files uploaded") {
            repository.respondWithFiles(
                job.id,
                files.map { MultipartBody.Part.createFormData("files", it.name, UriRequestBody(resolver, it)) },
            )
        }

    private fun send(job: JobSummaryDto, done: String, block: suspend () -> Result<Unit>) {
        if (_busy.value) return
        _busy.value = true
        viewModelScope.launch {
            try {
                val result = block()
                if (result.isSuccess) {
                    answered.update { it + (job.id to job.updatedAt) }
                } else {
                    // Perhaps it was answered elsewhere.
                    repository.refreshInbox()
                }
                messages.report(result, done)
            } finally {
                _busy.value = false
            }
        }
    }
}
