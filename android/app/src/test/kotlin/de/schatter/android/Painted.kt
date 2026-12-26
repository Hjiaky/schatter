package de.schatter.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import java.io.ByteArrayOutputStream
import java.io.File
import java.security.MessageDigest

/** Pictures for the tests, made here so that none lies in the repository. */
object Painted {
    /** Water under an evening sky; [hue] tells one from another. */
    fun evening(w: Int, h: Int, hue: Float = 25f): Bitmap {
        val out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(out)
        fun c(at: Float, s: Float, v: Float) = Color.HSVToColor(floatArrayOf(at, s, v))
        val line = h * 0.6f
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        paint.shader = LinearGradient(0f, 0f, 0f, line, c(220f, 0.5f, 0.45f), c(hue, 0.6f, 0.95f), Shader.TileMode.CLAMP)
        canvas.drawRect(0f, 0f, w.toFloat(), line, paint)
        paint.shader = LinearGradient(0f, line, 0f, h.toFloat(), c(hue, 0.4f, 0.7f), c(215f, 0.7f, 0.25f), Shader.TileMode.CLAMP)
        canvas.drawRect(0f, line, w.toFloat(), h.toFloat(), paint)
        paint.shader = null
        paint.color = c(hue + 20, 0.25f, 1f)
        canvas.drawCircle(w * 0.7f, line - h * 0.12f, h * 0.07f, paint)
        paint.color = Color.rgb(30, 30, 40)
        canvas.drawArc(w * 0.2f, line - h * 0.06f, w * 0.45f, line + h * 0.08f, 0f, 180f, true, paint)
        canvas.drawRect(w * 0.32f, line - h * 0.3f, w * 0.33f, line + h * 0.02f, paint)
        return out
    }

    fun Bitmap.bytes(format: Bitmap.CompressFormat = Bitmap.CompressFormat.PNG): ByteArray =
        ByteArrayOutputStream().also { compress(format, 90, it) }.toByteArray()

    fun sha(data: ByteArray) = MessageDigest.getInstance("SHA-256").digest(data).joinToString("") { "%02x".format(it) }

    /** A GIF of [w] by [h] in two colours, of so many frames, the first one red. */
    fun gif(w: Int, h: Int, frames: Int): ByteArray = ByteArrayOutputStream().apply {
        fun short(n: Int) { write(n and 255); write(n shr 8) }
        write("GIF89a".toByteArray()); short(w); short(h); write(0x80); write(0); write(0)
        write(byteArrayOf(-1, 0, 0, 0, 0, -1))
        write(byteArrayOf(0x21, -1, 11) + "NETSCAPE2.0".toByteArray() + byteArrayOf(3, 1, 0, 0, 0))
        repeat(frames) { n ->
            write(byteArrayOf(0x21, -7, 4, 0, 10, 0, 0, 0))
            write(0x2c); short(0); short(0); short(w); short(h); write(0)
            // Every pixel by itself, with a clear code often enough that no code grows past three bits.
            write(2)
            val out = ByteArrayOutputStream()
            var held = 0
            var bits = 0
            fun code(c: Int) { held = held or (c shl bits); bits += 3; while (bits >= 8) { out.write(held and 255); held = held shr 8; bits -= 8 } }
            for (i in 0 until w * h) { if (i % 2 == 0) code(4); code(n % 2) }
            code(5)
            if (bits > 0) out.write(held)
            for (piece in out.toByteArray().toList().chunked(255)) { write(piece.size); write(piece.toByteArray()) }
            write(0)
        }
        write(0x3b)
    }.toByteArray()

    /** A PNG that says it is [w] by [h] and holds nothing of it. */
    fun boast(w: Int, h: Int): ByteArray {
        val head = "IHDR".toByteArray() + java.nio.ByteBuffer.allocate(13).putInt(w).putInt(h).put(byteArrayOf(8, 6, 0, 0, 0)).array()
        val crc = java.util.zip.CRC32().apply { update(head) }.value.toInt()
        val int = { n: Int -> java.nio.ByteBuffer.allocate(4).putInt(n).array() }
        return byteArrayOf(-119, 80, 78, 71, 13, 10, 26, 10) + int(13) + head + int(crc) + int(0) + "IDAT".toByteArray() + int(0x35af061e)
    }

    /** The JPEG with a word in it that it is to be turned. */
    fun turned(jpeg: ByteArray, orientation: Int): ByteArray {
        val body = "Exif".toByteArray() + byteArrayOf(0, 0, 0x49, 0x49, 0x2a, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, orientation.toByte(), 0, 0, 0, 0, 0, 0, 0)
        return jpeg.copyOf(2) + byteArrayOf(-1, -31, 0, (body.size + 2).toByte()) + body + jpeg.drop(2)
    }
}

/** The Rust side of [ScriptDoor] with files in it: what is asked for by a hash it has is there, the rest is not. */
class FileDoor(private val folder: File) : ScriptDoor() {
    /** Until this is set, nothing is answered. */
    @Volatile var answers = true

    fun put(data: ByteArray): String = Painted.sha(data).also { folder.apply { mkdirs() }.resolve(it).writeBytes(data) }

    override fun send(cmd: String): String? {
        super.send(cmd)
        val c = kotlinx.serialization.json.Json.parseToJsonElement(cmd) as kotlinx.serialization.json.JsonObject
        fun s(key: String) = (c[key] as? kotlinx.serialization.json.JsonPrimitive)?.content
        if (s("area") != "media" || s("t") !in listOf("file", "picture") || !answers) return null
        val file = folder.resolve(s("hash")!!)
        val got = if (file.exists()) """"path":"${file.path}"""" else """"path":null,"why":"core.file.notSigned""""
        tell("""{"area":"media","t":"${s("t")}","server":"${s("server")}","id":"${s("id")}","kind":"${s("kind")}","hash":"${s("hash")}",$got}""")
        return null
    }

    /** How often a hash was asked for. */
    fun asked(hash: String) = sent.count { it.contains("\"area\":\"media\"") && it.contains(hash) && !it.contains("\"cancel\"") }
}
