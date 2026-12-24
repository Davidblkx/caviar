package pt.davidpires.caviar

import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import pt.davidpires.caviar.ui.pairing.QrDecoder

class QrDecoderTest {
    @Test
    fun `reads a code from a camera image with row padding`() {
        val text = "caviar://pair?url=https%3A%2F%2Fcaviar.example.com&token=cvr_synthetic"
        val size = 300
        val stride = 320
        val code = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size)
        val luma = ByteArray(stride * size) { i ->
            val x = i % stride
            if (x < size && code[x, i / stride]) 0 else 255.toByte()
        }
        val decoder = QrDecoder()
        assertNull(decoder.decode(ByteArray(stride * size) { 127 }, stride, size, size))
        assertEquals("works after a miss", text, decoder.decode(luma, stride, size, size))
    }
}
