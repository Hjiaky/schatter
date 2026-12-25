package de.schatter.android

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.ui.unit.IntSize
import de.schatter.android.Painted.bytes
import de.schatter.android.ui.parts.decode
import de.schatter.android.ui.parts.motion
import de.schatter.android.ui.parts.orientation
import de.schatter.android.ui.parts.pictureType
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [26, 36], application = android.app.Application::class)
class DecodeTest {
    @get:Rule val folder = TemporaryFolder()
    private fun file(data: ByteArray): File = folder.newFile().apply { writeBytes(data) }
    private val box = IntSize(256, 256)

    @Test
    fun theFourKindsAreMadeAsLargeAsTheyAreDrawn() {
        val picture = Painted.evening(1000, 500)
        @Suppress("DEPRECATION") // The old name, for the old Android.
        for (format in listOf(Bitmap.CompressFormat.PNG, Bitmap.CompressFormat.JPEG, Bitmap.CompressFormat.WEBP)) {
            val got = decode(file(picture.bytes(format)), box)!!
            assertEquals("$format", listOf(256, 128, 1000, 500), listOf(got.bitmap.width, got.bitmap.height, got.width, got.height))
            assertFalse(got.moves)
        }
        val gif = decode(file(Painted.gif(20, 10, 1)), box)!!
        assertEquals(listOf(20, 10), listOf(gif.bitmap.width, gif.bitmap.height))
        assertEquals(Color.RED, gif.bitmap.getPixel(10, 5))
        // However long and thin, something is left of it.
        assertEquals(1, decode(file(Painted.evening(4000, 2).bytes()), box)!!.bitmap.height)
    }

    @Test
    fun aPhotoOnItsSideIsPutUpright() {
        val flat = Bitmap.createBitmap(80, 40, Bitmap.Config.ARGB_8888)
        for (x in 0 until 80) for (y in 0 until 40) flat.setPixel(x, y, if (x < 40) Color.RED else Color.BLUE)
        val jpeg = flat.bytes(Bitmap.CompressFormat.JPEG)
        // Where the red half is once it is upright: above, right, below, left.
        for ((turn, red) in mapOf(1 to (5 to 20), 2 to (75 to 20), 3 to (75 to 20), 4 to (5 to 20), 5 to (20 to 5), 6 to (20 to 5), 7 to (20 to 75), 8 to (20 to 75))) {
            val got = decode(file(Painted.turned(jpeg, turn)), box)!!
            assertEquals("$turn", if (turn < 5) 80 to 40 else 40 to 80, got.width to got.height)
            val at = got.bitmap.getPixel(red.first, red.second)
            assertTrue("$turn", Color.red(at) > 200 && Color.blue(at) < 60)
        }
        // An Exif that is damaged anywhere says nothing, and the picture is still one.
        val turned = Painted.turned(jpeg, 6)
        for (at in 2 until 40) for (by in listOf(1, 0x7f, 0xff)) decode(file(turned.copyOf().also { it[at] = (it[at].toInt() xor by).toByte() }), box)
        for (n in 0 until 60) orientation(file(turned.copyOf(n)))
    }

    @Test
    fun whatIsNoPictureOrSaysItIsHugeIsNone() {
        val png = Painted.evening(100, 100).bytes()
        val bad = listOf(
            byteArrayOf(), byteArrayOf(-119), "GIF89a".toByteArray(), "<svg xmlns='http://www.w3.org/2000/svg'/>".toByteArray(),
            "BM".toByteArray() + ByteArray(100), png.copyOf(40), Painted.boast(60_000, 60_000), Painted.boast(16_000, 16_000),
            Painted.boast(1, 2_000_000_000), Painted.boast(-1, 5), Painted.boast(0, 0),
        )
        for ((n, data) in bad.withIndex()) assertNull("$n", decode(file(data), box))
        assertNull(decode(File(folder.root, "nothing"), box))
        // Damaged in every place there is: a picture or none, and never more than that.
        for (at in png.indices step 7) decode(file(png.copyOf().also { it[at] = (it[at] + 1).toByte() }), box)
        assertNull(pictureType("RIFF....WAVE".toByteArray()))
        assertEquals("image/avif", pictureType("....ftypavif".toByteArray()))
    }

    @Test
    @Config(sdk = [36])
    fun aGifMovesUnlessItIsTooLarge() {
        val moving = file(Painted.gif(20, 10, 3))
        assertTrue(decode(moving, box)!!.moves)
        assertNotNull(motion(moving, IntSize(20, 10)))
        assertNull(motion(file(Painted.gif(20, 10, 1)), IntSize(20, 10)))
        assertFalse(decode(file(Painted.gif(2100, 4, 2)), box)!!.moves)
        assertNull(motion(file(Painted.gif(2100, 4, 2)), IntSize(20, 10)))
        assertNull(motion(file("GIF89a nonsense".toByteArray()), IntSize(20, 10)))
    }
}
