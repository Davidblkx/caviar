package pt.davidpires.caviar.ui.common

import androidx.compose.runtime.staticCompositionLocalOf
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import pt.davidpires.caviar.data.api.userMessage

/** Short messages the shell shows in a snackbar. */
class Messages {
    private val _flow = MutableSharedFlow<String>(extraBufferCapacity = 8, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val flow: SharedFlow<String> = _flow

    fun show(text: String) {
        _flow.tryEmit(text)
    }

    /** Reports the end of an action: `done` if it worked, else the error. */
    fun report(result: Result<*>, done: String?) {
        result.fold({ done?.let(::show) }, { show(it.userMessage()) })
    }
}

/** Whether changes can be made now, and if not, why. */
data class ActionGate(val online: Boolean = true, val canWrite: Boolean = true) {
    val enabled get() = online && canWrite

    fun reason(action: String): String? = when {
        !online -> "Connect to $action"
        !canWrite -> "This app was paired with a token that cannot make changes"
        else -> null
    }
}

val LocalActionGate = staticCompositionLocalOf { ActionGate() }
