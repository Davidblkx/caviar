package pt.davidpires.caviar

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import pt.davidpires.caviar.data.api.CaviarJson
import pt.davidpires.caviar.data.api.dto.PromptInputField
import pt.davidpires.caviar.ui.inbox.PromptPayloads

class ActionPromptPayloadTest {
    private fun json(text: String) = CaviarJson.parseToJsonElement(text)

    private fun field(type: String, required: Boolean = false, default: String? = null) = PromptInputField(
        name = type,
        label = type,
        fieldType = type,
        required = required,
        options = if (type == "select") listOf("train", "plane") else emptyList(),
        default = default?.let(::json),
    )

    private val all = listOf("text", "number", "bool", "select", "date", "datetime").map { field(it) }

    @Test
    fun `approves and rejects`() {
        assertEquals(json("""{"approved":true}"""), PromptPayloads.validation(true, "  "))
        assertEquals(json("""{"approved":false,"note":"too much"}"""), PromptPayloads.validation(false, " too much "))
    }

    @Test
    fun `cancels inputs and uploads`() {
        assertEquals(json("""{"cancelled":true}"""), PromptPayloads.cancelled())
    }

    @Test
    fun `sends every field type`() {
        val values = mapOf(
            "text" to "Lisbon", "number" to "12.5", "bool" to "true", "select" to "train",
            "date" to "2026-07-01", "datetime" to "2026-07-01T09:30",
        )
        val expected = """{"values":{"text":"Lisbon","number":12.5,"bool":true,"select":"train",
            "date":"2026-07-01","datetime":"2026-07-01T09:30"}}"""
        assertEquals(json(expected), PromptPayloads.input(all, values).payload)
        assertEquals("only the switch has a value", json("""{"values":{"bool":false}}"""), PromptPayloads.input(all, emptyMap()).payload)
    }

    @Test
    fun `reads numbers as people type them`() {
        fun number(text: String) =
            ((PromptPayloads.input(listOf(field("number")), mapOf("number" to text)).payload?.get("values") as? JsonObject)
                ?.get("number") as? JsonPrimitive)?.content
        assertEquals("42", number(" 42 "))
        assertEquals("-0.5", number("-0,5"))
        assertEquals("9007199254740993", number("9007199254740993"))
        for (bad in listOf("1,234.5", "abc", "NaN", "1f", "0x10", "1e999", "-")) assertNull(bad, number(bad))
    }

    @Test
    fun `reports missing required fields`() {
        val fields = all.map { it.copy(required = true) }
        val result = PromptPayloads.input(fields, mapOf("text" to " "))
        assertNull(result.payload)
        assertEquals(setOf("text", "number", "select", "date", "datetime"), result.errors.keys)
    }

    @Test
    fun `starts with the defaults`() {
        assertEquals("12.5", PromptPayloads.initialValue(field("number", default = "12.5")))
        assertEquals("true", PromptPayloads.initialValue(field("bool", default = "true")))
        assertEquals("false", PromptPayloads.initialValue(field("bool")))
        assertEquals("", PromptPayloads.initialValue(field("select", default = "\"boat\"")))
        assertEquals("2026-07-01", PromptPayloads.initialValue(field("date", default = "\"2026-07-01\"")))
        assertEquals("the server's time, not the device's", "2026-07-01T09:30",
            PromptPayloads.initialValue(field("datetime", default = "\"2026-07-01T09:30:00+01:00\"")))
        assertEquals("", PromptPayloads.initialValue(field("text", default = "null")))
    }

    @Test
    fun `separates the rejection from the details`() {
        assertEquals("bad", PromptPayloads.rejection(json("""{"error":"bad","a":1}""")))
        assertEquals(json("""{"a":1}"""), PromptPayloads.otherDetails(json("""{"error":"bad","a":1}""")))
        assertNull(PromptPayloads.otherDetails(json("""{"error":"bad"}""")))
        assertNull(PromptPayloads.rejection(json("[1]")))
        assertEquals(json("[1]"), PromptPayloads.otherDetails(json("[1]")))
    }

    @Test
    fun `checks file extensions`() {
        assertTrue(PromptPayloads.accepts(listOf(".pdf"), "Bill.PDF"))
        assertTrue(PromptPayloads.accepts(emptyList(), "x"))
        assertFalse(PromptPayloads.accepts(listOf(".pdf", "csv"), "pdf"))
    }
}
