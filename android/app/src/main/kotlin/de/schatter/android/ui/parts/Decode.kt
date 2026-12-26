package de.schatter.android.ui.parts

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.drawable.AnimatedImageDrawable
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.ui.unit.IntSize
import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

// What a server or a sender calls a picture is turned into one here, within bounds: a few bytes
// can say that they are a picture of any size.

/** The longest side, and the most pixels, of a picture that is decoded: a photo of 50 megapixels is one. */
const val MAX_SIDE = 16_384
const val MAX_PIXELS = 51_000_000L
/** A side of a picture that moves: it cannot be decoded smaller than it is, and is held a few times over. */
const val MAX_MOVING = 2048

/** A picture in memory. [width] and [height] are those it has in its file, upright. */
class Decoded(val bitmap: Bitmap, val width: Int, val height: Int, val moves: Boolean) {
    val bytes: Int get() = bitmap.allocationByteCount
}

private fun ByteArray.has(at: Int, text: String) = text.indices.all { getOrNull(at + it) == text[it].code.toByte() }

/** What a file is by its own first bytes, whatever anyone says of it: one of the kinds that are shown, or null. AVIF is one where the phone decodes it (since Android 12). */
fun pictureType(head: ByteArray): String? = when {
    head.has(0, "\u0089PNG\r\n\u001a\n") -> "image/png"
    head.has(0, "\u00ff\u00d8\u00ff") -> "image/jpeg"
    head.has(0, "GIF87a") || head.has(0, "GIF89a") -> "image/gif"
    head.has(0, "RIFF") && head.has(8, "WEBP") -> "image/webp"
    head.has(4, "ftypavif") || head.has(4, "ftypavis") -> "image/avif"
    else -> null
}

/** The first bytes of a file, as many as [pictureType] and [decode] look at. */
fun headOf(file: File): ByteArray = file.inputStream().use { input ->
    val head = ByteArray(32)
    var at = 0
    while (at < head.size) {
        val n = input.read(head, at, head.size - at)
        if (n < 0) break
        at += n
    }
    head.copyOf(at)
}

/** The size of [w] by [h] made to fit [fit]; nothing is made larger, or gone. */
internal fun fitted(w: Int, h: Int, fit: IntSize): IntSize {
    val scale = min(1.0, min(fit.width.toDouble() / w, fit.height.toDouble() / h))
    return IntSize(max(1, (w * scale).roundToInt()), max(1, (h * scale).roundToInt()))
}

/** The picture in [file], no larger than [fit] needs; null for what is none, or is beyond the bounds. Not for the main thread. */
fun decode(file: File, fit: IntSize): Decoded? = try {
    val head = headOf(file)
    pictureType(head)?.let { decode(file, fit, it, head) }
} catch (_: Exception) {
    null
} catch (_: OutOfMemoryError) {
    null
}

private fun decode(file: File, fit: IntSize, type: String, head: ByteArray): Decoded? {
    val about = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, about)
    val (w, h) = about.outWidth to about.outHeight
    if (w !in 1..MAX_SIDE || h !in 1..MAX_SIDE || w.toLong() * h > MAX_PIXELS) return null
    // A phone's photo lies on its side and says so.
    val turn = if (type == "image/jpeg") orientation(file) else 1
    val onSide = turn in 5..8
    val (uw, uh) = if (onSide) h to w else w to h
    val to = fitted(uw, uh, fit)
    val whole = BitmapFactory.decodeFile(
        file.path,
        BitmapFactory.Options().apply {
            // Halved while it is read, as often as still leaves enough.
            inSampleSize = Integer.highestOneBit(max(1, min(uw / to.width, uh / to.height)))
            inPreferredConfig = Bitmap.Config.ARGB_8888
            inPreferredColorSpace = ColorSpace.get(ColorSpace.Named.SRGB)
        },
    ) ?: return null
    val moves = max(w, h) <= MAX_MOVING &&
        (type == "image/gif" || (type == "image/webp" && head.has(12, "VP8X") && head.getOrElse(20) { 0 }.toInt() and 2 != 0))
    if (turn !in 2..8 && whole.width == to.width && whole.height == to.height) return Decoded(whole, uw, uh, moves)
    val place = Matrix().apply {
        when (turn) {
            2 -> setScale(-1f, 1f)
            3 -> setRotate(180f)
            4 -> setScale(1f, -1f)
            5 -> { setRotate(90f); postScale(-1f, 1f) }
            6 -> setRotate(90f)
            7 -> { setRotate(-90f); postScale(-1f, 1f) }
            8 -> setRotate(-90f)
        }
        val now = RectF(0f, 0f, whole.width.toFloat(), whole.height.toFloat()).also(::mapRect)
        postTranslate(-now.left, -now.top)
        postScale(to.width / now.width(), to.height / now.height())
    }
    val out = Bitmap.createBitmap(to.width, to.height, Bitmap.Config.ARGB_8888)
    Canvas(out).drawBitmap(whole, place, Paint(Paint.FILTER_BITMAP_FLAG))
    whole.recycle()
    return Decoded(out, uw, uh, moves)
}

/**
 * How a JPEG lies, 1 to 8, as its Exif says; 1 where it says nothing that can be read. Read here
 * as the web client reads it (`orientation` in files.ts): what Android reads changed over its versions.
 */
internal fun orientation(file: File): Int = RandomAccessFile(file, "r").use { input ->
    var at = 2L
    repeat(100) {
        if (at + 4 > input.length()) return 1
        input.seek(at)
        val marker = input.readUnsignedShort()
        val length = input.readUnsignedShort()
        // The picture itself begins, or this is no segment.
        if (marker == 0xffda || marker shr 8 != 0xff || length < 2) return 1
        if (marker == 0xffe1 && at + 2 + length <= input.length()) {
            val body = ByteArray(length - 2).also(input::readFully)
            if (body.has(0, "Exif\u0000\u0000")) return orientation(ByteBuffer.wrap(body, 6, body.size - 6).slice())
        }
        at += 2 + length
    }
    1
}

private fun orientation(tiff: ByteBuffer): Int {
    if (tiff.limit() < 16) return 1
    tiff.order(if (tiff.getShort(0).toInt() == 0x4949) ByteOrder.LITTLE_ENDIAN else ByteOrder.BIG_ENDIAN)
    val list = tiff.getInt(4)
    if (list < 8 || list > tiff.limit() - 2) return 1
    for (n in 0 until (tiff.getShort(list).toInt() and 0xffff)) {
        val entry = list + 2 + n * 12
        if (entry + 12 > tiff.limit()) return 1
        if (tiff.getShort(entry).toInt() == 0x0112) return tiff.getShort(entry + 8).toInt().takeIf { it in 1..8 } ?: 1
    }
    return 1
}

/** The same picture as something that moves, if it does; its frames are read as they are shown. */
@RequiresApi(Build.VERSION_CODES.P)
fun motion(file: File, to: IntSize): AnimatedImageDrawable? = try {
    ImageDecoder.decodeDrawable(ImageDecoder.createSource(file)) { decoder, info, _ ->
        // It is the app's own file, but it may be another one by now.
        check(max(info.size.width, info.size.height) <= MAX_MOVING)
        decoder.setTargetSize(to.width, to.height)
    } as? AnimatedImageDrawable
} catch (_: Exception) {
    null
} catch (_: OutOfMemoryError) {
    null
}
