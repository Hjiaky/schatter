package de.schatter.android.ui.server

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.theme.RadiusS
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/**
 * A text as a QR code (ISO 18004), for the link of an invite: bytes, a middling correction of
 * errors (M), up to version 20, which holds 666 bytes. [dark] says whether a field is dark.
 */
class Qr private constructor(private val version: Int) {
    val size = version * 4 + 17
    private val fields = Array(size) { BooleanArray(size) }
    /** Fields that are the pattern's own and hold no data. */
    private val fixed = Array(size) { BooleanArray(size) }

    fun dark(x: Int, y: Int) = fields[y][x]

    private fun set(x: Int, y: Int, on: Boolean) {
        fields[y][x] = on
        fixed[y][x] = true
    }

    private fun drawPatterns() {
        for (i in 0 until size) {
            set(6, i, i % 2 == 0)
            set(i, 6, i % 2 == 0)
        }
        for ((cx, cy) in listOf(3 to 3, size - 4 to 3, 3 to size - 4)) {
            for (dy in -4..4) for (dx in -4..4) {
                val far = max(abs(dx), abs(dy))
                if (cx + dx in 0 until size && cy + dy in 0 until size) set(cx + dx, cy + dy, far != 2 && far != 4)
            }
        }
        val at = alignment()
        for (i in at.indices) for (j in at.indices) {
            // Not where the three large ones are.
            if ((i == 0 && j == 0) || (i == 0 && j == at.lastIndex) || (i == at.lastIndex && j == 0)) continue
            for (dy in -2..2) for (dx in -2..2) set(at[i] + dx, at[j] + dy, max(abs(dx), abs(dy)) != 1)
        }
        drawFormat(0)
        if (version >= 7) {
            var rest = version
            repeat(12) { rest = (rest shl 1) xor ((rest ushr 11) * 0x1F25) }
            val bits = (version shl 12) or rest
            for (i in 0 until 18) {
                val on = (bits ushr i) and 1 != 0
                set(size - 11 + i % 3, i / 3, on)
                set(i / 3, size - 11 + i % 3, on)
            }
        }
    }

    private fun alignment(): List<Int> {
        if (version == 1) return emptyList()
        val n = version / 7 + 2
        val step = (version * 4 + n * 2 + 1) / (n * 2 - 2) * 2
        return listOf(6) + List(n - 1) { size - 7 - step * (n - 2 - it) }
    }

    private fun drawFormat(mask: Int) {
        // Correction M is 00.
        var rest = mask
        repeat(10) { rest = (rest shl 1) xor ((rest ushr 9) * 0x537) }
        val bits = ((mask shl 10) or rest) xor 0x5412
        fun bit(i: Int) = (bits ushr i) and 1 != 0
        for (i in 0..5) set(8, i, bit(i))
        set(8, 7, bit(6))
        set(8, 8, bit(7))
        set(7, 8, bit(8))
        for (i in 9 until 15) set(14 - i, 8, bit(i))
        for (i in 0 until 8) set(size - 1 - i, 8, bit(i))
        for (i in 8 until 15) set(8, size - 15 + i, bit(i))
        set(8, size - 8, true)
    }

    /** In pairs of columns from the right, up and down in turn. */
    private fun drawData(data: ByteArray) {
        var i = 0
        var right = size - 1
        while (right >= 1) {
            if (right == 6) right = 5
            for (step in 0 until size) for (j in 0..1) {
                val x = right - j
                val y = if ((right + 1) and 2 == 0) size - 1 - step else step
                if (!fixed[y][x] && i < data.size * 8) {
                    fields[y][x] = (data[i ushr 3].toInt() ushr (7 - (i and 7))) and 1 != 0
                    i++
                }
            }
            right -= 2
        }
    }

    private fun mask(kind: Int) {
        for (y in 0 until size) for (x in 0 until size) {
            val flip = when (kind) {
                0 -> (x + y) % 2 == 0
                1 -> y % 2 == 0
                2 -> x % 3 == 0
                3 -> (x + y) % 3 == 0
                4 -> (x / 3 + y / 2) % 2 == 0
                5 -> x * y % 2 + x * y % 3 == 0
                6 -> (x * y % 2 + x * y % 3) % 2 == 0
                else -> ((x + y) % 2 + x * y % 3) % 2 == 0
            }
            if (flip && !fixed[y][x]) fields[y][x] = !fields[y][x]
        }
    }

    /** How hard this is to read, by the four rules of the standard; the least of the eight masks is taken. */
    private fun penalty(): Int {
        var sum = 0
        for (turned in listOf(false, true)) for (a in 0 until size) {
            fun at(b: Int) = if (turned) fields[b][a] else fields[a][b]
            var run = 1
            for (b in 1..size) {
                if (b < size && at(b) == at(b - 1)) run++ else {
                    if (run >= 5) sum += run - 2
                    run = 1
                }
            }
            // Dark, light, three dark, light, dark, with four light before or behind it.
            for (b in 0..size - 7) {
                if (!(at(b) && !at(b + 1) && at(b + 2) && at(b + 3) && at(b + 4) && !at(b + 5) && at(b + 6))) continue
                fun light(from: Int) = (from until from + 4).all { it !in 0 until size || !at(it) }
                if (light(b - 4)) sum += 40
                if (light(b + 7)) sum += 40
            }
        }
        for (y in 0 until size - 1) for (x in 0 until size - 1) {
            val on = fields[y][x]
            if (on == fields[y][x + 1] && on == fields[y + 1][x] && on == fields[y + 1][x + 1]) sum += 3
        }
        val dark = fields.sumOf { row -> row.count { it } }
        return sum + floor(abs(dark * 20.0 / (size * size) - 10)).toInt() * 10
    }

    companion object {
        /** By version: bytes of correction in a block, and blocks. */
        private val CORRECTION = intArrayOf(10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26)
        private val BLOCKS = intArrayOf(1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16)

        /** Bytes in a code of this version, those of correction with them. */
        private fun bytes(version: Int): Int {
            var bits = (16 * version + 128) * version + 64
            if (version >= 2) {
                val n = version / 7 + 2
                bits -= (25 * n - 10) * n - 55
                if (version >= 7) bits -= 36
            }
            return bits / 8
        }

        private fun room(version: Int) = bytes(version) - CORRECTION[version - 1] * BLOCKS[version - 1]

        /** Null where [text] is too long. [mask]: a given one, for a test. */
        fun of(text: String, mask: Int? = null): Qr? {
            val given = text.toByteArray()
            fun head(version: Int) = if (version < 10) 12 else 20
            val version = (1..BLOCKS.size).firstOrNull { head(it) + given.size * 8 <= room(it) * 8 } ?: return null
            val room = room(version)
            val data = ByteArray(room)
            var at = 0
            fun put(value: Int, bits: Int) {
                for (i in bits - 1 downTo 0) {
                    if ((value ushr i) and 1 != 0) data[at ushr 3] = (data[at ushr 3].toInt() or (0x80 ushr (at and 7))).toByte()
                    at++
                }
            }
            put(4, 4)
            put(given.size, head(version) - 4)
            for (b in given) put(b.toInt() and 0xFF, 8)
            // The end is four zeros, or as many as there is room for, then up to a whole byte.
            at = (min(at + 4, room * 8) + 7) / 8
            var fill = 0xEC
            while (at < room) {
                data[at++] = fill.toByte()
                fill = fill xor 0xEC xor 0x11
            }
            val code = Qr(version)
            code.drawPatterns()
            code.drawData(corrected(data, version))
            val best = mask ?: (0..7).minBy { kind ->
                code.mask(kind)
                code.drawFormat(kind)
                // The same mask again takes it off.
                code.penalty().also { code.mask(kind) }
            }
            code.mask(best)
            code.drawFormat(best)
            return code
        }

        /** The data in its blocks, each with its correction, woven into each other. */
        private fun corrected(data: ByteArray, version: Int): ByteArray {
            val blocks = BLOCKS[version - 1]
            val extra = CORRECTION[version - 1]
            val short = data.size / blocks
            val long = data.size % blocks
            val divisor = divisor(extra)
            var from = 0
            val parts = List(blocks) { i ->
                val part = data.copyOfRange(from, from + short + if (i >= blocks - long) 1 else 0)
                from += part.size
                part to remainder(part, divisor)
            }
            val out = ArrayList<Byte>(bytes(version))
            for (i in 0..short) for ((part, _) in parts) if (i < part.size) out += part[i]
            for (i in 0 until extra) for ((_, rest) in parts) out += rest[i]
            return out.toByteArray()
        }

        private fun times(a: Int, b: Int): Int {
            var z = 0
            for (i in 7 downTo 0) {
                z = (z shl 1) xor ((z ushr 7) * 0x11D)
                z = z xor (((b ushr i) and 1) * a)
            }
            return z
        }

        private fun divisor(degree: Int): IntArray {
            val out = IntArray(degree).also { it[degree - 1] = 1 }
            var root = 1
            repeat(degree) {
                for (j in out.indices) {
                    out[j] = times(out[j], root)
                    if (j + 1 < degree) out[j] = out[j] xor out[j + 1]
                }
                root = times(root, 2)
            }
            return out
        }

        private fun remainder(data: ByteArray, divisor: IntArray): ByteArray {
            val out = IntArray(divisor.size)
            for (b in data) {
                val factor = (b.toInt() and 0xFF) xor out[0]
                out.copyInto(out, 0, 1)
                out[out.lastIndex] = 0
                for (i in out.indices) out[i] = out[i] xor times(divisor[i], factor)
            }
            return ByteArray(out.size) { out[it].toByte() }
        }
    }
}

/**
 * [text] as a QR code; nothing where it is too long for one. Dark on white in every theme, with
 * the margin the standard asks for: many cameras read it no other way.
 */
@Composable
fun QrCode(text: String, label: String, modifier: Modifier = Modifier) {
    val code = remember(text) { Qr.of(text) } ?: return
    Canvas(
        modifier.widthIn(max = 280.dp).fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(RadiusS)).background(Color.White)
            .semantics { contentDescription = label; role = Role.Image },
    ) {
        // Whole pixels, or thin lines show between the fields.
        val field = floor(size.width / (code.size + 8))
        val edge = floor((size.width - field * code.size) / 2)
        for (y in 0 until code.size) for (x in 0 until code.size) {
            if (code.dark(x, y)) drawRect(Color.Black, Offset(edge + x * field, edge + y * field), Size(field, field))
        }
    }
}
