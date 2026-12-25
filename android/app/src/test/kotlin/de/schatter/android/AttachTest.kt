package de.schatter.android

import android.app.Application
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Looper
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Said
import de.schatter.android.core.WireJson
import de.schatter.android.core.metaFiles
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.chat.StagedFiles
import de.schatter.android.ui.files.sharedFiles
import kotlinx.coroutines.async
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream
import java.io.File

/** Files chosen, uploaded and sent, with a server played by [ScriptDoor]. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class AttachTest {
    @get:Rule val compose = createComposeRule()

    private val context = ApplicationProvider.getApplicationContext<Application>()
    private val door = ScriptDoor()
    private lateinit var app: AppState
    private lateinit var staged: StagedFiles

    @Before
    fun start() {
        app = Water.app(context, door)
        staged = app.staged.of(Water.URL, Water.GENERAL)
    }

    /** Something another app offers, under an address of its own. */
    private fun offer(name: String, bytes: ByteArray): Uri {
        val uri = Uri.parse("content://other.app/$name")
        shadowOf(context.contentResolver).registerInputStreamSupplier(uri) { bytes.inputStream() }
        return uri
    }

    private fun photo(w: Int, h: Int): ByteArray = ByteArrayOutputStream().also {
        Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF336699.toInt()) }.compress(Bitmap.CompressFormat.JPEG, 90, it)
    }.toByteArray()

    private fun until(what: String, is_: () -> Boolean) {
        val end = System.currentTimeMillis() + 5000
        while (!is_()) {
            check(System.currentTimeMillis() < end) { "never: $what; remark ${app.nav.remark}; sent ${door.sent}" }
            shadowOf(Looper.getMainLooper()).idle()
            Thread.sleep(5)
        }
    }

    private fun starts(): List<JsonObject> = synchronized(door.sent) { door.sent.map { WireJson.parseToJsonElement(it).jsonObject } }
        .filter { it.text("area") == "upload" && it.text("t") == "start" }

    private fun done(start: JsonObject, hash: Char, size: Int = 5, thumb: Char? = null) = door.tell(
        """{"area":"upload","t":"done","id":"${start.text("id")}","hash":"${hash.toString().repeat(64)}","size":$size${thumb?.let { ""","thumb":"${it.toString().repeat(64)}"""" } ?: ""}}""",
    )

    @Test
    fun aPhotoIsCopiedUploadedAndSent() {
        staged.add(listOf(offer("holiday.jpg", photo(1200, 600))))
        until("an upload") { starts().size == 1 }
        val start = starts().single()
        assertEquals(Water.GENERAL, start.text("channel"))
        assertEquals("true", start.text("strip"))
        val copy = File(start.text("path")!!)
        val thumb = File(start.text("thumb")!!)
        // Never under a name someone else gave it.
        assertFalse("holiday" in copy.path)
        assertTrue(copy.exists() && thumb.length() in 1..64 * 1024)
        val small = android.graphics.BitmapFactory.decodeFile(thumb.path)
        assertEquals(480 to 240, small.width to small.height)

        door.tell("""{"area":"upload","t":"progress","id":"${start.text("id")}","sent":50,"size":200}""")
        until("progress") { staged.files.single().sent == 50L }
        assertTrue(staged.waiting)
        // Covered while it uploads: that still counts. And who sends now waits for it.
        staged.files.single().spoiler = true
        val sending = app.scope.async { staged.send(app.core.server(Water.URL)!!, Water.GENERAL) }
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse(sending.isCompleted)
        done(start, 'a', 200, 'b')
        until("sent") { sending.isCompleted }
        val file = metaFiles("""{"files":${sending.getCompleted().getOrThrow()}}""").single()
        assertEquals(listOf("holiday.jpg", 200L, 1200, 600, true, "b".repeat(64)), listOf(file.n, file.s, file.w, file.ht, file.sp, file.t))
        assertTrue(staged.files.isEmpty())
        assertFalse(copy.exists() || thumb.exists())
    }

    @Test
    fun whatIsNotForSendingIsNotTaken() {
        // This app's own files, by a path or by its own provider: it could read them, whoever asks.
        for (bad in listOf("file:///data/data/de.schatter.android/shared_prefs/schatter.xml", "content://${context.packageName}.files/open/x", "content://${context.packageName}/x", "http://a/b", "x")) {
            app.nav.remark = null
            staged.add(listOf(Uri.parse(bad)))
            until(bad) { app.nav.remark != null && staged.files.isEmpty() }
        }
        app.nav.remark = null
        staged.add(listOf(offer("me.txt", """{"type":"schatter-identity","secret":"1"}""".toByteArray())))
        until("identity") { app.nav.remark == "An identity file is never sent: it holds your key." }
        staged.add(listOf(offer("empty", ByteArray(0))))
        until("empty") { app.nav.remark == "empty is empty." }
        staged.add(listOf(offer("big", ByteArray(26214401))))
        until("big") { app.nav.remark == "big is larger than the 25 MB this server takes." }
        until("gone") { staged.files.isEmpty() }
        assertEquals(emptyList<JsonObject>(), starts())
        assertEquals(0, File(context.cacheDir, "outgoing").listFiles().orEmpty().size)
    }

    @Test
    fun onlySoManyAndEachOnce() {
        staged.add((1..12).map { offer("$it.txt", "text $it".toByteArray()) })
        until("ten") { starts().size == 10 }
        assertEquals("A message carries at most 10 files.", app.nav.remark)
        val (a, b) = starts()
        done(a, 'a')
        until("one") { staged.files.count { it.done != null } == 1 }
        done(b, 'a')
        until("the same") { staged.files.size == 9 }
        assertEquals("That file is already attached.", app.nav.remark)
        staged.clear()
        until("cancelled") { synchronized(door.sent) { door.sent.count { "\"cancel\"" in it } } == 8 }
    }

    @Test
    fun aFailedUploadSaysWhyAndIsTriedAgain() {
        compose.setContent { Root(app) }
        staged.add(listOf(offer("a.txt", "text".toByteArray())))
        until("an upload") { starts().size == 1 }
        door.tell("""{"area":"upload","t":"failed","id":"${starts()[0].text("id")}","why":"core.file.refusedStatus","values":{"status":"500"}}""")
        until("failed") { staged.files.single().error == "The server refused the upload (500)." }
        // It does not hold a message back, and is not part of it.
        staged.begin(staged.files.single())
        until("again") { starts().size == 2 }
        assertNull(staged.files.single().error)
        assertTrue(starts()[0].text("id") != starts()[1].text("id"))
        door.tell("""{"area":"upload","t":"failed","id":"${starts()[1].text("id")}","why":"You have stored as much as one member may on this server."}""")
        until("failed again") { staged.files.single().error?.startsWith("You have stored") == true }
        val sending = app.scope.async { staged.send(app.core.server(Water.URL)!!, Water.GENERAL) }
        until("sent") { sending.isCompleted }
        assertEquals("[]", sending.getCompleted().getOrThrow())
    }

    @Test
    fun withoutAConnectionTheyStay() {
        staged.add(listOf(offer("a.txt", "text".toByteArray())))
        until("an upload") { starts().size == 1 }
        done(starts()[0], 'a')
        door.tell("""{"area":"server","t":"status","server":"${Water.URL}","status":"offline","tries":1,"changed":false}""")
        until("offline") { app.core.server(Water.URL)?.ready == false && !staged.waiting }
        val sending = app.scope.async { staged.send(app.core.server(Water.URL)!!, Water.GENERAL) }
        until("sent") { sending.isCompleted }
        assertEquals("core.conn.notConnected", (sending.getCompleted().exceptionOrNull() as Said).key)
        assertEquals(1, staged.files.size)
        door.tell("""{"area":"server","t":"removed","server":"${Water.URL}"}""")
        until("let go of") { staged.files.isEmpty() }
    }

    @Test
    fun filesSharedToTheAppGoIntoAChannel() {
        val uri = offer("shared.txt", "text".toByteArray())
        val one = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uri)
        assertEquals(listOf(uri), sharedFiles(one))
        assertEquals(listOf(uri, uri), sharedFiles(Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, arrayListOf(uri, uri))))
        assertEquals(emptyList<Uri>(), sharedFiles(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, "hi").putExtra(Intent.EXTRA_STREAM, "no address")))
        compose.setContent { Root(app) }
        app.nav.up(Place.SendTo(listOf(uri)))
        compose.waitForIdle()
        compose.onNodeWithText("Send where?").assertIsDisplayed()
        compose.onNodeWithText("boats").performClick()
        until("an upload") { starts().size == 1 }
        assertEquals(Water.BOATS, starts()[0].text("channel"))
        assertEquals(Water.BOATS, app.nav.channels[Water.URL])
        assertEquals("shared.txt", app.staged.of(Water.URL, Water.BOATS).files.single().name)
    }
}
