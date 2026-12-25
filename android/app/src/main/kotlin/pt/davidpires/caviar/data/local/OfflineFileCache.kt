package pt.davidpires.caviar.data.local

import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.ResponseBody
import pt.davidpires.caviar.data.api.CaviarApi
import pt.davidpires.caviar.data.api.orThrow

data class CacheUsage(val ticketFiles: Int, val bytes: Long)

/** Files downloaded from the server: tickets are kept, invoice files may be evicted by the system. */
class OfflineFileCache(filesDir: File, cacheDir: File, private val api: CaviarApi) {
    private val tickets = File(filesDir, "ticket_cache")
    private val invoices = File(cacheDir, "invoice_cache")

    fun getCachedTicketFile(fileId: String): File? = find(tickets, fileId)

    suspend fun downloadTicketFile(
        fileId: String,
        fileName: String?,
        mimeType: String?,
        maxBytes: Long = Long.MAX_VALUE,
    ): File = getCachedTicketFile(fileId) ?: download(tickets, fileId, fileName, mimeType, maxBytes)

    suspend fun invoiceFile(fileId: String): File =
        find(invoices, fileId) ?: download(invoices, fileId, null, null, Long.MAX_VALUE)

    /** Deletes tickets that no event has any more. */
    fun retainTickets(fileIds: Set<String>) {
        tickets.listFiles()
            ?.filter { it.extension != PARTIAL && it.name.substringBefore('.') !in fileIds }
            ?.forEach { it.delete() }
    }

    fun usage(): CacheUsage {
        val ticketFiles = tickets.listFiles().orEmpty()
        val bytes = (ticketFiles.asList() + invoices.listFiles().orEmpty()).sumOf { it.length() }
        return CacheUsage(ticketFiles.size, bytes)
    }

    fun clearCache() {
        tickets.deleteRecursively()
        invoices.deleteRecursively()
    }

    private fun find(dir: File, fileId: String): File? =
        dir.listFiles()?.find { it.name.substringBeforeLast('.') == fileId && it.extension != PARTIAL }

    private suspend fun download(
        dir: File,
        fileId: String,
        fileName: String?,
        mimeType: String?,
        maxBytes: Long,
    ): File = withContext(Dispatchers.IO) {
        require(FILE_ID.matches(fileId)) { "Invalid file id" }
        val response = api.file(fileId).orThrow()
        val body = response.body() ?: throw IOException("The file is empty")
        body.use {
            val name = fileName ?: response.headers()["Content-Disposition"]?.let(::dispositionFileName)
            val type = mimeType ?: body.contentType()?.let { "${it.type}/${it.subtype}" }
            dir.mkdirs()
            // Renamed once complete, so an interrupted download is never taken for the file.
            val partial = File.createTempFile("$fileId-", ".$PARTIAL", dir)
            try {
                copyLimited(body, partial, maxBytes)
                val target = File(dir, "$fileId.${extension(name, type)}")
                if (!partial.renameTo(target)) throw IOException("Could not save the file")
                target
            } finally {
                partial.delete()
            }
        }
    }

    private fun copyLimited(body: ResponseBody, target: File, maxBytes: Long) {
        if (body.contentLength() > maxBytes) throw IOException("The file is too large")
        var total = 0L
        body.byteStream().use { input ->
            target.outputStream().use { output ->
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    val read = input.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > maxBytes) throw IOException("The file is too large")
                    output.write(buffer, 0, read)
                }
            }
        }
    }

    companion object {
        private const val PARTIAL = "part"
        private val FILE_ID = Regex("[0-9a-zA-Z-]{1,64}")
        private val MIME_TYPES = mapOf(
            "pdf" to "application/pdf",
            "png" to "image/png",
            "jpg" to "image/jpeg",
            "jpeg" to "image/jpeg",
            "webp" to "image/webp",
            "gif" to "image/gif",
            "txt" to "text/plain",
            "csv" to "text/csv",
            "pkpass" to "application/vnd.apple.pkpass",
        )

        fun mimeType(file: File): String = MIME_TYPES[file.extension.lowercase()] ?: "application/octet-stream"

        internal fun extension(fileName: String?, mimeType: String?): String {
            val fromName = fileName?.substringAfterLast('.', "")?.lowercase().orEmpty()
            if (Regex("[a-z0-9]{1,8}").matches(fromName) && fromName != PARTIAL) return fromName
            return MIME_TYPES.entries.find { it.value == mimeType?.lowercase() }?.key ?: "bin"
        }

        internal fun dispositionFileName(header: String): String? =
            Regex("filename=\"?([^\";]+)\"?").find(header)?.groupValues?.get(1)
    }
}
