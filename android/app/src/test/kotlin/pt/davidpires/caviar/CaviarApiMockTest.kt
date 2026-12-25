package pt.davidpires.caviar

import java.io.File
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import pt.davidpires.caviar.data.api.*
import pt.davidpires.caviar.data.api.dto.RegisterPushDeviceRequest
import pt.davidpires.caviar.data.auth.PairingCredentials
import pt.davidpires.caviar.data.auth.StoredSession
import pt.davidpires.caviar.data.local.OfflineFileCache

class CaviarApiMockTest {
    @get:Rule val temp = TemporaryFolder()

    private val server = MockWebServer()
    private var session: StoredSession? = null
    private val client = authenticatedClient(OkHttpClient(), { session })
    private val api = caviarApi(client)

    @Before
    fun start() {
        server.start()
        session = StoredSession(server.url("/caviar").toString(), "cvr_token", "full")
    }

    @After
    fun stop() = server.shutdown()

    private fun respond(body: String, status: Int = 200) {
        server.enqueue(MockResponse().setResponseCode(status).setHeader("Content-Type", "application/json").setBody(body))
    }

    @Test
    fun `requests go to the paired server with its path prefix and token`() = runBlocking {
        respond("""{"notifications":[],"unread_count":0}""")
        api.notifications(unreadOnly = true, since = "2026-01-02T03:04:05.1Z")
        val request = server.takeRequest()
        assertEquals("Bearer cvr_token", request.getHeader("Authorization"))
        assertEquals("/caviar/api/v1/notifications", request.requestUrl!!.encodedPath)
        assertEquals("2026-01-02T03:04:05.1Z", request.requestUrl!!.queryParameter("since"))
        assertEquals("true", request.requestUrl!!.queryParameter("unread_only"))

        // Pairing again applies to the next request.
        session = StoredSession(server.url("/").toString().trimEnd('/'), "cvr_other", "full")
        respond("[]")
        api.packages()
        val second = server.takeRequest()
        assertEquals("Bearer cvr_other", second.getHeader("Authorization"))
        assertEquals("/api/v1/packages", second.requestUrl!!.encodedPath)
    }

    @Test
    fun `the token is not sent to other servers`() {
        MockWebServer().use { other ->
            other.enqueue(MockResponse())
            client.newCall(Request.Builder().url(other.url("/x")).build()).execute().close()
            assertNull(other.takeRequest().getHeader("Authorization"))
        }
    }

    @Test
    fun `registers push devices`() = runBlocking {
        respond("""{"id":"1","client_device_id":"d","device_name":"Phone","endpoint_host":"p.example","last_error":null}""")
        val device = api.registerPushDevice(RegisterPushDeviceRequest("d", "Phone", "https://p.example/x", "k", "a"))
        assertEquals("p.example", device.endpointHost)
        val request = server.takeRequest()
        assertEquals("POST", request.method)
        assertEquals(
            """{"client_device_id":"d","device_name":"Phone","endpoint":"https://p.example/x","p256dh":"k","auth":"a"}""",
            request.body.readUtf8(),
        )
    }

    @Test
    fun `errors carry the server's message`() = runBlocking {
        respond("""{"error":"This endpoint requires the `full` scope","code":"insufficient_scope"}""", 403)
        val error = apiCall { api.markAllNotificationsRead() }.exceptionOrNull() as ApiException
        assertEquals(403, error.status)
        assertEquals("insufficient_scope", error.code)
        assertEquals("This endpoint requires the `full` scope", error.userMessage())

        respond("<html>Bad gateway</html>", 502)
        assertTrue(apiCall { api.packages() }.exceptionOrNull()!!.userMessage().contains("502"))

        respond("""{"error":"notification not found","code":"not_found"}""", 404)
        assertTrue(apiCall { api.deleteNotification("x").orThrow() }.isFailure)
        server.enqueue(MockResponse().setResponseCode(204))
        assertTrue(apiCall { api.deleteNotification("x").orThrow() }.isSuccess)

        session = null
        assertTrue(apiCall { api.packages() }.exceptionOrNull() is NotPairedException)
    }

    @Test
    fun `verifies credentials before they are saved`() = runBlocking {
        session = null
        val verifier = HttpCredentialsVerifier(OkHttpClient())
        val credentials = PairingCredentials(server.url("/").toString().trimEnd('/'), "cvr_new")
        respond("""{"authenticated":true,"kind":"api_token","scope":"read_only"}""")
        assertEquals("read_only", verifier.verify(credentials).getOrThrow().scope)
        assertEquals("Bearer cvr_new", server.takeRequest().getHeader("Authorization"))
        respond("""{"error":"Invalid, expired or revoked API token","code":"unauthorized"}""", 401)
        assertEquals(401, (verifier.verify(credentials).exceptionOrNull() as ApiException).status)
    }

    @Test
    fun `the stream starts with a resync`() = runBlocking {
        server.enqueue(
            MockResponse().setHeader("Content-Type", "text/event-stream").setBody(
                ": ping\n\nevent: domain.changed\ndata: {\"type\":\"domain.changed\",\"domain\":\"packages\"}\n\n" +
                    "event: job.updated\ndata: {}\n\n",
            ),
        )
        val signals = SseClient(client).signals.take(3).toList()
        assertEquals(listOf(SseSignal.Resync, SseSignal.DomainChanged("packages"), SseSignal.JobChanged), signals)
    }

    @Test
    fun `files are cached once complete`() = runBlocking {
        val cache = OfflineFileCache(temp.newFolder("files"), temp.newFolder("cache"), api)
        server.enqueue(MockResponse().setBody("%PDF"))
        val file = cache.downloadTicketFile("id-1", "Ticket.PDF", null)
        assertEquals("id-1.pdf", file.name)
        assertEquals("application/pdf", OfflineFileCache.mimeType(file))
        assertEquals(file, cache.downloadTicketFile("id-1", null, null))
        assertEquals("downloaded once", 1, server.requestCount)

        server.enqueue(MockResponse().setBody("x".repeat(100)))
        assertTrue(apiCall { cache.downloadTicketFile("id-2", "a.pdf", null, maxBytes = 10) }.isFailure)
        assertNull(cache.getCachedTicketFile("id-2"))
        assertTrue(apiCall { cache.downloadTicketFile("../evil", "a.pdf", null) }.isFailure)

        server.enqueue(MockResponse().setHeader("Content-Type", "image/png").setBody("png"))
        val invoice: File = cache.invoiceFile("id-3")
        assertEquals("id-3.png", invoice.name)
        assertEquals(1, cache.usage().ticketFiles)
        val partial = File(file.parentFile, "in-flight-123.part").apply { writeText("wip") }
        cache.retainTickets(setOf("other"))
        assertFalse(file.exists())
        assertTrue("in-flight download stays", partial.exists())
        cache.clearCache()
        assertEquals(0L, cache.usage().bytes)
    }
}
