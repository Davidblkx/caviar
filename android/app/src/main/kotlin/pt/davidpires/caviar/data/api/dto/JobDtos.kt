package pt.davidpires.caviar.data.api.dto

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull

/** A job still in the queue. */
@Serializable
data class JobSummaryDto(
    val id: String,
    @SerialName("workflow_id") val workflowId: String,
    @SerialName("workflow_name") val workflowName: String,
    /** `ready`, `running`, `waiting_user`, `waiting_retry`, `waiting_time`, `waiting_children`, `debug_paused` or `failed`. */
    val status: String,
    @SerialName("trigger_kind") val triggerKind: String,
    @SerialName("trigger_source") val triggerSource: String = "",
    @SerialName("current_node_id") val currentNodeId: String = "",
    val attempt: Int = 0,
    @SerialName("next_run_at") val nextRunAt: String? = null,
    @SerialName("last_error") val lastError: String? = null,
    @SerialName("waiting_title") val waitingTitle: String? = null,
    @SerialName("created_at") val createdAt: String,
    @SerialName("updated_at") val updatedAt: String,
)

@Serializable
data class JobListResponse(
    val jobs: List<JobSummaryDto>,
    @SerialName("waiting_user_count") val waitingUserCount: Long = 0,
)

@Serializable
data class JobDetailDto(
    val job: JobSummaryDto,
    val trace: JsonElement = JsonNull,
    /** The latest result of each node: `{ node id: { "branch", "value" } }`. */
    val results: JsonElement = JsonNull,
    @SerialName("waiting_prompt") val waitingPrompt: UserPromptSpec? = null,
)

/** An archived job. */
@Serializable
data class HistoryEntryDto(
    val id: String,
    @SerialName("workflow_id") val workflowId: String,
    @SerialName("workflow_name") val workflowName: String,
    @SerialName("trigger_kind") val triggerKind: String,
    @SerialName("trigger_source") val triggerSource: String = "",
    /** `completed`, `failed` or `cancelled`. */
    val status: String,
    @SerialName("last_error") val lastError: String? = null,
    @SerialName("started_at") val startedAt: String,
    @SerialName("finished_at") val finishedAt: String,
)

@Serializable
data class HistoryDetailDto(
    val entry: HistoryEntryDto,
    val trace: JsonElement = JsonNull,
    val results: JsonElement = JsonNull,
)

/** `mode` is `step` or `latest`. */
@Serializable
data class RetryJobRequest(val mode: String)

/** What a paused job asks a person. */
@Serializable
data class UserPromptSpec(
    /** `validation`, `input` or `file_upload`. */
    val kind: String,
    val title: String,
    val message: String,
    val links: List<PromptLink> = emptyList(),
    val fields: List<PromptInputField> = emptyList(),
    @SerialName("accepted_extensions") val acceptedExtensions: List<String> = emptyList(),
    @SerialName("allow_multiple_files") val allowMultipleFiles: Boolean = false,
    /** Extra data to show. Its `error` says why the previous response was rejected. */
    val details: JsonElement? = null,
)

@Serializable
data class PromptLink(val label: String, val url: String)

@Serializable
data class PromptInputField(
    val name: String,
    val label: String,
    /** `text`, `number`, `bool`, `select`, `date` or `datetime`. */
    @SerialName("field_type") val fieldType: String,
    val required: Boolean = false,
    val options: List<String> = emptyList(),
    val default: JsonElement? = null,
)

/** One node execution in a job's trace. */
@Serializable
data class TraceStep(
    @SerialName("node_id") val nodeId: String,
    @SerialName("node_key") val nodeKey: String = "",
    val attempt: Int = 0,
    @SerialName("started_at") val startedAt: String? = null,
    @SerialName("duration_ms") val durationMs: Long? = null,
    /** `next`, `complete`, `wait_user`, `wait_until`, `retry`, `fail` or `waiting_children`. */
    val outcome: String = "",
    val branch: String? = null,
    val error: String? = null,
)
