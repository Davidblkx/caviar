package pt.davidpires.caviar

import java.net.URLEncoder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import pt.davidpires.caviar.data.auth.PairingCredentials
import pt.davidpires.caviar.data.auth.PairingUriParser

class PairingUriParserTest {
    /** Encodes like JavaScript's `encodeURIComponent`, which the web UI uses. */
    private fun encode(text: String) = URLEncoder.encode(text, "UTF-8").replace("+", "%20")

    private fun uri(url: String, token: String) = "caviar://pair?url=${encode(url)}&token=${encode(token)}"

    @Test
    fun `reads valid codes`() {
        for ((url, expected) in listOf(
            "https://caviar.example.com" to "https://caviar.example.com",
            "http://192.168.1.10:8080/" to "http://192.168.1.10:8080",
            "https://home.example/caviar//" to "https://home.example/caviar",
            "http://caviar.tail1234.ts.net" to "http://caviar.tail1234.ts.net",
            "http://[fd00::1]:8080" to "http://[fd00::1]:8080",
        )) {
            assertEquals(PairingCredentials(expected, "cvr_abc"), PairingUriParser.parse(uri(url, "cvr_abc")).getOrThrow())
        }
        val token = "cvr_a+b/c&d=e%f é"
        assertEquals(token, PairingUriParser.parse(uri("https://c.example", token)).getOrThrow().token)
        assertEquals("a+b", PairingUriParser.parse("caviar://pair?url=https%3A%2F%2Fc.example&token=a+b").getOrThrow().token)
    }

    @Test
    fun `rejects anything else`() {
        for (text in listOf(
            "",
            "hello",
            "https://pair?url=https%3A%2F%2Fc.example&token=x",
            "caviar://other?url=https%3A%2F%2Fc.example&token=x",
            "caviar://pair",
            "caviar://pair?token=x",
            "caviar://pair?url=https%3A%2F%2Fc.example",
            uri("https://c.example", " "),
            uri("ftp://c.example", "x"),
            uri("https://", "x"),
            uri("javascript:alert(1)", "x"),
            uri("https://c.example?a=b", "x"),
            "caviar://pair?url=%zz&token=x",
        )) {
            assertTrue(text, PairingUriParser.parse(text).isFailure)
        }
    }
}
