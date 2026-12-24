package pt.davidpires.caviar.ui.common

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.Clear
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter

@Composable
fun SearchInput(value: String, placeholder: String, onChange: (String) -> Unit) {
    OutlinedTextField(
        value,
        onChange,
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        placeholder = { Text(placeholder, maxLines = 1) },
        leadingIcon = { Icon(Icons.Outlined.Search, contentDescription = null) },
        trailingIcon = if (value.isEmpty()) {
            null
        } else {
            { IconButton({ onChange("") }) { Icon(Icons.Outlined.Clear, contentDescription = "Clear the search") } }
        },
        singleLine = true,
    )
}

/** Chooses one of `options`, which are values and their labels. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SelectInput(
    label: String,
    value: String,
    options: List<Pair<String, String>>,
    error: String?,
    onChange: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(open, { open = it }) {
        OutlinedTextField(
            if (value.isEmpty()) "" else options.find { it.first == value }?.second ?: value,
            {},
            Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
            readOnly = true,
            label = { Text(label) },
            isError = error != null,
            supportingText = error?.let { { Text(it) } },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
        )
        ExposedDropdownMenu(open, { open = false }) {
            options.forEach { (option, text) ->
                DropdownMenuItem({ Text(text) }, onClick = {
                    onChange(option)
                    open = false
                })
            }
        }
    }
}

private val DATE_TIME = DateTimeFormatter.ofPattern("yyyy-MM-dd'T'HH:mm")

/** `YYYY-MM-DD`, or `YYYY-MM-DDTHH:MM` in the server's wall-clock time, whatever this device's time zone. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DateInput(label: String, value: String, withTime: Boolean, error: String?, onChange: (String) -> Unit) {
    var pickingDate by rememberSaveable { mutableStateOf(false) }
    // The chosen day, while its time is being chosen.
    var day by rememberSaveable { mutableStateOf<String?>(null) }
    val current = runCatching {
        if (withTime) LocalDateTime.parse(value) else LocalDate.parse(value).atStartOfDay()
    }.getOrNull()
    OutlinedTextField(
        value.replace('T', ' '),
        {},
        Modifier.fillMaxWidth(),
        readOnly = true,
        label = { Text(label) },
        isError = error != null,
        supportingText = error?.let { { Text(it) } },
        trailingIcon = {
            Row {
                if (value.isNotEmpty()) TextButton({ onChange("") }) { Text("Clear") }
                IconButton({ pickingDate = true }) {
                    Icon(Icons.Outlined.CalendarMonth, contentDescription = "Choose $label")
                }
            }
        },
    )
    if (pickingDate) {
        val state = rememberDatePickerState(
            initialSelectedDateMillis = (current?.toLocalDate() ?: LocalDate.now())
                .atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
        )
        DatePickerDialog(
            onDismissRequest = { pickingDate = false },
            confirmButton = {
                TextButton({
                    pickingDate = false
                    val picked = state.selectedDateMillis?.let {
                        Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString()
                    }
                    if (withTime) day = picked else picked?.let(onChange)
                }) { Text(if (withTime) "Next" else "OK") }
            },
            dismissButton = { TextButton({ pickingDate = false }) { Text("Cancel") } },
        ) { DatePicker(state) }
    }
    day?.let { chosen ->
        val time = current?.toLocalTime() ?: LocalTime.of(12, 0)
        val state = rememberTimePickerState(time.hour, time.minute)
        AlertDialog(
            onDismissRequest = { day = null },
            text = { TimePicker(state) },
            confirmButton = {
                TextButton({
                    day = null
                    onChange(LocalDate.parse(chosen).atTime(state.hour, state.minute).format(DATE_TIME))
                }) { Text("OK") }
            },
            dismissButton = { TextButton({ day = null }) { Text("Cancel") } },
        )
    }
}

/** Asks before something that cannot be taken back here. */
@Composable
fun ConfirmDialog(title: String, text: String, confirm: String, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(text) },
        confirmButton = {
            TextButton({
                onDismiss()
                onConfirm()
            }) { Text(confirm) }
        },
        dismissButton = { TextButton(onDismiss) { Text("Not now") } },
    )
}
