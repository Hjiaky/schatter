package de.schatter.android.platform

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Rect
import android.media.ExifInterface
import android.util.Base64
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.put
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** What was chosen for one identity. */
class Chosen(
    /** The file of the picture, PNG, JPEG or GIF; null: none. */
    val avatar: ByteArray? = null,
    /** The same for the picture behind the card. */
    val card: ByteArray? = null,
    /** Whether a card was chosen or taken away on this phone. Only then is a server made to agree. */
    val cardDecided: Boolean = false,
)

/**
 * The picture and the card picture of each identity as they were last chosen here, so that a
 * server gets them that does not have them yet: a new one, or one that was away
 * (`onReady` in client/src/lib/app.svelte.ts, `bring_pictures` in native/src/net.rs).
 */
class OwnPictures(private val dir: File, private val core: Core, scope: CoroutineScope) {
    private val _kept = MutableStateFlow(read())
    /** By the id of the identity. */
    val kept: StateFlow<Map<String, Chosen>> = _kept.asStateFlow()

    init {
        scope.launch {
            var before = emptyMap<String, Pair<String, Boolean>>()
            core.servers.collect { all ->
                val now = all.filter { it.ready }.mapNotNull { s -> s.me?.let { s.address to (it.id to s.isGuest) } }.toMap()
                // Once for every login; and when someone who was a guest is let in, for a guest has none.
                for (s in all) if (now[s.address] != null && now[s.address] != before[s.address]) bring(s)
                before = now
            }
        }
    }

    private fun file(id: String, what: String) = dir.resolve("$id.$what")

    private fun read(): Map<String, Chosen> = dir.listFiles().orEmpty().map { it.name.substringBefore('.') }.toSet().associateWith { id ->
        fun of(what: String) = try {
            file(id, what).takeIf { it.length() in 1..MOST_BYTES.toLong() }?.readBytes()
        } catch (_: IOException) {
            null
        }
        // An empty file for a card says that it was taken away.
        Chosen(of(AVATAR), of(CARD), file(id, CARD).exists())
    }

    private fun bring(server: Server) {
        val me = server.me ?: return
        val own = _kept.value[me.id] ?: return
        if (me.avatar == null && !me.bot && own.avatar != null && server.takes(AVATAR, true)) send(server, AVATAR, own.avatar)
        if (own.cardDecided && server.takes(CARD, own.card != null) && own.card?.let(::sha256) != me.card) send(server, CARD, own.card)
    }

    private fun send(server: Server, what: String, data: ByteArray?) =
        core.ask(server.address, "set_$what") { put("data", data?.let { Base64.encodeToString(it, Base64.NO_WRAP) }) }

    /** Keeps [data] (null: none) as the picture ([AVATAR]) or the card picture ([CARD]) of [id], and sends it wherever [id] is. */
    suspend fun set(id: String, what: String, data: ByteArray?) {
        withContext(Dispatchers.IO) {
            dir.mkdirs()
            val to = file(id, what)
            if (data == null && what == AVATAR) {
                to.delete()
            } else {
                val new = file(id, "$what-new")
                new.writeBytes(data ?: ByteArray(0))
                new.renameTo(to)
            }
        }
        _kept.update { all ->
            val was = all[id] ?: Chosen()
            all + (id to if (what == AVATAR) Chosen(data, was.card, was.cardDecided) else Chosen(was.avatar, data, true))
        }
        for (s in core.servers.value) if (s.ready && s.me?.id == id && s.me.bot.not() && s.takes(what, data != null)) send(s, what, data)
    }

    /** An identity is gone, and its pictures with it. */
    fun forget(id: String) {
        for (what in listOf(AVATAR, CARD)) file(id, what).delete()
        _kept.update { it - id }
    }

    /** What the servers [id] is on take of a picture: bytes, width, height. The strictest counts, so that all of them take it. */
    fun limits(id: String, what: String): Limit {
        val told = core.servers.value.filter { it.ready && it.me?.id == id && it.has(what) }.mapNotNull { it.info?.limits }
        fun least(most: Int, of: (de.schatter.android.core.Limits) -> Int) = told.map(of).filter { it > 0 }.fold(most, ::min)
        return if (what == AVATAR) least(1024) { it.avatarSide }.let { Limit(least(MOST_BYTES) { l -> l.avatar }, it, it) }
        else Limit(least(MOST_BYTES) { it.card }, least(1536) { it.cardWidth }, least(512) { it.cardHeight })
    }

    data class Limit(val bytes: Int, val width: Int, val height: Int)

    companion object {
        /** Both are called on the server as the feature that says it takes them. */
        const val AVATAR = "avatar"
        const val CARD = "card"
        private const val MOST_BYTES = 256 * 1024
    }
}

/** Whether a server takes a picture of ours now: a guest's it does not, and lets them only take one away. */
fun Server.takes(what: String, picture: Boolean): Boolean = has(what) && !(isGuest && picture)

fun sha256(data: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(data).joinToString("") { "%02x".format(it) }

// ------------------------------------------------------------- making one ready

/** Why a picture was not taken: a key of the words, and what stands in them. */
class NoPicture(val key: String, vararg val values: Pair<String, Any?>) : Exception(key)

/** The side of a picture of oneself, and the width of a card picture, as they are made here. */
private const val SIDE = 256
private const val CARD_WIDE = 900
/** A card picture is at least twice and at most four times as wide as it is high. */
private const val LEAST = 2
private const val MOST = 4

/** A decoded picture has about this many pixels at least, before it is made small, and four times as many at most. */
private const val ENOUGH = 2_000_000L

/**
 * Turns the bytes of a chosen file into the picture that is uploaded, a square of 256 at most
 * (`preparePicture` in client/src/lib/util.ts). A GIF is sent as it is, because redrawing it
 * would stop it moving, so it has to fit by itself. Whatever else the phone can read becomes a
 * PNG or a JPEG, and loses the place it was taken at on the way. Throws [NoPicture].
 */
fun prepareAvatar(file: ByteArray, limit: OwnPictures.Limit): ByteArray {
    if (isGif(file)) {
        val (w, h) = size(file)
        if (w > limit.width || h > limit.height) throw NoPicture("core.picture.gifSize", "pixels" to limit.width)
        return fits(file, limit)
    }
    val picture = decode(file)
    val cut = min(picture.width, picture.height)
    val side = min(min(SIDE, limit.width), cut)
    val x = (picture.width - cut) / 2
    val y = (picture.height - cut) / 2
    return fits(encode(draw(picture, Rect(x, y, x + cut, y + cut), side, side), format(file, picture), 90), limit)
}

/** The same for the wide band behind a card (`prepareCard`): cut about its middle as far as the shape asks, and made smaller until it fits. */
fun prepareCard(file: ByteArray, limit: OwnPictures.Limit): ByteArray {
    if (isGif(file)) {
        val (w, h) = size(file)
        if (w > limit.width || h > limit.height || w < h * LEAST || w > h * MOST) {
            throw NoPicture("core.card.gifShape", "width" to limit.width, "height" to limit.height)
        }
        return fits(file, limit)
    }
    val picture = decode(file)
    val own = format(file, picture)
    var made = ByteArray(0)
    for ((wide, format, quality) in listOf(
        Triple(CARD_WIDE, own, 90), Triple(640, own, 85),
        Triple(CARD_WIDE, Bitmap.CompressFormat.JPEG, 85), Triple(640, Bitmap.CompressFormat.JPEG, 80), Triple(480, Bitmap.CompressFormat.JPEG, 70),
    )) {
        val cut = cardCut(picture.width, picture.height, limit.width, limit.height, wide) ?: throw NoPicture("core.card.shape")
        made = encode(draw(picture, Rect(cut.x, cut.y, cut.x + cut.w, cut.y + cut.h), cut.toW, cut.toH), format, quality)
        if (made.size <= limit.bytes) break
    }
    return fits(made, limit)
}

data class Cut(val x: Int, val y: Int, val w: Int, val h: Int, val toW: Int, val toH: Int)

/** `cardCut` in client/src/lib/look.ts: which part of a picture becomes the band, and how large; null where none can be made of it. */
fun cardCut(w: Int, h: Int, maxW: Int, maxH: Int, wide: Int = CARD_WIDE): Cut? {
    if (listOf(w, h, maxW, maxH, wide).any { it < 1 }) return null
    val cw = min(w.toLong(), h.toLong() * MOST).toInt()
    val ch = min(h, cw / LEAST)
    if (cw < 1 || ch < 1) return null
    val scale = minOf(1.0, wide.toDouble() / cw, maxW.toDouble() / cw, maxH.toDouble() / ch)
    val toW = (cw * scale).toInt()
    val toH = minOf(toW / LEAST, max(ceil(toW / MOST.toDouble()).toInt(), (ch * scale).roundToInt()), maxH)
    if (toW < 1 || toH < 1 || toW > maxW || toW < toH * LEAST || toW > toH * MOST) return null
    return Cut((w - cw) / 2, (h - ch) / 2, cw, ch, toW, toH)
}

private fun fits(made: ByteArray, limit: OwnPictures.Limit): ByteArray =
    if (made.size <= limit.bytes) made else throw NoPicture("core.picture.tooLarge", "size" to limit.bytes / 1024)

private fun starts(file: ByteArray, vararg with: Int) = file.size > with.size && with.withIndex().all { (i, b) -> file[i] == b.toByte() }
private fun isGif(file: ByteArray) = starts(file, 0x47, 0x49, 0x46, 0x38)
private fun isJpeg(file: ByteArray) = starts(file, 0xff, 0xd8, 0xff)

/** A JPEG stays one, and so does whatever has nothing to see through; anything else is a PNG. */
private fun format(file: ByteArray, picture: Bitmap) =
    if (isJpeg(file) || (!starts(file, 0x89, 0x50, 0x4e, 0x47) && !picture.hasAlpha())) Bitmap.CompressFormat.JPEG else Bitmap.CompressFormat.PNG

private fun size(file: ByteArray): Pair<Int, Int> {
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(file, 0, file.size, o)
    if (o.outWidth < 1 || o.outHeight < 1) throw NoPicture("android.settings.pictureUnreadable")
    return o.outWidth to o.outHeight
}

/** The picture upright, and no larger in memory than is of use. */
private fun decode(file: ByteArray): Bitmap {
    val (w, h) = size(file)
    var sample = 1
    while ((w / (sample * 2)).toLong() * (h / (sample * 2)) >= ENOUGH) sample *= 2
    val raw = BitmapFactory.decodeByteArray(file, 0, file.size, BitmapFactory.Options().apply { inSampleSize = sample })
        ?: throw NoPicture("android.settings.pictureUnreadable")
    // A phone writes a photo as its sensor lies, and beside it how to turn it.
    val turn = if (isJpeg(file)) turnOf(file) else return raw
    return if (turn.isIdentity) raw else Bitmap.createBitmap(raw, 0, 0, raw.width, raw.height, turn, true)
}

private fun turnOf(jpeg: ByteArray): Matrix {
    val way = try {
        ExifInterface(ByteArrayInputStream(jpeg)).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
    } catch (_: IOException) {
        ExifInterface.ORIENTATION_NORMAL
    }
    return Matrix().apply {
        when (way) {
            ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> postScale(-1f, 1f)
            ExifInterface.ORIENTATION_ROTATE_180 -> postRotate(180f)
            ExifInterface.ORIENTATION_FLIP_VERTICAL -> postScale(1f, -1f)
            ExifInterface.ORIENTATION_TRANSPOSE -> { postRotate(90f); postScale(-1f, 1f) }
            ExifInterface.ORIENTATION_ROTATE_90 -> postRotate(90f)
            ExifInterface.ORIENTATION_TRANSVERSE -> { postRotate(270f); postScale(-1f, 1f) }
            ExifInterface.ORIENTATION_ROTATE_270 -> postRotate(270f)
        }
    }
}

/** The part [from] of a picture, [w] by [h] large. Halved step by step: one large step would leave out most of the pixels. */
private fun draw(picture: Bitmap, from: Rect, w: Int, h: Int): Bitmap {
    var now = Bitmap.createBitmap(picture, from.left, from.top, from.width(), from.height())
    while (now.width >= w * 2 && now.height >= h * 2) now = Bitmap.createScaledBitmap(now, now.width / 2, now.height / 2, true)
    val out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
    Canvas(out).drawBitmap(now, null, Rect(0, 0, w, h), Paint(Paint.FILTER_BITMAP_FLAG))
    return out
}

private fun encode(picture: Bitmap, format: Bitmap.CompressFormat, quality: Int): ByteArray {
    val out = ByteArrayOutputStream()
    if (!picture.compress(format, quality, out)) throw NoPicture("core.picture.notPrepared")
    return out.toByteArray()
}
