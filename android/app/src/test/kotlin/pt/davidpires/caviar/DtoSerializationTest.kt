package pt.davidpires.caviar

import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import pt.davidpires.caviar.data.api.CaviarJson
import pt.davidpires.caviar.data.api.SseSignal
import pt.davidpires.caviar.data.api.dto.*

private const val A = "0193e4a0-0000-7000-8000-00000000000a"
private const val B = "0193e4a0-0000-7000-8000-00000000000b"
private const val T = "2026-01-02T03:04:05.123456Z"

/** Responses as the server sends them, including fields the app does not use. */
class DtoSerializationTest {
    private inline fun <reified R> decode(json: String): R = CaviarJson.decodeFromString(json)

    @Test
    fun `notifications`() {
        val list = decode<NotificationListResponse>(
            """{"notifications":[{"id":"$A","title":"Approve","body":"Pay it","severity":"action","link_type":"job",
               "link_id":"$B","job_id":"$B","read_at":null,"created_at":"$T","future_field":1}],"unread_count":3}""",
        )
        assertEquals(3L, list.unreadCount)
        assertEquals("job", list.notifications[0].linkType)
        assertNull(list.notifications[0].readAt)
    }

    @Test
    fun `leaves absent push keys out`() {
        val json = CaviarJson.encodeToString(RegisterPushDeviceRequest("d", "Phone", "https://p.example/x"))
        assertEquals("""{"client_device_id":"d","device_name":"Phone","endpoint":"https://p.example/x"}""", json)
    }

    private fun job(prompt: String) = decode<JobDetailDto>(
        """{"job":{"id":"$A","workflow_id":"$B","workflow_name":"Invoices","status":"waiting_user",
           "trigger_kind":"event","trigger_source":"mail.received","correlation_id":"$A","event_depth":1,
           "current_node_id":"ask","attempt":0,"next_run_at":null,"last_error":null,"waiting_title":"Check",
           "created_at":"$T","updated_at":"$T"},"input":{},"results":{"x":{"branch":"ok","value":1}},
           "trace":[{"node_id":"ask","node_key":"await_input","attempt":0,"started_at":"$T","finished_at":"$T",
           "duration_ms":3,"outcome":"wait_user","branch":null,"error":null}],"workflow_snapshot":{},
           "waiting_prompt":$prompt}""",
    ).waitingPrompt!!

    @Test
    fun `every prompt kind`() {
        val validation = job(
            """{"kind":"validation","title":"Check","message":"OK?","links":[{"label":"Bill","url":"https://b.example"}],
               "fields":[],"accepted_extensions":[],"allow_multiple_files":false,"details":{"error":"bad","total":5}}""",
        )
        assertEquals("Bill", validation.links[0].label)
        assertEquals("bad", validation.details!!.jsonObject["error"]!!.jsonPrimitive.content)

        val input = job(
            """{"kind":"input","title":"Check","message":"Fill in","links":[],"fields":[
               {"name":"n","label":"Amount","field_type":"number","required":true,"options":[],"default":12.5},
               {"name":"s","label":"Kind","field_type":"select","required":false,"options":["a","b"],"default":null}],
               "accepted_extensions":[],"allow_multiple_files":false,"details":null}""",
        )
        assertEquals("12.5", input.fields[0].default!!.jsonPrimitive.content)
        assertEquals(listOf("a", "b"), input.fields[1].options)

        val upload = job(
            """{"kind":"file_upload","title":"Check","message":"Upload","accepted_extensions":[".pdf"],"allow_multiple_files":true}""",
        )
        assertEquals(listOf(".pdf"), upload.acceptedExtensions)
        assertTrue(upload.allowMultipleFiles)
    }

    @Test
    fun `finance`() {
        val invoice = decode<InvoiceDto>(
            """{"id":"$A","provider":"Water","reference":"R1","description":null,"amount_cents":5000,"paid_cents":2000,
               "currency":"EUR","invoice_date":"2026-01-01","due_date":"2026-01-31","paid_at":null,
               "status":"partially_paid","category_id":"$B","user_id":null,"file_ids":["$B"],
               "allocations":[{"ledger_row_id":"$B","allocated_cents":2000,"date":"2026-01-05","description":"Debit"}],
               "created_at":"$T","updated_at":"$T"}""",
        )
        assertEquals(2000L, invoice.allocations.single().allocatedCents)
        val row = decode<LedgerRowDto>(
            """{"id":"$A","kind":"transfer_out","amount_cents":9007199254740993,"allocated_cents":0,"currency":"EUR",
               "date":"2026-01-05","description":"Card bill","merchant":null,"notes":null,"account_id":"$B",
               "credit_card_id":null,"category_id":null,"user_id":null,"external_fingerprint":"f1",
               "excluded_from_budget":true,"linked_invoice_ids":[],"created_at":"$T","updated_at":"$T"}""",
        )
        assertEquals(9007199254740993L, row.amountCents)
        assertTrue(row.excludedFromBudget)
        val status = decode<BudgetStatusDto>(
            """{"budget":{"id":"$A","name":"Food","amount_cents":30000,"currency":"EUR","frequency":"monthly",
               "user_id":null,"category_ids":[],"created_at":"$T","updated_at":"$T"},"period_start":"2026-01-01",
               "period_end":"2026-01-31","spent_cents":33000,"remaining_cents":0,"percent_used":110.0}""",
        )
        assertEquals(110.0, status.percentUsed, 0.0)
    }

    @Test
    fun `packages and events`() {
        val pkg = decode<PackageDto>(
            """{"id":"$A","description":"Shoes","provider":"CTT","tracking_id":"RR1","url":"https://t.example",
               "status":"in_transit","invoice_id":null,"user_id":null,"expected_delivery":"2026-01-10",
               "delivered_at":null,"notes":null,"created_at":"$T","updated_at":"$T"}""",
        )
        assertTrue(pkg.isActive)
        val event = decode<TicketEventDto>(
            """{"id":"$A","title":"Concert","category":"concert","status":"upcoming","event_date":"2026-02-01",
               "start_time":"21:00","end_date":null,"end_time":null,"location":"Lisbon","url":null,"notes":null,
               "user_id":null,"invoice_id":null,"tickets":[{"id":"$B","event_id":"$A","kind":"qr","label":"Ana",
               "seat":"A1","file_id":null,"file_name":null,"file_mime_type":null,"qr_content":"TICKET-1","url":null,
               "position":0,"created_at":"$T","updated_at":"$T"}],"created_at":"$T","updated_at":"$T"}""",
        )
        assertEquals("TICKET-1", event.tickets.single().qrContent)
    }

    @Test
    fun `stream events`() {
        assertEquals(
            SseSignal.DomainChanged("finance"),
            SseSignal.parse("domain.changed", """{"type":"domain.changed","domain":"finance"}"""),
        )
        assertEquals(SseSignal.JobChanged, SseSignal.parse("job.waiting_user", "{}"))
        assertEquals(SseSignal.Resync, SseSignal.parse("resync", """{"missed":3}"""))
        assertNull(SseSignal.parse("other", "{}"))
        assertNull(SseSignal.parse("domain.changed", "not json"))
    }
}
