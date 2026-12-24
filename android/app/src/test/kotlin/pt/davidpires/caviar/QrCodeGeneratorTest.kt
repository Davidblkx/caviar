package pt.davidpires.caviar

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import pt.davidpires.caviar.ui.common.QrCode
import pt.davidpires.caviar.ui.pairing.QrDecoder

class QrCodeGeneratorTest {
    /** Draws the code and reads it again. */
    private fun scan(text: String): String? {
        val matrix = QrCode.matrix(text)!!
        val scale = 4
        val size = matrix.width * scale
        val luma = ByteArray(size * size) { i ->
            if (matrix[i % size / scale, i / size / scale]) 0 else 255.toByte()
        }
        return QrDecoder().decode(luma, size, size, size)
    }

    @Test
    fun `codes can be scanned`() {
        for (text in listOf("TICKET-0001", "https://example.com/t?id=1&x=ã", "bilhete 🎫 日本", "x".repeat(1500))) {
            assertEquals(text, scan(text))
        }
    }

    @Test
    fun `has a quiet zone`() {
        val matrix = QrCode.matrix("TICKET-0001")!!
        for (i in 0 until matrix.width) for (edge in 0 until 4) {
            assertFalse(matrix[i, edge] || matrix[edge, i])
        }
    }

    @Test
    fun `refuses what does not fit`() {
        assertNull(QrCode.matrix(""))
        assertNull(QrCode.matrix("x".repeat(5000)))
        assertNotNull(QrCode.matrix(" "))
    }
}
