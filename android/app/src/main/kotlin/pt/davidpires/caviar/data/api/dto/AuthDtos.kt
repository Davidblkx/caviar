package pt.davidpires.caviar.data.api.dto

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Statuses, kinds and scopes are plain strings, so a value added by a newer server does not
// break an older app.

@Serializable
data class AuthMeResponse(val authenticated: Boolean, val kind: String, val scope: String)

@Serializable
data class ApiErrorResponse(val error: String, @SerialName("code") val code: String = "")
