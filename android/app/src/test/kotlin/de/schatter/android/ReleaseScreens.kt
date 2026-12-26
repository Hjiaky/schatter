package de.schatter.android

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Path
import android.graphics.drawable.AdaptiveIconDrawable
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import kotlin.math.hypot

/** The app's icon as launchers cut and colour it, the one of its notifications and the splash: in screenshots/icons.png. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "xhdpi", application = Application::class)
class ReleaseScreens {
    private val context = ApplicationProvider.getApplicationContext<Application>()

    private fun drawn(size: Int, what: Drawable): Bitmap {
        val out = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        what.setBounds(0, 0, size, size)
        what.draw(Canvas(out))
        return out
    }

    @Test
    fun theIconHasThreeLayersAndNoLauncherCutsTheMark() {
        val icon = context.getDrawable(R.mipmap.ic_launcher) as AdaptiveIconDrawable
        assertTrue(icon.background is ColorDrawable)
        val one = icon.monochrome
        assertNotNull(one)
        val size = 432
        for (layer in listOf(icon.foreground, one!!)) {
            val seen = drawn(size, layer)
            var furthest = 0.0
            for (y in 0 until size) for (x in 0 until size) if (Color.alpha(seen.getPixel(x, y)) > 8) {
                furthest = maxOf(furthest, hypot(x + 0.5 - size / 2, y + 0.5 - size / 2))
            }
            // 66 dp of the 108 are never cut off, whatever the shape.
            assertTrue("$furthest", furthest <= size * 33.0 / 108 + 1 && furthest > size * 26.0 / 108)
        }

        val sheet = Bitmap.createBitmap(1300, 330, Bitmap.Config.ARGB_8888)
        val to = Canvas(sheet).apply { drawColor(0xFF6A7A8A.toInt()) }
        fun at(x: Int, draw: Canvas.() -> Unit) { to.save(); to.translate(x.toFloat(), 30f); to.draw(); to.restore() }
        val round = Path().apply { addCircle(135f, 135f, 135f, Path.Direction.CW) }
        val square = Path().apply { addRoundRect(0f, 0f, 270f, 270f, 60f, 60f, Path.Direction.CW) }
        fun Canvas.layers(ground: Drawable, mark: Drawable) {
            // Launchers show the middle 72 dp of the 108.
            for (d in listOf(ground, mark)) { d.setBounds(-67, -67, 337, 337); d.draw(this) }
        }
        at(20) { clipPath(round); layers(icon.background, icon.foreground) }
        at(320) { clipPath(square); layers(icon.background, icon.foreground) }
        at(620) { clipPath(round); layers(ColorDrawable(0xFFD6E3C8.toInt()), one.mutate().apply { setTint(0xFF2F4A24.toInt()) }) }
        at(920) { context.getDrawable(R.drawable.ic_notify)!!.apply { setBounds(0, 0, 160, 160) }.draw(this) }
        at(1110) { context.getDrawable(R.drawable.mark)!!.apply { setBounds(0, 0, 160, 160) }.draw(this) }
        File("screenshots").mkdirs()
        File("screenshots/icons.png").outputStream().use { sheet.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** The status bar takes nothing of an icon but where it is: any colour in it would be lost. */
    @Test
    fun theNotificationsIconIsOneColour() {
        val seen = drawn(96, context.getDrawable(R.drawable.ic_notify)!!)
        val colours = buildSet { for (y in 0 until 96) for (x in 0 until 96) seen.getPixel(x, y).let { if (Color.alpha(it) > 200) add(it or 0xFF000000.toInt()) } }
        assertEquals(setOf(Color.WHITE), colours)
    }
}
