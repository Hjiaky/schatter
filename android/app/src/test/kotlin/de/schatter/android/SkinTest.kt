package de.schatter.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Skin
import de.schatter.android.ui.cards.Art
import de.schatter.android.ui.cards.SkinBand
import de.schatter.android.ui.cards.Skins
import de.schatter.android.ui.cards.Tiers
import de.schatter.android.ui.cards.Wanted
import de.schatter.android.ui.cards.cardArt
import de.schatter.android.ui.cards.drift
import de.schatter.android.ui.cards.factsOf
import de.schatter.android.ui.cards.starsOf
import de.schatter.android.ui.cards.twinkle
import de.schatter.android.ui.theme.SchatterTheme
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import kotlin.math.abs

/** The pictures out of cases, from the door up to what stands on the screen. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class SkinTest {
    @get:Rule val compose = createComposeRule()

    /** One of every finish, as Chromium drew the web client's own: what the native client is held to too. */
    private val browsers = File("../../native/tests/skins").listFiles { f -> f.extension == "png" }!!.sorted()

    private fun artOf(file: File) = file.nameWithoutExtension.split('-').let { (tier, seed, heat) -> Art(tier.toInt(), seed, heat.toInt()) }

    @Test
    fun aBitmapHoldsWhatABrowserShows() = runBlocking {
        val finishes = mutableSetOf<String>()
        for (file in browsers) {
            val theirs = BitmapFactory.decodeFile(file.path)
            val (w, h) = theirs.width to theirs.height
            val art = artOf(file)
            finishes += factsOf(art).finish
            val ours = Skins.paint(Wanted(art, w, h, foil = true, small = false))!!.asAndroidBitmap()
            val a = IntArray(w * h).also { theirs.getPixels(it, 0, w, 0, 0, w, h) }
            val b = IntArray(w * h).also { ours.getPixels(it, 0, w, 0, 0, w, h) }
            var off = 0L
            for (i in a.indices) {
                val alpha = b[i] ushr 24
                for (shift in listOf(16, 8, 0)) {
                    // Over the grey the browser's page had.
                    val over = ((b[i] shr shift and 255) * alpha + 128 * (255 - alpha)) / 255
                    off += abs((a[i] shr shift and 255) - over)
                }
            }
            val mean = off / (3.0 * w * h)
            assertTrue("${file.name}: $mean", mean < 1.5)
        }
        assertEquals(17, finishes.size)
    }

    @Test
    fun whatIsKeptHasAnEnd() = runBlocking {
        for (seed in 0..80) Skins.paint(Wanted(Art(0, seed.toString(16), 500), 600, 192, foil = false, small = false))
        assertTrue(Skins.bytes in 1..Skins.KEPT_BYTES)
        assertNull(Skins.paint(Wanted(Art(7, "1", 500), 60, 20, foil = false, small = false)))
        // As large as one is made and no larger, in the shape of its place.
        assertEquals(600 to 192, Skins.wanted(Art(0, "1", 0), IntSize(1500, 480))!!.let { it.w to it.h })
        assertEquals(600 to 100, Skins.wanted(Art(0, "1", 0), IntSize(1200, 200))!!.let { it.w to it.h })
        assertNull(Skins.wanted(Art(0, "1", 0), IntSize.Zero))
    }

    @Test
    fun aCardShowsWhatIsWornElseTheKey() {
        assertEquals(Art(4, "deadbeef", 731), cardArt("key", Skin(4, 0xDEADBEEF, 731)))
        assertEquals(Art(0, "key", 500), cardArt("key", null))
        for (none in listOf(Skin(5, 1, 1), Skin(1, -1, 1), Skin(1, 1, 1001), Skin(1, 0x1_0000_0000, 0))) assertEquals(Art(0, "key", 500), cardArt("key", none))
        assertEquals("sunrise" to 997, factsOf(Art(4, "deadbeef", 731)).let { it.finish to it.pattern })
        assertEquals(listOf(60, 25, 10, 4, 1), Tiers.map { it.odds })
        assertEquals(16, starsOf(Art(4, "deadbeef", 731)).size)
    }

    @Test
    fun whatMovesIsWhereTheWebClientHasIt() {
        assertEquals(0f to 0.4f, drift(0).let { it.x to it.y })
        assertEquals(0.5f, drift(4500).x, 0.001f)
        assertEquals(1f, drift(9000).x, 0.001f)
        assertEquals(0f, drift(18_000).x, 0.001f)
        assertEquals(1f, twinkle(100, 200f))
        assertEquals(0.15f, twinkle(200, 200f), 0.001f)
        assertEquals(1f, twinkle(1500, 200f), 0.001f)
    }

    /** One of every finish, each beside what a browser drew: for a person to look at. */
    @Test
    fun bands() {
        val arts = browsers.map(::artOf)
        compose.setContent {
            SchatterTheme("moss-dark") {
                Column(Modifier.fillMaxWidth().padding(8.dp), Arrangement.spacedBy(6.dp)) {
                    for (pair in arts.chunked(2)) Row(Modifier.height(62.dp), Arrangement.spacedBy(6.dp)) {
                        for (art in pair) SkinBand(art, Modifier.size(194.dp, 62.dp))
                    }
                }
            }
        }
        settle { true }
        compose.onRoot().captureRoboImage("screenshots/skins.png")
    }

    private fun settle(done: () -> Boolean) {
        repeat(40) { compose.waitForIdle(); Thread.sleep(50) }
        check(done())
    }
}
