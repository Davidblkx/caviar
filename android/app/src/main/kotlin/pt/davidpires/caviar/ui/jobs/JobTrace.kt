package pt.davidpires.caviar.ui.jobs

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import pt.davidpires.caviar.data.api.CaviarJson
import pt.davidpires.caviar.data.api.dto.TraceStep

/** `output`: only on the last run of a node, since the server keeps one result per node. */
data class TraceItem(val step: TraceStep, val output: JsonElement?)

/** Steps in the order they ran. Entries that cannot be read are left out. */
fun parseTrace(trace: JsonElement, results: JsonElement = JsonNull): List<TraceItem> {
    val steps = (trace as? JsonArray).orEmpty()
        .mapNotNull { runCatching { CaviarJson.decodeFromJsonElement<TraceStep>(it) }.getOrNull() }
    val last = steps.withIndex().associate { (index, step) -> step.nodeId to index }
    return steps.mapIndexed { index, step ->
        val result = (results as? JsonObject)?.get(step.nodeId) as? JsonObject
        val output = result?.get("value")?.takeIf { it != JsonNull }
        TraceItem(step, output.takeIf { last[step.nodeId] == index && step.outcome in WITH_OUTPUT })
    }
}

private val WITH_OUTPUT = setOf("next", "complete")
