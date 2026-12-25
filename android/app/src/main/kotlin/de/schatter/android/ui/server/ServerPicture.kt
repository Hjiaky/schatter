package de.schatter.android.ui.server

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Rect
import android.media.ExifInterface
import android.net.Uri
import android.util.Base64
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.core.text
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Hint
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.PageFrame
import de.schatter.android.ui.parts.Section
import de.schatter.android.ui.parts.Segments
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.RadiusS
import de.schatter.android.ui.theme.look
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.put
import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

// The server's picture: chosen on the phone, cut, made small enough, sent (`preparePicture` in
// client/src/lib/util.ts).

/** Longer side of what is sent. */
private const val WIDE_SIDE = 640
/** Longer side of what is held while it is cut: a phone's photo is many times that. */
private const val HELD_SIDE = 2048
private const val MAX_FILE = 64L shl 20

/** Bytes of a picture and pixels of its side, as the server says, within what can be meant. */
val Server.pictureLimits: Pair<Int, Int>
    get() = (info?.limits?.avatar?.takeIf { it > 0 } ?: (256 * 1024)).coerceAtMost(4 shl 20) to
        (info?.limits?.avatarSide?.takeIf { it > 0 } ?: 1024).coerceIn(16, 4096)

/** What came of a chosen file. */
sealed interface Chosen {
    /** To be cut. [clear]: parts of it can be seen through, and stay so. */
    class Still(val picture: Bitmap, val clear: Boolean) : Chosen
    /** A GIF is sent as it is: drawn again it would not move anymore. */
    class Moving(val bytes: ByteArray) : Chosen
    class Bad(val why: String) : Chosen
}

/** Reads a chosen picture, no larger than it is needed and the way up it was taken. */
suspend fun read(files: ContentResolver, uri: Uri, maxBytes: Int, maxSide: Int): Chosen = withContext(Dispatchers.IO) {
    try {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        files.openInputStream(uri)!!.use { BitmapFactory.decodeStream(it, null, size) }
        if (size.outWidth <= 0 || size.outHeight <= 0) return@withContext Chosen.Bad(t("core.picture.notRead"))
        if (size.outMimeType == "image/gif") {
            if (size.outWidth > maxSide || size.outHeight > maxSide) return@withContext Chosen.Bad(t("core.picture.gifSize", "pixels" to maxSide))
            val bytes = ByteArrayOutputStream()
            files.openInputStream(uri)!!.use { from ->
                val part = ByteArray(16384)
                while (bytes.size() <= maxBytes) {
                    val n = from.read(part)
                    if (n < 0) break
                    bytes.write(part, 0, n)
                }
            }
            return@withContext if (bytes.size() > maxBytes) Chosen.Bad(tooLarge(maxBytes)) else Chosen.Moving(bytes.toByteArray())
        }
        val known = files.openAssetFileDescriptor(uri, "r")?.use { it.length } ?: -1
        if (known > MAX_FILE) return@withContext Chosen.Bad(t("core.picture.notRead"))
        val options = BitmapFactory.Options()
        options.inSampleSize = 1
        while (max(size.outWidth, size.outHeight) / options.inSampleSize > HELD_SIDE) options.inSampleSize *= 2
        val held = files.openInputStream(uri)!!.use { BitmapFactory.decodeStream(it, null, options) }
            ?: return@withContext Chosen.Bad(t("core.picture.notRead"))
        val turn = try {
            files.openInputStream(uri)!!.use { ExifInterface(it) }.getAttributeInt(ExifInterface.TAG_ORIENTATION, 1)
        } catch (_: Exception) {
            1
        }
        Chosen.Still(turned(held, turn), held.hasAlpha())
    } catch (_: Exception) {
        Chosen.Bad(t("core.picture.notRead"))
    } catch (_: OutOfMemoryError) {
        Chosen.Bad(t("core.picture.notRead"))
    }
}

private fun tooLarge(maxBytes: Int) = t("core.picture.tooLarge", "size" to maxBytes / 1024)

private fun turned(picture: Bitmap, orientation: Int): Bitmap {
    val m = Matrix()
    when (orientation) {
        2 -> m.postScale(-1f, 1f)
        3 -> m.postRotate(180f)
        4 -> m.postScale(1f, -1f)
        5 -> { m.postRotate(90f); m.postScale(-1f, 1f) }
        6 -> m.postRotate(90f)
        7 -> { m.postRotate(270f); m.postScale(-1f, 1f) }
        8 -> m.postRotate(270f)
        else -> return picture
    }
    return Bitmap.createBitmap(picture, 0, 0, picture.width, picture.height, m, true)
}

/** The part of a picture that is taken: its middle and its width, in the picture's own pixels. */
data class Cut(val x: Float, val y: Float, val wide: Float) {
    /** Moved by a finger over a view [view] pixels wide, and grown by [zoom] around [at] in it; never beyond the picture. */
    fun moved(dx: Float, dy: Float, zoom: Float, atX: Float, atY: Float, view: Float, w: Int, h: Int, aspect: Float): Cut {
        val scale = wide / view
        // What is below the fingers stays there.
        val px = x + (atX - view / 2) * scale
        val py = y + (atY - view / aspect / 2) * scale
        val most = most(w, h, aspect)
        val next = (wide / zoom.coerceIn(0.1f, 10f)).coerceIn(min(most, max(32f, most / 8)), most)
        val s = next / view
        return Cut(px - (atX - view / 2) * s - dx * s, py - (atY - view / aspect / 2) * s - dy * s, next).within(w, h, aspect)
    }

    fun within(w: Int, h: Int, aspect: Float): Cut {
        val halfW = wide / 2
        val halfH = wide / aspect / 2
        return copy(x = x.coerceIn(min(halfW, w - halfW), max(halfW, w - halfW)), y = y.coerceIn(min(halfH, h - halfH), max(halfH, h - halfH)))
    }

    fun rect(w: Int, h: Int, aspect: Float): Rect {
        val cw = wide.roundToInt().coerceIn(1, w)
        val ch = (wide / aspect).roundToInt().coerceIn(1, h)
        val left = (x - cw / 2f).roundToInt().coerceIn(0, w - cw)
        val top = (y - ch / 2f).roundToInt().coerceIn(0, h - ch)
        return Rect(left, top, left + cw, top + ch)
    }

    companion object {
        /** How wide a part of this shape can be. */
        fun most(w: Int, h: Int, aspect: Float) = min(w.toFloat(), h * aspect)
        fun middle(w: Int, h: Int, aspect: Float) = Cut(w / 2f, h / 2f, most(w, h, aspect))
    }
}

/** The part as a file no heavier than [maxBytes]: smaller, and at last as a JPEG, until it is; or null. */
fun prepared(picture: Bitmap, part: Rect, clear: Boolean, maxBytes: Int, maxSide: Int): ByteArray? {
    val tries = buildList {
        for (side in listOf(WIDE_SIDE, 480, 320)) if (clear) add(Triple(side, Bitmap.CompressFormat.PNG, 100))
        add(Triple(WIDE_SIDE, Bitmap.CompressFormat.JPEG, 90))
        add(Triple(WIDE_SIDE, Bitmap.CompressFormat.JPEG, 75))
        add(Triple(320, Bitmap.CompressFormat.JPEG, 75))
        add(Triple(160, Bitmap.CompressFormat.JPEG, 70))
    }
    for ((side, format, quality) in tries) {
        val scale = min(1f, min(side, maxSide).toFloat() / max(part.width(), part.height()))
        val w = max(1, (part.width() * scale).roundToInt())
        val h = max(1, (part.height() * scale).roundToInt())
        val out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        android.graphics.Canvas(out).drawBitmap(picture, part, Rect(0, 0, w, h), Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG))
        val bytes = ByteArrayOutputStream().also { out.compress(format, quality, it) }
        out.recycle()
        if (bytes.size() in 1..maxBytes) return bytes.toByteArray()
    }
    return null
}

/** Gives the server this picture, or none; null, or what the server said instead. */
suspend fun Core.setIcon(server: String, file: ByteArray?): String? {
    val hash = file?.let { f -> MessageDigest.getInstance("SHA-256").digest(f).joinToString("") { "%02x".format(it) } }
    fun done() = server(server)?.info?.icon == hash
    // The server says nothing to a picture it has already.
    if (done()) return null
    val said = awaiting(server) { withTimeoutOrNull(20_000) {
        merge(
            servers.filter { done() }.map { null },
            // The request has no id: what is refused now is this.
            frames.onSubscription { ask(server, "set_icon") { put("data", file?.let { Base64.encodeToString(it, Base64.NO_WRAP) }) } }
                .filter { it.server == server && it.t == "error" && it.frame.text("ref") == null }
                .map { it.frame.text("message") ?: it.frame.text("code") ?: "" },
        ).map { Result.success(it) }.first()
    } }
    return if (said == null) "core.conn.noResponse" else said.getOrNull()
}

private enum class Shape(val aspect: Float?) { SQUARE(1f), WIDE(3f), WHOLE(null) }

/** Where a picture is moved below its frame until the right part shows. */
@Composable
fun CutPage(server: Server, still: Chosen.Still, asking: Asking, onBack: () -> Unit) {
    val core = app.core
    val picture = still.picture
    val image = remember(picture) { picture.asImageBitmap() }
    val (w, h) = picture.width to picture.height
    var shape by remember { mutableStateOf(Shape.SQUARE) }
    val aspect = shape.aspect ?: (w.toFloat() / h)
    var cut by remember(shape) { mutableStateOf(Cut.middle(w, h, aspect)) }
    PageFrame(
        t("dialogs.serverSettings.picture"), onBack,
        foot = {
            Refused(asking)
            Button(
                t("common.save"),
                {
                    val (bytes, side) = server.pictureLimits
                    asking.run(onBack) {
                        val file = withContext(Dispatchers.Default) { prepared(picture, cut.rect(w, h, aspect), still.clear, bytes, side) }
                        if (file == null) tooLarge(bytes) else core.setIcon(server.address, file)
                    }
                },
                Modifier.fillMaxWidth(), Kind.PRIMARY, server.ready && !asking.busy,
            )
        },
    ) {
        Section(null) {
            Segments(listOf(Shape.SQUARE to t("android.picture.square"), Shape.WIDE to t("android.picture.wide"), Shape.WHOLE to t("android.picture.whole")), shape, { shape = it })
            val label = t("dialogs.serverSettings.picture")
            Canvas(
                Modifier.fillMaxWidth().aspectRatio(aspect.coerceIn(0.5f, 4f)).clip(RoundedCornerShape(RadiusS)).background(look.fill)
                    .semantics { contentDescription = label }
                    .then(
                        if (shape == Shape.WHOLE) Modifier else Modifier.pointerInput(shape) {
                            detectTransformGestures { at, pan, zoom, _ ->
                                cut = cut.moved(pan.x, pan.y, zoom, at.x, at.y, size.width.toFloat(), w, h, aspect)
                            }
                        },
                    ),
            ) {
                val part = cut.rect(w, h, aspect)
                // A very long picture stands in the middle of its frame, whole.
                val fit = min(size.width / part.width(), size.height / part.height())
                val drawn = IntSize((part.width() * fit).roundToInt(), (part.height() * fit).roundToInt())
                drawImage(
                    image, IntOffset(part.left, part.top), IntSize(part.width(), part.height()),
                    IntOffset(((size.width - drawn.width) / 2).roundToInt(), ((size.height - drawn.height) / 2).roundToInt()), drawn,
                    filterQuality = FilterQuality.Medium,
                )
            }
            if (shape != Shape.WHOLE) Hint(t("android.picture.hint"))
        }
    }
}
