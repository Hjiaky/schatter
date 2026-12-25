package de.schatter.android

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Rect
import android.media.ExifInterface
import android.net.Uri
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Server
import de.schatter.android.core.ServerInfo
import de.schatter.android.ui.Words
import de.schatter.android.ui.server.Chosen
import de.schatter.android.ui.server.Cut
import de.schatter.android.ui.server.Invite
import de.schatter.android.ui.server.Perms
import de.schatter.android.ui.server.Visible
import de.schatter.android.ui.server.atMost
import de.schatter.android.ui.server.cleanName
import de.schatter.android.ui.server.colourOf
import de.schatter.android.ui.server.inviteLink
import de.schatter.android.ui.server.nameError
import de.schatter.android.ui.server.prepared
import de.schatter.android.ui.server.read
import de.schatter.android.ui.server.reusable
import de.schatter.android.ui.server.subjectName
import de.schatter.android.ui.server.subjectsFor
import de.schatter.android.ui.server.summary
import de.schatter.android.ui.server.visibleOf
import de.schatter.android.ui.t
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.util.Random

/** What the pages of a server's settings decide without a screen. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = android.app.Application::class)
class AccessTest {
    @Before
    fun words() {
        Words.load(ApplicationProvider.getApplicationContext<android.app.Application>().assets)
        Words.use("en")
    }

    private fun server(vararg features: String, guests: Boolean = false) =
        Server("https://a", info = ServerInfo("f", "A", features = features.toList(), guests = guests))

    @Test
    fun aListIsOneChoice() {
        assertEquals(Visible.ALL, visibleOf(null, null, false))
        assertEquals(Visible.REGULAR, visibleOf(emptyList(), null, true))
        assertEquals(Visible.DEFAULT, visibleOf(null, listOf("r:mod"), true))
        assertEquals(Visible.ALL, visibleOf(listOf("u:x", "r:member"), null, true))
        assertEquals(Visible.MOD, visibleOf(listOf("r:mod"), null, false))
        assertEquals(Visible.CUSTOM, visibleOf(listOf("r:mod", "g:1"), null, false))
        assertEquals(Visible.CUSTOM, visibleOf(listOf("r:nothing"), null, false))
        for (v in listOf(Visible.ALL, Visible.REGULAR, Visible.MOD)) assertEquals(v, visibleOf(subjectsFor(v, emptyList()), null, true))
        assertNull(subjectsFor(Visible.DEFAULT, listOf("u:x")))
        assertNull(subjectsFor(Visible.CUSTOM, emptyList()))
    }

    @Test
    fun whoMayIsSaidInWords() {
        for (p in Perms) assertNotNull(p.label, Words.find(p.label))
        val attach = Perms.first { it.id == "attach" }
        assertEquals("Everyone", summary(server(), attach, emptyMap(), emptyMap()))
        assertEquals("Members and up", summary(server("guests", guests = true), attach, emptyMap(), emptyMap()))
        assertEquals("Moderators and up", summary(server(), Perms.first { it.id == "mention_everyone" }, emptyMap(), null))
        assertEquals("Server default: Admins", summary(server(), attach, emptyMap(), mapOf("attach" to listOf("r:admin"))))
        // A list from a server can name anything, and very many.
        assertEquals("a deleted group", subjectName(server(), "g:gone"))
        assertEquals(40, subjectName(server(), "x".repeat(500)).length)
        assertTrue(summary(server(), attach, mapOf("attach" to List(5000) { "u:$it" }), null).length < 500)
    }

    @Test
    fun aNameIsWhatTheServerTakes() {
        assertEquals("a b", cleanName("  a \n\t b "))
        assertNull(nameError("boats", 5))
        // Characters, not halves of them.
        assertNull(nameError("⛵🌊🌊", 3))
        assertEquals(t("core.name.long", "max" to 2), nameError("abc", 2))
        assertEquals(t("core.name.empty"), nameError(" ", 5))
        assertEquals(t("core.name.invisible"), nameError("a\u200bb", 5))
        assertEquals("🌊🌊", atMost("🌊🌊🌊", 2))
    }

    @Test
    fun anInviteMadeBeforeIsShownAgain() {
        val now = 1_000_000_000_000
        val hour = 3_600_000L
        fun one(code: String, life: Long?, age: Long = 0, by: String = "me", max: Int? = null) =
            Invite(code, by, now - age, max, 0, life?.let { now - age + it })
        assertEquals("a", reusable(listOf(one("a", hour)), "me", 3600, 0, now))
        assertNull(reusable(listOf(one("a", hour, age = hour * 2 / 3)), "me", 3600, 0, now))
        assertNull(reusable(listOf(one("a", hour)), "me", 86_400, 0, now))
        assertNull(reusable(listOf(one("a", hour, by = "you"), one("b", hour, max = 1)), "me", 3600, 0, now))
        assertNull(reusable(listOf(one("a", hour)), "me", 3600, 1, now))
        assertEquals("a", reusable(listOf(one("b", hour), one("a", null)), "me", 0, 0, now))
    }

    @Test
    fun onlyACodeMakesALink() {
        assertEquals("https://a.example/#invite=x_-1", inviteLink("https://a.example", "x_-1"))
        for (bad in listOf("", "a b", "a&claim=x", "x".repeat(129))) assertNull(inviteLink("https://a.example", bad))
        assertNotNull(colourOf("#5b8c5a"))
        for (bad in listOf(null, "", "red", "#5b8c5", "#5b8c5a;")) assertNull(colourOf(bad))
    }

    @Test
    fun aCutStaysInThePicture() {
        var cut = Cut.middle(400, 300, 1f)
        assertEquals(Rect(50, 0, 350, 300), cut.rect(400, 300, 1f))
        cut = cut.moved(-5000f, 0f, 1f, 0f, 0f, 600f, 400, 300, 1f)
        assertEquals(Rect(100, 0, 400, 300), cut.rect(400, 300, 1f))
        val random = Random(1)
        for ((w, h) in listOf(400 to 300, 1 to 1, 3 to 2000, 2000 to 3)) for (aspect in listOf(1f, 3f)) {
            var c = Cut.middle(w, h, aspect)
            repeat(200) {
                c = c.moved(random.nextFloat() * 400 - 200, random.nextFloat() * 400 - 200, 0.5f + random.nextFloat(), random.nextFloat() * 600, random.nextFloat() * 600, 600f, w, h, aspect)
                val r = c.rect(w, h, aspect)
                assertTrue("$r in $w $h", r.left >= 0 && r.top >= 0 && r.right <= w && r.bottom <= h && r.width() > 0 && r.height() > 0)
            }
        }
    }

    @Test
    fun aPictureIsMadeToFit() {
        val random = Random(2)
        val noise = Bitmap.createBitmap(900, 700, Bitmap.Config.ARGB_8888)
        noise.setPixels(IntArray(900 * 700) { random.nextInt() or Color.BLACK }, 0, 900, 0, 0, 900, 700)
        val part = Rect(100, 0, 800, 700)
        val large = prepared(noise, part, false, 4 shl 20, 1024)!!
        val seen = BitmapFactory.decodeByteArray(large, 0, large.size)
        assertEquals(640 to 640, seen.width to seen.height)
        val small = prepared(noise, part, true, 60_000, 1024)!!
        assertTrue(small.size <= 60_000)
        assertNull(prepared(noise, part, false, 100, 1024))
        val bounded = prepared(noise, part, false, 4 shl 20, 100)!!
        assertEquals(100, BitmapFactory.decodeByteArray(bounded, 0, bounded.size).width)
    }

    @Test
    fun aChosenFileIsReadTheWayUpItWasTaken() = kotlinx.coroutines.runBlocking {
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        val file = File(context.cacheDir, "chosen")
        suspend fun chosen(maxSide: Int = 1024) = read(context.contentResolver, Uri.fromFile(file), 256 * 1024, maxSide)
        val picture = Bitmap.createBitmap(3000, 1000, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.RED) }
        file.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 80, it) }
        ExifInterface(file.path).apply { setAttribute(ExifInterface.TAG_ORIENTATION, "6"); saveAttributes() }
        val still = chosen() as Chosen.Still
        // Held smaller than a phone takes it, and turned.
        assertEquals(500 to 1500, still.picture.width to still.picture.height)
        assertTrue(!still.clear)

        // One that moves is taken as it is, if it is small enough.
        val gif = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"
        file.writeBytes(android.util.Base64.decode(gif, 0))
        assertEquals(android.util.Base64.decode(gif, 0).size, (chosen() as Chosen.Moving).bytes.size)
        assertTrue(chosen(maxSide = 0) is Chosen.Bad)
        file.writeText("no picture at all")
        assertTrue(chosen() is Chosen.Bad)
        file.delete()
        assertTrue(chosen() is Chosen.Bad)
    }
}
