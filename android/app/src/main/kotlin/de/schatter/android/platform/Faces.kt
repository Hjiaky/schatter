package de.schatter.android.platform

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Shader
import android.util.LruCache
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.core.text
import de.schatter.android.ui.parts.faceOf
import de.schatter.android.ui.parts.groundOf
import de.schatter.android.ui.parts.initials
import de.schatter.android.ui.parts.robot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** Pixels a side: as large as a notification shows a face on a sharp screen. */
private const val SIDE = 96
/** What a picture of someone's may be at most, in the file and once it is unpacked. */
private const val FILE_MAX = 1L shl 20
private const val SIDE_MAX = 4096

/**
 * People's faces as pictures, for where Compose does not draw: their own picture once it has been
 * fetched, until then what [de.schatter.android.ui.parts.Avatar] shows in its place. [onCame] is
 * told whose server a picture came for.
 */
class Faces(private val core: Core, scope: CoroutineScope, onCame: (server: String) -> Unit) {
    private val drawn = LruCache<String, Bitmap>(48)
    /** Pictures by their hash. */
    private val pictures = LruCache<String, Bitmap>(48)
    /** Asked for once: one that does not come is not asked for with every message. */
    private val asked = LruCache<String, Boolean>(200)

    init {
        scope.launch {
            core.mediaNews.collect { news ->
                val hash = news.text("hash")
                val server = news.text("server")
                val path = news.text("path")
                if (news.text("t") != "picture" || news.text("kind") != "avatar" || hash == null || server == null || path == null) return@collect
                if (asked[hash] == null || pictures[hash] != null) return@collect
                pictures.put(hash, withContext(Dispatchers.IO) { read(File(path)) } ?: return@collect)
                onCame(server)
            }
        }
    }

    fun of(server: Server?, user: String, faces: Boolean): Bitmap {
        val member = server?.members?.get(user)
        val bot = member?.bot == true
        val hash = member?.avatar?.takeIf { !bot }
        if (hash != null) {
            pictures[hash]?.let { return it }
            if (asked[hash] == null) {
                asked.put(hash, true)
                core.media.picture(server.address, "avatar", hash)
            }
        }
        val name = if (faces) "" else initials(server?.nameOf(user) ?: user)
        return drawn["$user $bot $name"] ?: draw(user, bot, name.ifEmpty { faceOf(user) }).also { drawn.put("$user $bot $name", it) }
    }

    private fun draw(user: String, bot: Boolean, text: String): Bitmap {
        val out = Bitmap.createBitmap(SIDE, SIDE, Bitmap.Config.ARGB_8888)
        if (bot) {
            // Smaller by what its aerial needs above it.
            val size = androidx.compose.ui.geometry.Size(SIDE.toFloat(), SIDE.toFloat())
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, androidx.compose.ui.graphics.Canvas(out.asImageBitmap()), size) {
                inset(SIDE * 0.1f, SIDE * 0.2f, SIDE * 0.1f, 0f) { robot(user) }
            }
            return out
        }
        val canvas = Canvas(out)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = groundOf(user).toArgb() }
        canvas.drawCircle(SIDE / 2f, SIDE / 2f, SIDE / 2f, paint)
        paint.color = android.graphics.Color.WHITE
        paint.textAlign = Paint.Align.CENTER
        paint.textSize = SIDE * 0.38f
        canvas.drawText(text, SIDE / 2f, SIDE / 2f - (paint.ascent() + paint.descent()) / 2, paint)
        return out
    }

    /** A picture out of the core's cache, no larger than it is shown, and round; null if it is none, or too large. */
    private fun read(file: File): Bitmap? = try {
        if (file.length() !in 1..FILE_MAX) null
        else {
            val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.path, size)
            val (w, h) = size.outWidth to size.outHeight
            if (w !in 1..SIDE_MAX || h !in 1..SIDE_MAX) null
            else BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = maxOf(1, minOf(w, h) / SIDE) })?.let(::round)
        }
    } catch (_: Exception) {
        null
    }

    private fun round(from: Bitmap): Bitmap {
        val out = Bitmap.createBitmap(SIDE, SIDE, Bitmap.Config.ARGB_8888)
        val scale = SIDE.toFloat() / minOf(from.width, from.height)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        paint.shader = BitmapShader(from, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply {
            setLocalMatrix(Matrix().apply { setScale(scale, scale); postTranslate((SIDE - from.width * scale) / 2, (SIDE - from.height * scale) / 2) })
        }
        Canvas(out).drawCircle(SIDE / 2f, SIDE / 2f, SIDE / 2f, paint)
        return out
    }
}
