package de.schatter.android

import de.schatter.android.ui.parts.Qr
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import java.util.Random

/** What an invite's page draws is what adding a server reads. */
class QrTest {
    /** A code as a camera sees it: [edge] around it, lines longer than the picture is wide, noise. */
    private fun read(text: String, inverted: Boolean = false, field: Int = 6, edge: Int = 60): String? {
        val code = Qr.of(text)!!
        val side = code.width * field + 2 * edge
        val stride = side + 13
        val noise = Random(1)
        val luma = ByteArray(stride * (side - 1) + side)
        for (y in 0 until side) for (x in 0 until side) {
            val (cx, cy) = Math.floorDiv(x - edge, field) to Math.floorDiv(y - edge, field)
            val dark = cx in 0 until code.width && cy in 0 until code.height && code.get(cx, cy).toInt() == 1
            luma[y * stride + x] = ((if (dark != inverted) 40 else 200) + noise.nextInt(30)).toByte()
        }
        return Qr.read(luma, side, side, stride)
    }

    @Test
    fun aCodeIsReadAsItWasMade() {
        for (link in listOf("https://chat.example/#invite=abcDEF_-123", "http://192.168.1.5:4747/#invite=" + "x".repeat(43), "https://" + "y".repeat(600))) {
            for (inverted in listOf(false, true)) assertEquals(link, read(link, inverted))
        }
    }

    @Test
    fun whatIsNoCodeIsNone() {
        assertNull(Qr.read(ByteArray(640 * 480) { (it * 31 % 251).toByte() }, 640, 480))
        // A buffer shorter than it says, or none.
        assertNull(Qr.read(ByteArray(10), 640, 480))
        assertNull(Qr.read(ByteArray(0), 0, 0))
        assertNull(Qr.read(ByteArray(100), 10, 10, 5))
    }

    @Test
    fun whatDoesNotFitIsNone() {
        assertNull(Qr.of(""))
        assertNotNull(Qr.of("a".repeat(2048)))
        assertNull(Qr.of("a".repeat(100_000)))
    }
}
