package pt.davidpires.caviar

import java.io.IOException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.serialization.json.JsonNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import pt.davidpires.caviar.data.JobsRepository
import pt.davidpires.caviar.data.Loaded
import pt.davidpires.caviar.data.api.ApiException
import pt.davidpires.caviar.data.api.CaviarJson
import pt.davidpires.caviar.data.api.dto.HistoryDetailDto
import pt.davidpires.caviar.data.api.dto.HistoryEntryDto
import pt.davidpires.caviar.data.api.dto.JobDetailDto
import pt.davidpires.caviar.data.api.dto.JobSummaryDto
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.jobs.JobFilter
import pt.davidpires.caviar.ui.jobs.JobsViewModel
import pt.davidpires.caviar.ui.jobs.mergeJobs
import pt.davidpires.caviar.ui.jobs.parseTrace
import pt.davidpires.caviar.ui.navigation.DeepLinkBus

class JobsTraceParserTest {
    @get:Rule val main = MainDispatcherRule()

    private fun json(text: String) = CaviarJson.parseToJsonElement(text)

    private fun live(id: String, status: String) = JobSummaryDto(
        id = id, workflowId = "w", workflowName = "W", status = status, triggerKind = "cron",
        createdAt = "2026-07-01T10:00:00Z", updatedAt = "2026-07-01T10:00:00Z",
    )

    private fun archived(id: String, status: String) = HistoryEntryDto(
        id = id, workflowId = "w", workflowName = "W", triggerKind = "manual", status = status,
        startedAt = "2026-07-01T10:00:00Z", finishedAt = "2026-07-01T10:01:00Z",
    )

    @Test
    fun `reads the steps`() {
        val steps = parseTrace(
            json(
                """[{"attempt":0,"branch":"ok","duration_ms":12,"error":null,"node_id":"a","node_key":"transform",
                    "outcome":"next","started_at":"2026-07-01T10:00:00Z","new_field":1},
                    {"attempt":0,"node_id":"a","node_key":"transform","outcome":"next"},
                    {"attempt":1,"branch":null,"error":"boom","node_id":"b","node_key":"sql_query","outcome":"fail"}]""",
            ),
            json("""{"a":{"branch":"ok","value":{"x":1}},"b":{"branch":null,"value":{"partial":1}}}"""),
        )
        assertEquals(listOf("a", "a", "b"), steps.map { it.step.nodeId })
        assertEquals("ok", steps[0].step.branch)
        assertEquals(12L, steps[0].step.durationMs)
        assertNull("the result is of the last run", steps[0].output)
        assertEquals(json("""{"x":1}"""), steps[1].output)
        assertEquals("boom", steps[2].step.error)
        assertNull("a failed step has no result", steps[2].output)
    }

    @Test
    fun `survives odd traces`() {
        assertTrue(parseTrace(JsonNull).isEmpty())
        assertTrue(parseTrace(json("[]")).isEmpty())
        assertTrue(parseTrace(json("""{"node_id":"a"}""")).isEmpty())
        assertEquals(listOf("a"), parseTrace(json("""[1,{"outcome":"next"},{"node_id":"a"}]"""), json("[]")).map { it.step.nodeId })
    }

    @Test
    fun `filters live and archived jobs`() {
        val all = mergeJobs(
            listOf(live("1", "running"), live("2", "failed"), live("3", "waiting_user"), live("4", "running")),
            listOf(archived("4", "completed"), archived("5", "failed"), archived("6", "cancelled")),
        )
        fun ids(filter: JobFilter) = all.filter(filter::matches).map { it.id }
        assertEquals("a job that just ended is listed once", listOf("1", "2", "3", "4", "5", "6"), ids(JobFilter.All))
        assertEquals(listOf("2", "5"), ids(JobFilter.Errors))
        assertEquals(listOf("1", "3"), ids(JobFilter.Active))
        assertEquals(listOf("4"), ids(JobFilter.Completed))
    }

    private inner class FakeRepository(val job: Result<JobDetailDto>, val entry: Result<HistoryDetailDto>) : JobsRepository {
        override val jobs = MutableStateFlow(emptyList<JobSummaryDto>())
        override val history = MutableStateFlow(emptyList<HistoryEntryDto>())
        override suspend fun loadJob(id: String) = job.map { Loaded(it, stale = false) }
        override suspend fun loadHistory(id: String) = entry.map { Loaded(it, stale = false) }
        override suspend fun refreshJobs() = Result.success(Unit)
        override suspend fun retry(id: String, mode: String) = Result.success(Unit)
        override suspend fun cancel(id: String) = Result.success(Unit)
        override suspend fun dismiss(id: String) = Result.success(Unit)
    }

    @Test
    fun `finds a job that was archived meanwhile`() {
        fun detail(job: Result<JobDetailDto>, entry: Result<HistoryDetailDto>) =
            JobsViewModel(FakeRepository(job, entry), DeepLinkBus(), Messages()).apply { open("1") }.detail.value!!

        val gone = Result.failure<Nothing>(ApiException(404, "not_found", "No such job"))
        val offline = Result.failure<Nothing>(IOException())
        val entry = Result.success(HistoryDetailDto(archived("1", "completed")))
        assertEquals("completed", detail(gone, entry).item?.status)
        assertEquals("running", detail(Result.success(JobDetailDto(live("1", "running"))), gone).item?.status)
        assertEquals("This job no longer exists", detail(gone, gone).error)
        assertEquals("Could not reach the server", detail(offline, offline).error)
    }
}
