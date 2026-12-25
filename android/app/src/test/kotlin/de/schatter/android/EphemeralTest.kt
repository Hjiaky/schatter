package de.schatter.android

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.os.Looper
import android.provider.OpenableColumns
import android.view.WindowManager.LayoutParams.FLAG_SECURE
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Limits
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.platform.EphemeralProvider
import de.schatter.android.platform.Lent
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.chat.ephAmount
import de.schatter.android.ui.chat.ephBytes
import de.schatter.android.ui.chat.ephDecode
import de.schatter.android.ui.chat.ephLeft
import de.schatter.android.ui.chat.ephMost
import de.schatter.android.ui.chat.ephSave
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLog
import java.io.ByteArrayInputStream
import java.util.zip.CRC32

/** Ephemeral messages on the screen: shown, counted down, gone, and kept nowhere. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class EphemeralTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val door = ScriptDoor()

    private fun sent(t: String): List<JsonObject> = door.sent.toList().map { WireJson.parseToJsonElement(it).jsonObject }.filter { it.text("area") == "ephemeral" && it.text("t") == t }
    private val secure get() = compose.activity.window.attributes.flags and FLAG_SECURE != 0

    private fun eventually(what: String, holds: () -> Boolean) = EphemeralWater.until(what) {
        shadowOf(Looper.getMainLooper()).idle()
        compose.waitForIdle()
        holds()
    }

    @Test
    fun itIsShownWhileItLastsAndTheWindowIsSecureForAsLong() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        assertFalse(secure)
        door.tell("""{"area":"ephemeral","t":"came","server":"${Water.URL}","channel":"${Water.GENERAL}","author":"${Water.olivia}","id":"${EphemeralWater.id(1)}"}""")
        EphemeralWater.tell(app, door, listOf(EphemeralWater.list(
            EphemeralWater.item(1, Water.olivia, "The door code is **4711**."),
            // Its time is up, and the core has not said so yet.
            EphemeralWater.item(2, Water.mei, "long gone", seconds = -1),
            EphemeralWater.item(3, Water.mei, "elsewhere", channel = Water.BOATS),
        )))
        compose.waitForIdle()
        compose.onNodeWithText("The door code is 4711.", substring = true).assertExists()
        compose.onNodeWithText("long gone").assertDoesNotExist()
        compose.onNodeWithText("elsewhere").assertDoesNotExist()
        assertTrue(secure)
        eventually("look at it") { app.core.ephemeral.unseen.value.isEmpty() }

        compose.onNodeWithContentDescription("Remove now").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("The door code is 4711.", substring = true).assertDoesNotExist()
        assertEquals(EphemeralWater.id(1), sent("dismiss").single().text("id"))
        assertFalse(secure)
    }

    @Test
    fun whatIsWrittenGoesOnceAndComesBackIfRefused() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        app.nav.up(Place.Ephemeral(Water.URL, Water.GENERAL))
        compose.waitForIdle()
        assertTrue(secure)
        compose.onNodeWithText("Send").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Ephemeral message to #general").performTextInput(" the key is under the mat ")
        compose.onNodeWithText("1 hour").performClick()
        compose.onNodeWithText("Send").assertIsEnabled().performClick()
        eventually("message") { sent("say").size == 1 }
        val first = sent("say").single()
        assertEquals("the key is under the mat", first.text("content"))
        assertEquals("3600", first.text("ttl"))
        door.tell("""{"area":"ephemeral","t":"said","server":"${Water.URL}","id":"${first.text("id")}","why":"chat.eph.tooLarge","limit":8388608}""")
        eventually("refusal") { app.nav.sheets.isNotEmpty() && compose.onAllNodesWithTextCount("The files of an ephemeral message are at most 8.0 MB together.") == 1 }
        compose.onNodeWithText(" the key is under the mat ").assertExists()

        compose.onNodeWithText("Send").performClick()
        eventually("message") { sent("say").size == 2 }
        door.tell("""{"area":"ephemeral","t":"said","server":"${Water.URL}","id":"${sent("say").last().text("id")}","limit":0}""")
        eventually("end of writing") { app.nav.sheets.isEmpty() }

        // What was written is not there the next time.
        app.nav.up(Place.Ephemeral(Water.URL, Water.GENERAL))
        compose.waitForIdle()
        compose.onNodeWithText(" the key is under the mat ").assertDoesNotExist()
    }

    @Test
    fun filesArePickedIntoMemoryAndGoWithTheWords() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        app.nav.up(Place.Ephemeral(Water.URL, Water.GENERAL))
        compose.waitForIdle()
        compose.onNodeWithText("Attach files").performClick()
        compose.waitForIdle()
        val resolver = shadowOf(compose.activity.contentResolver)
        val picked = listOf("tide.txt" to ByteArray(3000) { 1 }, "again.txt" to ByteArray(3000) { 1 }, "charts.pdf" to ByteArray(9000) { 2 }).map { (name, bytes) ->
            Uri.parse("content://files/$name").also { resolver.registerInputStream(it, ByteArrayInputStream(bytes)) }
        }
        val clip = ClipData.newRawUri("", picked[0]).apply { picked.drop(1).forEach { addItem(ClipData.Item(it)) } }
        val asked = shadowOf(compose.activity).nextStartedActivityForResult
        shadowOf(compose.activity).receiveResult(asked.intent, Activity.RESULT_OK, Intent().apply { clipData = clip })
        eventually("files") { compose.onAllNodesWithTextCount("charts.pdf") == 1 }
        compose.onNodeWithText("again.txt").assertDoesNotExist()
        compose.onNodeWithText("That file is already attached.").assertExists()
        compose.onAllNodes(hasText("Spoiler"))[1].performClick()
        compose.onRoot().captureRoboImage("screenshots/eph-writing-files.png")
        compose.onNodeWithText("Send").performClick()
        eventually("message") { sent("say").size == 1 }
        assertEquals("""[{"name":"tide.txt","spoiler":false},{"name":"charts.pdf","spoiler":true}]""", sent("say").single()["files"].toString())
    }

    private fun androidx.compose.ui.test.junit4.ComposeTestRule.onAllNodesWithTextCount(text: String) =
        onAllNodes(hasText(text)).fetchSemanticsNodes().size

    @Test
    fun nothingOfItIsLogged() {
        val app = EphemeralWater.app(door)
        ShadowLog.clear()
        // An update nobody can read, whose words the parser would quote.
        EphemeralWater.tell(app, door, listOf("""{"area":"ephemeral","t":"list","server":"${Water.URL}","items":[{"id":"x","content":"tell nobody 4711"}]}"""))
        val logged = ShadowLog.getLogs().joinToString("\n") { "${it.msg} ${it.throwable}" }
        assertTrue(logged, "cannot be read" in logged)
        assertFalse(logged, "4711" in logged)
        EphemeralWater.tell(app, door, listOf(EphemeralWater.list(EphemeralWater.item(1, Water.olivia, "4711"))))
        assertFalse("4711" in app.core.ephemeral.all.value.toString())
    }

    @Test
    fun aFileIsLentOnlyWhileItsMessageIsHere() {
        val data = ByteArray(5000) { it.toByte() }
        var here = true
        val context = compose.activity
        val lent = Lent("tide.pdf", "application/pdf", 5000) { at, length ->
            if (here) data.copyOfRange(minOf(at.toInt(), 5000), minOf(at.toInt() + length, 5000)) else null
        }
        Robolectric.setupContentProvider(EphemeralProvider::class.java, "${context.packageName}.ephemeral")
        val uri = EphemeralProvider.lend(context, lent)
        val resolver = context.contentResolver
        assertEquals("application/pdf", resolver.getType(uri))
        resolver.query(uri, arrayOf(OpenableColumns.SIZE, "other"), null, null, null)!!.use {
            assertTrue(it.moveToFirst())
            assertEquals(1, it.columnCount)
            assertEquals(5000, it.getInt(0))
        }
        val part = ByteArray(100)
        assertEquals(100, lent.onRead(4000, 100, part))
        assertArrayEquals(data.copyOfRange(4000, 4100), part)
        assertEquals(0, lent.onRead(5000, 100, part))
        assertNull(resolver.getType(Uri.parse("content://${context.packageName}.ephemeral/guess")))
        here = false
        assertThrows(android.system.ErrnoException::class.java) { lent.onRead(0, 100, part) }
        assertNull(resolver.getType(uri))
        assertNull(resolver.query(uri, null, null, null, null))
        assertThrows(java.io.FileNotFoundException::class.java) { resolver.openFileDescriptor(uri, "r") }
    }

    private fun assertThrows(kind: Class<out Throwable>, what: () -> Unit) {
        org.junit.Assert.assertThrows(kind) { what() }
    }

    @Test
    fun noMoreIsReadThanThereIsRoomFor() {
        // A server may name any number; all of it would be held in memory.
        assertEquals(8L * 1024 * 1024, ephMost(Limits(ephFiles = Long.MAX_VALUE)))
        assertEquals(5L, ephMost(Limits(ephFiles = 5)))
        val uri = Uri.parse("content://files/one")
        val resolver = shadowOf(compose.activity.contentResolver)
        resolver.registerInputStream(uri, ByteArrayInputStream(ByteArray(300_000)))
        assertEquals(100_001, ephBytes(compose.activity, uri, 100_000)!!.size)
        resolver.registerInputStream(uri, ByteArrayInputStream(ByteArray(70_000)))
        assertEquals(70_000, ephBytes(compose.activity, uri, 100_000)!!.size)
        assertFalse(ephSave(compose.activity, uri, null))
    }

    @Test
    fun aPictureIsDecodedWithinBoundsOrNotAtAll() {
        val boat = EphemeralWater.boat()
        val small = ephDecode(boat, 400)
        assertNotNull(small)
        assertTrue(maxOf(small!!.width, small.height) in 200..400)
        assertNull(ephDecode(boat.copyOf(40), 400))
        assertNull(ephDecode(ByteArray(0), 400))
        // A picture that says it is forty thousand pixels wide.
        val wide = boat.copyOf()
        wide[18] = 0x9c.toByte()
        wide[19] = 0x40
        val sum = CRC32().apply { update(wide, 12, 17) }.value
        for (i in 0..3) wide[29 + i] = (sum shr (24 - 8 * i)).toByte()
        assertNull(ephDecode(wide, 400))
    }

    @Test
    fun timeAndSizeReadAsInTheWebClient() {
        EphemeralWater.app(door)
        assertEquals("0:00", ephLeft(-5))
        assertEquals("0:01", ephLeft(1))
        assertEquals("4:07", ephLeft(247_000))
        assertEquals("1:00:00", ephLeft(3_600_000))
        assertEquals(listOf("12 B", "1.5 KB", "8.0 MB"), listOf(12L, 1536L, 8L * 1024 * 1024).map(::ephAmount))
    }
}
