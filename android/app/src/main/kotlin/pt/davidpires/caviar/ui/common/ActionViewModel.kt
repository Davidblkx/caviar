package pt.davidpires.caviar.ui.common

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** Refreshing, changing things and opening files, which most tabs do. */
abstract class ActionViewModel(val messages: Messages) : ViewModel() {
    private val _refreshing = MutableStateFlow(false)
    val refreshing: StateFlow<Boolean> = _refreshing

    /** A change is being sent. */
    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy

    /** The file shown over the screen. */
    private val _openFile = MutableStateFlow<File?>(null)
    val openFile: StateFlow<File?> = _openFile

    protected abstract suspend fun load(): Result<Unit>

    fun refresh() {
        viewModelScope.launch {
            _refreshing.value = true
            load()
            _refreshing.value = false
        }
    }

    /** One at a time, so that a double tap does not send a change twice. */
    protected fun act(done: String?, block: suspend () -> Result<*>) {
        if (_busy.value) return
        _busy.value = true
        viewModelScope.launch {
            try {
                messages.report(block(), done)
            } finally {
                _busy.value = false
            }
        }
    }

    protected fun openFile(load: suspend () -> Result<File>) = act(null) { load().onSuccess { _openFile.value = it } }

    fun closeFile() {
        _openFile.value = null
    }
}
