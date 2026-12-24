package pt.davidpires.caviar.ui.common

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.content.FileProvider
import androidx.core.graphics.createBitmap
import androidx.core.view.WindowCompat
import coil3.compose.AsyncImage
import java.io.Closeable
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import pt.davidpires.caviar.data.local.OfflineFileCache
import pt.davidpires.caviar.ui.adaptive.EmptyState

/** Opens the file in another app, which may only read this one file. */
fun Context.openExternally(file: File, messages: Messages) {
    val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", file)
    val intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, OfflineFileCache.mimeType(file))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    try {
        startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        messages.show("No app can open this file")
    }
}

/** Shows a downloaded PDF or image over the whole screen, without a connection. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FileViewer(file: File, title: String, messages: Messages, onClose: () -> Unit) {
    val context = LocalContext.current
    Dialog(onClose, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        // A dialog's window does not follow the app's theme.
        val view = LocalView.current
        val lightBars = MaterialTheme.colorScheme.surface.luminance() > 0.5f
        SideEffect {
            (view.parent as? DialogWindowProvider)?.window?.let {
                val bars = WindowCompat.getInsetsController(it, view)
                bars.isAppearanceLightStatusBars = lightBars
                bars.isAppearanceLightNavigationBars = lightBars
            }
        }
        Scaffold(
            topBar = {
                TopAppBar(
                    title = { Text(title, maxLines = 1) },
                    navigationIcon = {
                        IconButton(onClose) { Icon(Icons.Default.Close, contentDescription = "Close the file") }
                    },
                    actions = {
                        IconButton({ context.openExternally(file, messages) }) {
                            Icon(Icons.AutoMirrored.Outlined.OpenInNew, contentDescription = "Open externally")
                        }
                    },
                )
            },
        ) { padding ->
            Box(Modifier.fillMaxSize().padding(padding).background(MaterialTheme.colorScheme.surfaceContainerHighest)) {
                val type = OfflineFileCache.mimeType(file)
                when {
                    type == "application/pdf" -> PdfPages(file)
                    type.startsWith("image/") -> ZoomableImage(file)
                    else -> EmptyState("This kind of file can only be opened in another app.")
                }
            }
        }
    }
}

/** `PdfRenderer` is not thread-safe and opens one page at a time. */
private class PdfDocument(file: File) : Closeable {
    private val lock = Mutex()
    private var closed = false
    private val descriptor = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    private val renderer = try {
        PdfRenderer(descriptor)
    } catch (e: Exception) {
        descriptor.close()
        throw e
    }

    /** Width divided by height of each page. */
    val ratios: List<Float> = List(renderer.pageCount) { index ->
        renderer.openPage(index).use { it.width.toFloat() / it.height }
    }

    suspend fun render(index: Int, width: Int): Bitmap? = withContext(Dispatchers.IO) {
        lock.withLock {
            if (closed) return@withLock null
            val bitmap = createBitmap(width, (width / ratios[index]).toInt().coerceIn(1, 4 * MAX_WIDTH))
            // Pages may be transparent.
            bitmap.eraseColor(android.graphics.Color.WHITE)
            renderer.openPage(index).use { it.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY) }
            bitmap
        }
    }

    suspend fun shutDown() = withContext(Dispatchers.IO) { lock.withLock { close() } }

    override fun close() {
        if (closed) return
        closed = true
        renderer.close()
        descriptor.close()
    }

    companion object {
        const val MAX_WIDTH = 2400
    }
}

@Composable
private fun PdfPages(file: File) {
    var document by remember(file) { mutableStateOf<PdfDocument?>(null) }
    val failure by produceState<String?>(null, file) {
        try {
            val opened = withContext(Dispatchers.IO) { PdfDocument(file) }
            document = opened
            try {
                kotlinx.coroutines.awaitCancellation()
            } finally {
                // Waits for the page being drawn.
                withContext(kotlinx.coroutines.NonCancellable) { opened.shutDown() }
            }
        } catch (_: SecurityException) {
            value = "This PDF needs a password. Open it in another app."
        } catch (_: IOException) {
            value = "This PDF cannot be shown. Try another app."
        }
    }
    val pages = document
    when {
        failure != null -> EmptyState(failure.orEmpty())
        pages == null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        else -> ZoomablePages(pages)
    }
}

@Composable
private fun ZoomablePages(document: PdfDocument) {
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var scale by remember { mutableFloatStateOf(1f) }
    var shift by remember { mutableFloatStateOf(0f) }
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
        val width = constraints.maxWidth
        fun zoom(to: Float, pan: Float) {
            scale = to.coerceIn(1f, 5f)
            val limit = width * (scale - 1) / 2
            shift = (shift + pan).coerceIn(-limit, limit)
        }
        val transform = rememberTransformableState { _, change, pan, _ ->
            zoom(scale * change, pan.x)
            scope.launch { list.dispatchRawDelta(-pan.y / scale) }
        }
        LazyColumn(
            Modifier.fillMaxSize()
                .transformable(transform, canPan = { scale > 1f })
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { zoom(if (scale > 1f) 1f else 2.5f, 0f) }) }
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                    translationX = shift
                },
            state = list,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            items(document.ratios.size) { index ->
                // Sharper once zoomed in, within what fits in memory.
                val target = (if (scale > 1.5f) width * 2 else width).coerceIn(1, PdfDocument.MAX_WIDTH)
                val bitmap by produceState<Bitmap?>(null, index, target) {
                    value = document.render(index, target) ?: value
                }
                Box(Modifier.fillMaxWidth().aspectRatio(document.ratios[index]).background(Color.White)) {
                    bitmap?.let {
                        Image(
                            it.asImageBitmap(),
                            contentDescription = "Page ${index + 1} of ${document.ratios.size}",
                            Modifier.fillMaxSize(),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ZoomableImage(file: File) {
    var scale by remember { mutableFloatStateOf(1f) }
    var x by remember { mutableFloatStateOf(0f) }
    var y by remember { mutableFloatStateOf(0f) }
    var failed by remember(file) { mutableStateOf(false) }
    if (failed) {
        EmptyState("This image cannot be shown. Try another app.")
        return
    }
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
        fun zoom(to: Float, panX: Float, panY: Float) {
            scale = to.coerceIn(1f, 6f)
            val limitX = constraints.maxWidth * (scale - 1) / 2
            val limitY = constraints.maxHeight * (scale - 1) / 2
            x = (x + panX).coerceIn(-limitX, limitX)
            y = (y + panY).coerceIn(-limitY, limitY)
        }
        val transform = rememberTransformableState { _, change, pan, _ -> zoom(scale * change, pan.x, pan.y) }
        AsyncImage(
            file,
            contentDescription = "The file",
            Modifier.fillMaxSize()
                .transformable(transform)
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { zoom(if (scale > 1f) 1f else 2.5f, 0f, 0f) }) }
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                    translationX = x
                    translationY = y
                },
            contentScale = ContentScale.Fit,
            onError = { failed = true },
        )
    }
}
