package pt.davidpires.caviar.data.auth

import java.net.URI
import java.net.URLDecoder

data class PairingCredentials(val serverUrl: String, val token: String)

/** Reads the `caviar://pair?url=…&token=…` QR code shown by the web UI. */
object PairingUriParser {
    fun parse(text: String): Result<PairingCredentials> = runCatching {
        val uri = runCatching { URI(text.trim()) }.getOrNull()
        require(uri != null && uri.scheme.equals("caviar", true) && uri.host.equals("pair", true)) {
            "This is not a Caviar pairing code"
        }
        val params = uri.rawQuery.orEmpty().split('&').associate {
            // `+` is a plus sign in percent-encoded values, not a space.
            val value = it.substringAfter('=', "").replace("+", "%2B")
            it.substringBefore('=') to URLDecoder.decode(value, "UTF-8")
        }
        credentials(params["url"].orEmpty(), params["token"].orEmpty()).getOrThrow()
    }

    /** Checks and normalizes credentials, scanned or typed. */
    fun credentials(serverUrl: String, token: String): Result<PairingCredentials> = runCatching {
        val url = serverUrl.trim().trimEnd('/')
        val uri = runCatching { URI(url) }.getOrNull()
        require(uri != null && uri.scheme?.lowercase() in setOf("http", "https") && !uri.host.isNullOrEmpty()) {
            "The server URL must start with http:// or https://"
        }
        require(uri.rawQuery == null && uri.rawFragment == null) {
            "The server URL must not have a query or fragment"
        }
        require(token.isNotBlank()) { "The API token is missing" }
        PairingCredentials(url, token.trim())
    }
}
