package pt.davidpires.caviar.data.api

import java.util.concurrent.TimeUnit
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.flow
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.sse.EventSource
import okhttp3.sse.EventSourceListener
import okhttp3.sse.EventSources

/** Something changed on the server. */
sealed interface SseSignal {
    data class DomainChanged(val domain: String) : SseSignal
    data object JobChanged : SseSignal

    /** Events may have been missed: everything should be fetched again. */
    data object Resync : SseSignal

    companion object {
        fun parse(type: String?, data: String): SseSignal? = when {
            type == "resync" -> Resync
            type == "domain.changed" -> runCatching {
                DomainChanged(CaviarJson.parseToJsonElement(data).jsonObject.getValue("domain").jsonPrimitive.content)
            }.getOrNull()
            type?.startsWith("job.") == true -> JobChanged
            else -> null
        }
    }
}

/** Live updates from `GET /api/v1/stream`. */
class SseClient(client: OkHttpClient) {
    // The server sends a comment every 15 s, so longer silence means the connection is dead.
    private val factory = EventSources.createFactory(client.newBuilder().readTimeout(45, TimeUnit.SECONDS).build())
    private val request = Request.Builder().url("http://caviar.invalid/api/v1/stream").build()

    /** Stays connected while collected, reconnecting after 2 to 30 s. */
    val signals: Flow<SseSignal> = flow {
        var backoff = MIN_BACKOFF
        while (true) {
            connection().collect { signal ->
                backoff = MIN_BACKOFF
                emit(signal)
            }
            delay(backoff)
            backoff = minOf(backoff * 2, MAX_BACKOFF)
        }
    }

    /** One connection; completes when it drops. Starts with [SseSignal.Resync]. */
    private fun connection(): Flow<SseSignal> = callbackFlow {
        val source = factory.newEventSource(
            request,
            object : EventSourceListener() {
                override fun onOpen(eventSource: EventSource, response: Response) {
                    trySend(SseSignal.Resync)
                }

                override fun onEvent(eventSource: EventSource, id: String?, type: String?, data: String) {
                    SseSignal.parse(type, data)?.let { trySend(it) }
                }

                override fun onClosed(eventSource: EventSource) {
                    close()
                }

                override fun onFailure(eventSource: EventSource, t: Throwable?, response: Response?) {
                    close()
                }
            },
        )
        awaitClose { source.cancel() }
    }

    private companion object {
        val MIN_BACKOFF = 2.seconds
        val MAX_BACKOFF = 30.seconds
    }
}
