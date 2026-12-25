package de.schatter.android.ui.files

import android.graphics.ImageDecoder
import android.graphics.BitmapFactory
import android.os.Build
import android.util.LruCache
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.produceState
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import de.schatter.android.core.FileRef
import de.schatter.android.core.Said
import de.schatter.android.core.Server
import de.schatter.android.ui.app
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.max

/** What stands for a picture in the chat: [picture] once it is there, or [why] it is not. */
class Small(val picture: ImageBitmap? = null, val why: String? = null)

/** Thumbnails seen lately, 32 MB of them, so that going through a channel does not decode them anew. */
private val seen = object : LruCache<String, ImageBitmap>(32 * 1024 * 1024) {
    override fun sizeOf(key: String, value: ImageBitmap) = value.asAndroidBitmap().allocationByteCount
}

/** The thumbnail with this hash, fetched, checked and decoded; asked for again when the connection is back. */
@Composable
fun smallPicture(server: Server, hash: String): State<Small> {
    val core = app.core
    return produceState(Small(seen[hash]), server.address, hash, server.ready) {
        if (value.picture != null) return@produceState
        value = try {
            val picture = decodeSmall(core.fetch(server.address, FileRef(hash, hash, "thumb")))
            picture?.let { seen.put(hash, it) }
            Small(picture, if (picture == null) "core.file.notLoaded" else null)
        } catch (e: Said) {
            Small(why = e.key)
        }
    }
}

private const val MOST = 1024 * 1024
private const val SIDE = 1024

/** Whether [b] begins as one of the four kinds of picture a server keeps a thumbnail as. */
private fun isPicture(b: ByteArray): Boolean {
    fun at(i: Int, text: String) = text.indices.all { b.getOrNull(i + it) == text[it].code.toByte() }
    return at(0, "\u0089PNG") || at(0, "\u00FF\u00D8\u00FF") || at(0, "GIF8") || (at(0, "RIFF") && at(8, "WEBP"))
}

/** A thumbnail out of a file, however large that says it is: at most a megabyte is read, and 1024 pixels a side made. */
suspend fun decodeSmall(file: File): ImageBitmap? = withContext(Dispatchers.IO) {
    try {
        if (file.length() > MOST) return@withContext null
        val bytes = file.readBytes()
        if (!isPicture(bytes)) return@withContext null
        if (Build.VERSION.SDK_INT >= 28) {
            ImageDecoder.decodeBitmap(ImageDecoder.createSource(java.nio.ByteBuffer.wrap(bytes))) { decoder, info, _ ->
                val longest = max(info.size.width, info.size.height)
                if (longest > SIDE) decoder.setTargetSize(max(1, info.size.width * SIDE / longest), max(1, info.size.height * SIDE / longest))
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            }
        } else {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            var part = 1
            while (max(bounds.outWidth, bounds.outHeight) / part > SIDE) part *= 2
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = part })
        }?.asImageBitmap()
    } catch (_: Exception) {
        null
    } catch (_: OutOfMemoryError) {
        null
    }
}
