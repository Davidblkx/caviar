package pt.davidpires.caviar.ui.common

import android.view.WindowManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfo
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.WriterException
import com.google.zxing.common.BitMatrix
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel

object QrCode {
    private const val QUIET_ZONE = 4

    /** One cell per module, with the quiet zone. `null` if the text is empty or too long for a QR code. */
    fun matrix(text: String): BitMatrix? {
        if (text.isEmpty()) return null
        val hints = buildMap<EncodeHintType, Any> {
            put(EncodeHintType.ERROR_CORRECTION, ErrorCorrectionLevel.M)
            put(EncodeHintType.MARGIN, QUIET_ZONE)
            // Declaring a character set confuses some scanners, so only when it is needed.
            if (!Charsets.ISO_8859_1.newEncoder().canEncode(text)) put(EncodeHintType.CHARACTER_SET, "UTF-8")
        }
        return try {
            QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 0, 0, hints)
        } catch (_: WriterException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }
    }
}

/** Drawn with whole pixels per module, so that the edges are sharp. */
@Composable
private fun QrImage(matrix: BitMatrix, description: String, modifier: Modifier) {
    Canvas(modifier.aspectRatio(1f).background(Color.White).semantics { contentDescription = description }) {
        val module = maxOf(1, (size.minDimension / matrix.width).toInt()).toFloat()
        val start = ((size.minDimension - module * matrix.width) / 2).toInt().toFloat()
        for (y in 0 until matrix.height) {
            var x = 0
            while (x < matrix.width) {
                if (!matrix[x, y]) {
                    x++
                    continue
                }
                val from = x
                while (x < matrix.width && matrix[x, y]) x++
                drawRect(
                    Color.Black,
                    Offset(start + from * module, start + y * module),
                    Size((x - from) * module, module),
                )
            }
        }
    }
}

/** A QR code made on this device: black on white in any theme, and without a connection. */
@Composable
fun QrCodeCard(content: String, title: String) {
    val matrix = remember(content) { QrCode.matrix(content) }
    var fullScreen by rememberSaveable(content) { mutableStateOf(false) }
    if (matrix == null) {
        ErrorBox("This code cannot be shown as a QR code: $content")
        return
    }
    val description = "QR code: $title"
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        QrImage(
            matrix,
            description,
            Modifier.widthIn(max = 280.dp).background(Color.White, RoundedCornerShape(16.dp)).padding(8.dp)
                .clickable(onClickLabel = "Show full screen") { fullScreen = true },
        )
        OutlinedButton({ fullScreen = true }) { Text("Full screen, bright") }
    }
    if (fullScreen) BrightQrCode(matrix, title, description) { fullScreen = false }
}

/** For the scanner at the door. The brightness belongs to this window and ends with it. */
@Composable
private fun BrightQrCode(matrix: BitMatrix, title: String, description: String, onClose: () -> Unit) {
    // Of the activity's window, which covers the same area as the dialog's.
    val hinge = currentWindowAdaptiveInfo().windowPosture.hingeList.firstOrNull()
    Dialog(onClose, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val view = LocalView.current
        SideEffect {
            (view.parent as? DialogWindowProvider)?.window?.let { window ->
                window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                window.attributes = window.attributes.apply { screenBrightness = 1f }
            }
        }
        Box(Modifier.fillMaxSize().background(Color.White).clickable(onClickLabel = "Close", onClick = onClose)) {
            // The half before the fold: a code across it does not scan.
            val half = with(LocalDensity.current) {
                when {
                    hinge == null -> Modifier.fillMaxSize()
                    hinge.isVertical -> Modifier.fillMaxHeight().width(hinge.bounds.left.toDp())
                    else -> Modifier.fillMaxWidth().height(hinge.bounds.top.toDp())
                }
            }
            Column(
                half.safeDrawingPadding().padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(title, color = Color.Black, textAlign = TextAlign.Center)
                QrImage(matrix, description, Modifier.widthIn(max = 320.dp).weight(1f, fill = false))
                Text("Tap anywhere to close", color = Color.DarkGray)
            }
        }
    }
}
