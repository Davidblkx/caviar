package pt.davidpires.caviar.ui.pairing

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import pt.davidpires.caviar.data.api.ApiException
import pt.davidpires.caviar.data.api.CredentialsVerifier
import pt.davidpires.caviar.data.api.userMessage
import pt.davidpires.caviar.data.auth.PairingCredentials
import pt.davidpires.caviar.data.auth.PairingUriParser

data class PairingState(
    val serverUrl: String = "",
    val token: String = "",
    val connecting: Boolean = false,
    val error: String? = null,
    /** Set when the token works but cannot make changes; the person decides whether to go on. */
    val limitedScope: String? = null,
)

/** Saves working credentials, which opens the app. */
fun interface SessionSaver {
    suspend fun save(credentials: PairingCredentials, scope: String)
}

class PairingViewModel(
    private val verifier: CredentialsVerifier,
    private val saver: SessionSaver,
) : ViewModel() {
    private val _state = MutableStateFlow(PairingState())
    val state: StateFlow<PairingState> = _state
    private var connecting: Job? = null

    fun setServerUrl(url: String) = _state.update { it.copy(serverUrl = url, error = null, limitedScope = null) }

    fun setToken(token: String) = _state.update { it.copy(token = token, error = null, limitedScope = null) }

    /** Fills the form from a scanned code and connects. */
    fun onScanned(text: String) {
        PairingUriParser.parse(text).fold(
            { credentials ->
                _state.update { PairingState(credentials.serverUrl, credentials.token) }
                connect()
            },
            { error -> _state.update { it.copy(error = error.message) } },
        )
    }

    fun connect() {
        if (connecting?.isActive == true) return
        val credentials = PairingUriParser.credentials(state.value.serverUrl, state.value.token).getOrElse { error ->
            _state.update { it.copy(error = error.message) }
            return
        }
        _state.update { it.copy(connecting = true, error = null, limitedScope = null) }
        connecting = viewModelScope.launch {
            verifier.verify(credentials).fold(
                { me ->
                    if (me.scope == "full") {
                        save(credentials, me.scope)
                    } else {
                        _state.update { it.copy(connecting = false, limitedScope = me.scope) }
                    }
                },
                { error -> _state.update { it.copy(connecting = false, error = describe(error)) } },
            )
        }
    }

    fun acceptLimitedScope() {
        val scope = state.value.limitedScope ?: return
        val credentials = PairingUriParser.credentials(state.value.serverUrl, state.value.token).getOrNull() ?: return
        viewModelScope.launch { save(credentials, scope) }
    }

    fun dismissLimitedScope() = _state.update { it.copy(limitedScope = null) }

    private suspend fun save(credentials: PairingCredentials, scope: String) {
        saver.save(credentials, scope)
        // The token must not stay in memory for the next time this screen opens.
        _state.value = PairingState()
    }

    private fun describe(error: Throwable): String = when {
        error is ApiException && error.status == 401 -> "Invalid token. It may have expired or been revoked."
        error is ApiException && error.status == 404 -> "There is no Caviar server at this address"
        error is ApiException -> error.userMessage()
        error is kotlinx.serialization.SerializationException -> "There is no Caviar server at this address"
        else -> error.userMessage()
    }
}
