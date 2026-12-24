package pt.davidpires.caviar.ui.inbox

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import pt.davidpires.caviar.data.api.dto.PromptInputField

/** Problems by field name; `payload` when there are none. */
data class FormResult(val errors: Map<String, String>, val payload: JsonObject?)

/** Answers to a job's prompt, as the server expects them. Form values are kept as text. */
object PromptPayloads {
    private val NUMBER = Regex("""[+-]?(\d+([.]\d*)?|[.]\d+)([eE][+-]?\d+)?""")
    private val DATE = Regex("""\d{4}-\d{2}-\d{2}""")
    private val DATE_TIME = Regex("""\d{4}-\d{2}-\d{2}T\d{2}:\d{2}""")

    fun validation(approved: Boolean, note: String): JsonObject = buildJsonObject {
        put("approved", approved)
        note.trim().ifEmpty { null }?.let { put("note", it) }
    }

    fun cancelled(): JsonObject = buildJsonObject { put("cancelled", true) }

    /** What the field shows before it is edited. Dates keep the server's wall-clock time. */
    fun initialValue(field: PromptInputField): String {
        val default = (field.default as? JsonPrimitive)?.contentOrNull.orEmpty()
        return when (field.fieldType) {
            "bool" -> (default == "true").toString()
            "select" -> default.takeIf { it in field.options }.orEmpty()
            "date" -> DATE.matchAt(default, 0)?.value.orEmpty()
            "datetime" -> DATE_TIME.matchAt(default, 0)?.value.orEmpty()
            else -> default
        }
    }

    fun input(fields: List<PromptInputField>, values: Map<String, String>): FormResult {
        val errors = mutableMapOf<String, String>()
        val result = mutableMapOf<String, JsonElement>()
        for (field in fields) {
            val text = values[field.name] ?: initialValue(field)
            when {
                field.fieldType == "bool" -> result[field.name] = JsonPrimitive(text == "true")
                text.isBlank() -> if (field.required) errors[field.name] = "Required"
                field.fieldType == "number" -> when (val number = number(text)) {
                    null -> errors[field.name] = "Enter a number"
                    else -> result[field.name] = number
                }
                else -> result[field.name] = JsonPrimitive(text)
            }
        }
        if (errors.isNotEmpty()) return FormResult(errors, null)
        return FormResult(emptyMap(), buildJsonObject { putJsonObject("values") { result.forEach { (k, v) -> put(k, v) } } })
    }

    /** Accepts a decimal comma, which is all some keyboards offer. */
    private fun number(text: String): JsonPrimitive? {
        val normal = text.trim().let { if ('.' in it) it else it.replace(',', '.') }
        if (!NUMBER.matches(normal)) return null
        normal.toLongOrNull()?.let { return JsonPrimitive(it) }
        return normal.toDoubleOrNull()?.takeIf { it.isFinite() }?.let { JsonPrimitive(it) }
    }

    /** Why the previous answer was rejected. */
    fun rejection(details: JsonElement?): String? =
        ((details as? JsonObject)?.get("error") as? JsonPrimitive)?.takeIf { it.isString }?.content

    /** The details without [rejection], which is shown on its own. `null` if nothing is left. */
    fun otherDetails(details: JsonElement?): JsonElement? = when {
        details == null || details == JsonNull -> null
        details is JsonObject && rejection(details) != null -> JsonObject(details - "error").takeIf { it.isNotEmpty() }
        else -> details
    }

    fun accepts(extensions: List<String>, fileName: String): Boolean =
        extensions.isEmpty() || extensions.any { fileName.lowercase().endsWith("." + it.lowercase().removePrefix(".")) }
}
