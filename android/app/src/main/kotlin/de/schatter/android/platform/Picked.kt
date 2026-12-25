package de.schatter.android.platform

import android.content.ContentResolver
import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.compose.ui.unit.IntSize
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.files.formatBytes
import de.schatter.android.ui.files.safeFileName
import de.schatter.android.ui.parts.decode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.util.UUID
import kotlin.coroutines.coroutineContext
import kotlin.math.max
import kotlin.math.roundToInt

/** Why a file was not taken: a key of the words, with what to fill in. */
class NotTaken(val key: String, vararg val values: Pair<String, Any?>) : Exception(key)

/** A file chosen to be sent: a copy of the app's own, until [drop]. */
class Picked(
    val file: File,
    val name: String,
    val mime: String,
    /** A small picture of it, to be sent with it. */
    val thumb: File? = null,
    /** The size of a picture as it is shown. */
    val width: Int? = null,
    val height: Int? = null,
) {
    val size: Long = file.length()

    fun drop() {
        file.delete()
        thumb?.delete()
    }
}

/** Where copies wait to be sent. What lies there when the app starts belongs to nobody any more. */
class PickedFolder(private val context: Context) {
    private val folder = File(context.cacheDir, "outgoing")

    fun clear() {
        folder.deleteRecursively()
    }

    private fun place(): File {
        folder.mkdirs()
        // Never named by whoever gives it.
        return File(folder, UUID.randomUUID().toString())
    }

    /** The name [uri] goes by, before anything is read. */
    suspend fun nameOf(uri: Uri): String = withContext(Dispatchers.IO) { displayName(uri) }

    private fun displayName(uri: Uri): String {
        val told = try {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null }
        } catch (_: Exception) {
            null
        }
        return safeFileName(told ?: uri.lastPathSegment ?: "")
    }

    /**
     * Copies what is at [uri] into the app: at most [max] bytes, never an identity, a photo in the
     * format of a few phones (HEIC) as a JPEG. Throws [NotTaken].
     * [opened] is what is there, if it is open already.
     */
    suspend fun take(uri: Uri, max: Long, opened: InputStream? = null): Picked = withContext(Dispatchers.IO) {
        if (opened == null && !mayOpen(uri)) throw NotTaken("chat.upload.failed")
        val name = displayName(uri)
        val file = place()
        try {
            val from = opened ?: context.contentResolver.openInputStream(uri) ?: throw NotTaken("chat.upload.failed")
            from.use { copy(it, file, max, name) }
            made(file, name, told = context.contentResolver.getType(uri))
        } catch (e: Exception) {
            file.delete()
            // What another app's provider throws is its own affair.
            throw e as? NotTaken ?: e as? kotlinx.coroutines.CancellationException ?: NotTaken("chat.upload.failed")
        }
    }

    /** Takes a photo the camera has put at [file]; it is moved here. */
    suspend fun takeOwn(file: File, name: String, max: Long): Picked = withContext(Dispatchers.IO) {
        val to = place()
        try {
            file.inputStream().use { copy(it, to, max, name) }
            made(to, name, told = null)
        } catch (e: java.io.IOException) {
            to.delete()
            throw NotTaken("chat.upload.failed")
        } catch (e: NotTaken) {
            to.delete()
            throw e
        } finally {
            file.delete()
        }
    }

    /** Opens what may be read only now. Null where that fails, as [take] will say. */
    fun open(uri: Uri): InputStream? = try {
        if (mayOpen(uri)) context.contentResolver.openInputStream(uri) else null
    } catch (_: Exception) {
        null
    }

    /**
     * An address may come from another app, and this one opens it with its own rights: a path, or
     * something this app keeps itself, would be handed out with them. Neither is taken.
     */
    private fun mayOpen(uri: Uri): Boolean {
        // Android takes a user's number before it (`0@…`) and goes to the same place.
        val whose = uri.authority?.substringAfterLast('@') ?: return false
        return uri.scheme == ContentResolver.SCHEME_CONTENT && whose != context.packageName && !whose.startsWith(context.packageName + ".")
    }

    private suspend fun copy(from: InputStream, to: File, max: Long, name: String) {
        var size = 0L
        val buffer = ByteArray(64 * 1024)
        to.outputStream().use { out ->
            while (true) {
                coroutineContext.ensureActive()
                val n = from.read(buffer)
                if (n < 0) break
                size += n
                if (size > max) throw NotTaken("chat.file.tooLarge", "name" to name, "size" to formatBytes(max))
                out.write(buffer, 0, n)
            }
        }
        if (size == 0L) throw NotTaken("chat.file.empty", "name" to name)
    }

    private fun made(file: File, name: String, told: String?): Picked {
        if (holdsIdentity(file)) throw NotTaken("settings.identity.neverSent")
        val mime = mimeOf(name, told)
        if (!mime.startsWith("image/")) return Picked(file, name, mime)
        if (mime == "image/heic" || mime == "image/heif") jpegOf(file)?.let { jpeg ->
            file.delete()
            return withThumb(jpeg, safeFileName(name.substringBeforeLast('.') + ".jpg"), "image/jpeg")
        }
        return withThumb(file, name, mime)
    }

    /**
     * No other client shows HEIC, so it goes as a JPEG, which says nothing of where it was taken.
     * Its longest side is [JPEG_SIDE] at most: decoded, a picture takes four bytes a pixel.
     */
    private fun jpegOf(file: File): File? {
        val picture = decoded(file, JPEG_SIDE)?.first ?: return null
        val to = place()
        val written = to.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 92, it) }
        picture.recycle()
        if (!written) to.delete()
        return to.takeIf { written }
    }

    private fun withThumb(file: File, name: String, mime: String): Picked {
        val (small, size) = decoded(file, THUMB_SIDE) ?: return Picked(file, name, mime)
        val bytes = thumbnail(small)
        small.recycle()
        if (bytes == null || size.first > 65535 || size.second > 65535) return Picked(file, name, mime)
        val thumb = place().apply { writeBytes(bytes) }
        return Picked(file, name, mime, thumb, size.first, size.second)
    }

    companion object {
        /** As the web client makes them. */
        private const val THUMB_SIDE = 480
        private const val THUMB_BYTES = 64 * 1024
        private const val JPEG_SIDE = 4096
        private const val IDENTITY_MOST = 64 * 1024

        private fun thumbnail(picture: Bitmap): ByteArray? {
            @Suppress("DEPRECATION")
            val webp = if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
            for (format in listOf(webp, Bitmap.CompressFormat.JPEG)) for (quality in listOf(85, 70, 50, 30)) {
                val out = ByteArrayOutputStream()
                if (picture.compress(format, quality, out) && out.size() in 1..THUMB_BYTES) return out.toByteArray()
            }
            return null
        }

        /**
         * The picture in [file], upright, no longer than [side] on its longest side, and the size it
         * has in full; null for what does not decode.
         */
        private fun decoded(file: File, side: Int): Pair<Bitmap, Pair<Int, Int>>? {
            decode(file, IntSize(side, side))?.let { return it.bitmap to (it.width to it.height) }
            // Of a kind no message shows, but a phone takes photos in: this one's own, so it may be read.
            if (Build.VERSION.SDK_INT < 28) return null
            return try {
                var size = 0 to 0
                val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
                    size = info.size.width to info.size.height
                    val scale = minOf(1f, side.toFloat() / max(size.first, size.second))
                    decoder.setTargetSize(max(1, (size.first * scale).roundToInt()), max(1, (size.second * scale).roundToInt()))
                    decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                }
                bitmap to size
            } catch (_: Exception) {
                null
            } catch (_: OutOfMemoryError) {
                null
            }
        }

        /** What a file is: as it was said, else by the end of its name, as a browser tells it. */
        fun mimeOf(name: String, told: String?): String {
            val known = told?.lowercase()?.takeIf { Regex("[a-z0-9.+-]{1,40}/[a-z0-9.+-]{1,59}").matches(it) && it != "application/octet-stream" }
            return known ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"
        }

        /** Whether a file is an identity, told by what is in it (client/src/lib/idfile.ts): it holds a key and is never sent. */
        fun holdsIdentity(file: File): Boolean {
            if (file.length() > IDENTITY_MOST) return false
            val o = try {
                WireJson.parseToJsonElement(file.readText()) as? JsonObject
            } catch (_: Exception) {
                null
            } ?: return false
            return o.text("type") == "schatter-identity" || "secret" in o || "secretKey" in o
        }
    }
}
