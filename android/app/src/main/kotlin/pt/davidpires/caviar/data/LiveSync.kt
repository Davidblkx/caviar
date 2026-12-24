package pt.davidpires.caviar.data

import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import pt.davidpires.caviar.data.api.SseClient
import pt.davidpires.caviar.data.api.SseSignal

/** Refreshes the offline copy as things change on the server, while the app is visible. */
class LiveSync(private val sse: SseClient, private val repository: SyncRepository) {
    /** Runs until cancelled. */
    suspend fun run(): Unit = coroutineScope {
        val signals = Channel<SseSignal>(Channel.UNLIMITED)
        // The stream may be unavailable (e.g. a buffering proxy): fetch everything once anyway.
        signals.send(SseSignal.Resync)
        launch { sse.signals.collect { signals.send(it) } }
        while (true) {
            val batch = mutableSetOf(signals.receive())
            // A running job sends many events: refresh once for all of them.
            delay(DEBOUNCE)
            while (true) batch += signals.tryReceive().getOrNull() ?: break
            refresh(batch)
        }
    }

    private suspend fun refresh(signals: Set<SseSignal>) {
        if (SseSignal.Resync in signals) {
            repository.refreshAll()
            return
        }
        for (signal in signals) {
            when (signal) {
                SseSignal.JobChanged -> repository.refreshJobs()
                is SseSignal.DomainChanged -> when (signal.domain) {
                    "notifications" -> repository.refreshInbox()
                    "finance" -> repository.refreshFinance()
                    "packages" -> repository.refreshPackages()
                    "tickets" -> repository.refreshEvents()
                }
                SseSignal.Resync -> Unit
            }
        }
    }

    private companion object {
        val DEBOUNCE = 600.milliseconds
    }
}
