package pt.davidpires.caviar.ui.inbox

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.AttachFile
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import pt.davidpires.caviar.data.api.dto.JobSummaryDto
import pt.davidpires.caviar.data.api.dto.PromptInputField
import pt.davidpires.caviar.data.api.dto.UserPromptSpec
import pt.davidpires.caviar.ui.common.DateInput
import pt.davidpires.caviar.ui.common.ErrorBox
import pt.davidpires.caviar.ui.common.Formatters
import pt.davidpires.caviar.ui.common.GateHint
import pt.davidpires.caviar.ui.common.JsonBlock
import pt.davidpires.caviar.ui.common.LocalActionGate
import pt.davidpires.caviar.ui.common.SecondaryText
import pt.davidpires.caviar.ui.common.SelectInput
import pt.davidpires.caviar.ui.common.openWebPage

/** What a paused job asks, and the controls to answer it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PromptDetail(job: JobSummaryDto, prompt: UserPromptSpec, viewModel: InboxViewModel) {
    val context = LocalContext.current
    val sending by viewModel.busy.collectAsStateWithLifecycle()
    val enabled = LocalActionGate.current.enabled && !sending
    SelectionContainer { Text(prompt.title, style = MaterialTheme.typography.headlineSmall) }
    SecondaryText("${job.workflowName} · waiting since ${Formatters.dateTime(job.updatedAt)}")
    if (prompt.message.isNotBlank()) SelectionContainer { Text(prompt.message) }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        prompt.links.forEach { link ->
            OutlinedButton({ context.openWebPage(link.url, viewModel.messages) }) {
                Icon(Icons.AutoMirrored.Outlined.OpenInNew, contentDescription = null, Modifier.size(18.dp))
                Text(link.label, Modifier.padding(start = 8.dp))
            }
        }
    }
    PromptPayloads.rejection(prompt.details)?.let { ErrorBox(it) }
    PromptPayloads.otherDetails(prompt.details)?.let { JsonBlock("details", it) }
    GateHint("submit a response")
    when (prompt.kind) {
        "validation" -> ValidationForm(enabled) { approved, note ->
            viewModel.answer(job, PromptPayloads.validation(approved, note), if (approved) "Approved" else "Rejected")
        }
        "input" -> InputForm(prompt.fields, enabled, { viewModel.answer(job, it, "Submitted") }) {
            viewModel.answer(job, PromptPayloads.cancelled(), "Cancelled")
        }
        "file_upload" -> UploadForm(prompt, enabled, { viewModel.upload(job, it, context.contentResolver) }) {
            viewModel.answer(job, PromptPayloads.cancelled(), "Cancelled")
        }
        else -> SecondaryText("This version of the app cannot answer this. Use the web page.")
    }
}

@Composable
private fun ValidationForm(enabled: Boolean, onAnswer: (Boolean, String) -> Unit) {
    var note by rememberSaveable { mutableStateOf("") }
    OutlinedTextField(note, { note = it }, Modifier.fillMaxWidth(), label = { Text("Note (optional)") }, minLines = 2)
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Button({ onAnswer(true, note) }, enabled = enabled) { Text("Approve") }
        OutlinedButton({ onAnswer(false, note) }, enabled = enabled) { Text("Reject") }
    }
}

@Composable
private fun InputForm(
    fields: List<PromptInputField>,
    enabled: Boolean,
    onSubmit: (kotlinx.serialization.json.JsonObject) -> Unit,
    onCancel: () -> Unit,
) {
    var values by rememberSaveable { mutableStateOf(fields.associate { it.name to PromptPayloads.initialValue(it) }) }
    var submitted by rememberSaveable { mutableStateOf(false) }
    val result = PromptPayloads.input(fields, values)
    fields.forEach { field ->
        FieldInput(field, values[field.name].orEmpty(), result.errors[field.name].takeIf { submitted }) {
            values = values + (field.name to it)
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Button({
            submitted = true
            result.payload?.let(onSubmit)
        }, enabled = enabled) { Text("Submit") }
        OutlinedButton(onCancel, enabled = enabled) { Text("Cancel prompt") }
    }
}

@Composable
private fun FieldInput(field: PromptInputField, value: String, error: String?, onChange: (String) -> Unit) {
    val label = if (field.required && field.fieldType != "bool") "${field.label} *" else field.label
    when (field.fieldType) {
        "bool" -> Row(
            Modifier.fillMaxWidth().toggleable(value == "true", role = Role.Switch) { onChange(it.toString()) },
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(label, Modifier.weight(1f))
            Switch(value == "true", onCheckedChange = null)
        }
        "select" -> SelectInput(
            label,
            value,
            // "None" lets an optional answer be taken back.
            (if (field.required) emptyList() else listOf("" to "None")) + field.options.map { it to it },
            error,
            onChange,
        )
        "date", "datetime" -> DateInput(label, value, field.fieldType == "datetime", error, onChange)
        else -> OutlinedTextField(
            value,
            onChange,
            Modifier.fillMaxWidth(),
            label = { Text(label) },
            isError = error != null,
            supportingText = error?.let { { Text(it) } },
            singleLine = field.fieldType == "number",
            keyboardOptions = KeyboardOptions(
                keyboardType = if (field.fieldType == "number") KeyboardType.Decimal else KeyboardType.Text,
            ),
        )
    }
}

private fun ContentResolver.describe(uri: Uri): PickedFile {
    val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
    val file = runCatching {
        query(uri, columns, null, null, null)?.use { cursor ->
            if (!cursor.moveToFirst()) return@use null
            PickedFile(uri, cursor.getString(0) ?: "file", if (cursor.isNull(1)) null else cursor.getLong(1))
        }
    }.getOrNull()
    return file ?: PickedFile(uri, uri.lastPathSegment?.substringAfterLast('/') ?: "file", null)
}

/** The picker filters by type, not by extension: anything if one of them is unknown. */
private fun mimeTypes(extensions: List<String>): Array<String> {
    val types = extensions.map { MimeTypeMap.getSingleton().getMimeTypeFromExtension(it.lowercase().removePrefix(".")) }
    return if (types.isEmpty() || null in types) arrayOf("*/*") else types.filterNotNull().distinct().toTypedArray()
}

@Composable
private fun UploadForm(
    prompt: UserPromptSpec,
    enabled: Boolean,
    onUpload: (List<PickedFile>) -> Unit,
    onCancel: () -> Unit,
) {
    val resolver = LocalContext.current.contentResolver
    var uris by rememberSaveable { mutableStateOf(emptyList<Uri>()) }
    val one = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { uris = listOf(it) }
    }
    val several = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked ->
        uris = (uris + picked).distinct()
    }
    val files = remember(uris) { uris.map(resolver::describe) }
    val wrong = files.filterNot { PromptPayloads.accepts(prompt.acceptedExtensions, it.name) }
    if (prompt.acceptedExtensions.isNotEmpty()) {
        SecondaryText("Accepted: ${prompt.acceptedExtensions.joinToString(", ")}")
    }
    files.forEach { file ->
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                listOfNotNull(file.name, file.size?.let(Formatters::fileSize)).joinToString(" · "),
                Modifier.weight(1f),
            )
            TextButton({ uris = uris - file.uri }) { Text("Remove") }
        }
    }
    if (wrong.isNotEmpty()) ErrorBox("Not an accepted file type: ${wrong.joinToString(", ") { it.name }}")
    OutlinedButton({
        val types = mimeTypes(prompt.acceptedExtensions)
        if (prompt.allowMultipleFiles) several.launch(types) else one.launch(types)
    }) {
        Icon(Icons.Outlined.AttachFile, contentDescription = null, Modifier.size(18.dp))
        Text(
            when {
                prompt.allowMultipleFiles -> "Choose files"
                files.isEmpty() -> "Choose a file"
                else -> "Choose another file"
            },
            Modifier.padding(start = 8.dp),
        )
    }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Button({ onUpload(files) }, enabled = enabled && files.isNotEmpty() && wrong.isEmpty()) { Text("Upload") }
        OutlinedButton(onCancel, enabled = enabled) { Text("Cancel prompt") }
    }
}
