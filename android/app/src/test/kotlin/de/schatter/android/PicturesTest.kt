package de.schatter.android

import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.graphics.Bitmap
import android.net.Uri
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.click
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.Painted.bytes
import de.schatter.android.core.Core
import de.schatter.android.core.FileRef
import de.schatter.android.core.Message
import de.schatter.android.core.Status
import de.schatter.android.core.WireJson
import de.schatter.android.ui.LocalApp
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.files.shareFile
import de.schatter.android.ui.files.slidesOf
import de.schatter.android.ui.parts.PictureState
import de.schatter.android.ui.parts.Pictures
import de.schatter.android.ui.parts.Source
import de.schatter.android.ui.parts.Want
import de.schatter.android.ui.parts.filePicture
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.theme.SchatterTheme
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.nio.file.Files
import java.util.Base64

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class PicturesTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private lateinit var door: FileDoor
    private lateinit var app: AppState
    private lateinit var evening: String
    private lateinit var small: String
    private lateinit var tall: String

    @Before
    fun start() {
        val context = ApplicationProvider.getApplicationContext<Application>()
        door = FileDoor(context.cacheDir.resolve("files"))
        evening = door.put(Painted.evening(1600, 1000).bytes(Bitmap.CompressFormat.JPEG))
        small = door.put(Painted.evening(480, 300).bytes(Bitmap.CompressFormat.WEBP_LOSSY))
        tall = door.put(Painted.evening(600, 1200, 320f).bytes())
        app = Water.app(context, door)
        app.store.set { it.copy(theme = "moss-light", language = "en") }
    }

    private fun listed(hash: String, name: String, more: String = "") =
        """{"h":"$hash","n":"$name","s":2202009,"m":"image/jpeg","w":1600,"ht":1000,"t":"$small"$more}"""

    /** A message with files, of which the server has those [held]. */
    private fun sent(seq: Int, author: String, files: List<Pair<String, String>>, held: List<String> = files.map { it.first }, more: String = ""): String {
        val meta = JsonPrimitive("""{"files":[${files.joinToString { it.second }}]}""")
        val refs = held.joinToString { """{"id":"id-$seq-${it.take(4)}","h":"$it","n":"x"}""" }
        return Water.message(seq, author, "", ""","meta":$meta,"files":[$refs]$more""")
    }

    private fun message(text: String): Message = WireJson.decodeFromString(text)

    /** What the core says is taken on the main thread, which stands still in a test unless it is told to go. */
    private fun until(what: String, holds: () -> Boolean) = compose.waitUntil(what, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        // Waiting alone does not have Compose look at what changed.
        compose.waitForIdle()
        holds()
    }

    private fun draw(content: @Composable () -> Unit) = compose.setContent {
        CompositionLocalProvider(LocalApp provides app) { SchatterTheme("moss-dark") { content() } }
    }

    // ---------------------------------------------------------------- loading

    @Test
    fun manyRowsWithOneFaceAskOnceAndASecondLookIsThereAtOnce() {
        var on by mutableStateOf(true)
        val seen = mutableListOf<ImageBitmap?>()
        draw { Column { if (on) repeat(30) { seen += picture(app.core.server(Water.URL), "avatar", tall) } } }
        until("face") { seen.lastOrNull() != null }
        assertEquals(1, door.asked(tall))
        assertEquals(256, seen.last()!!.height)
        compose.runOnIdle { on = false }
        compose.runOnIdle { seen.clear(); on = true }
        compose.waitForIdle()
        // Not once without it: nothing flickers.
        assertEquals(30, seen.size)
        assertTrue(seen.all { it != null })
        assertEquals(1, door.asked(tall))
    }

    @Test
    fun whatIsNotThereOrNoPictureSaysSo() {
        val none = "cd".repeat(32)
        val text = door.put("no picture".toByteArray())
        val states = mutableMapOf<String, PictureState>()
        var face: ImageBitmap? = null
        draw {
            val server = app.core.server(Water.URL)
            for (hash in listOf(none, text)) states[hash] = filePicture(server, FileRef("i", hash, "n"), null, 100.dp, 100.dp)
            face = picture(server, "avatar", text)
        }
        until("both") { states.values.all { it is PictureState.Failed } }
        assertEquals("core.file.notSigned", (states[none] as PictureState.Failed).why)
        assertEquals("core.file.notLoaded", (states[text] as PictureState.Failed).why)
        assertNull(face)
        // A whole file is not asked for over and over while the page is open.
        compose.mainClock.advanceTimeBy(300_000)
        compose.waitForIdle()
        assertEquals(1, door.asked(none))
    }

    @Test
    fun whatNobodyLooksAtAnyMoreIsCancelled() {
        door.answers = false
        var on by mutableStateOf(true)
        draw { if (on) filePicture(app.core.server(Water.URL), FileRef("i", evening, "n"), small, 100.dp, 100.dp) }
        until("question") { door.asked(small) == 1 }
        compose.runOnIdle { on = false }
        // The change has to reach the screen: waiting alone does not see to that in every order of the tests.
        compose.waitForIdle()
        until("cancel") { door.sent.any { it.contains("\"cancel\"") && it.contains("thumb:$small") } }
    }

    @Test
    fun theMemoryHasAnEnd() {
        // Room for two faces of 256 by 128.
        val pictures = Pictures(app.core, app.scope, 2 * 256 * 128 * 4)
        val wants = (0..3).map { n ->
            Want(Source(Water.URL, "avatar", door.put(Painted.evening(512, 256, n * 40f).bytes())), IntSize(256, 256))
        }
        val loaded = wants.map { load(pictures, it) }
        assertTrue(loaded.all { it is PictureState.There })
        assertEquals(listOf(false, false, true, true), wants.map { pictures.held(it) != null })
        assertSame(loaded[3], pictures.held(wants[3]))
    }

    /** On the main thread, as a screen does it. */
    private fun load(from: Pictures, want: Want): PictureState {
        var got: PictureState? = null
        app.scope.launch { got = from.load(want) }
        until("picture") { got != null }
        return got!!
    }

    // ----------------------------------------------------------------- viewer

    private lateinit var log: List<String>

    /** Opens the first picture of the first of these messages. */
    private fun view(log: List<String>, file: String = evening) {
        this.log = log
        door.tell(Water.log(messages = log))
        until("log") { app.core.server(Water.URL)?.logs?.get(Water.GENERAL)?.messages?.size == log.size }
        compose.setContent { Root(app) }
        compose.runOnIdle { app.nav.to(Place.Picture(Water.URL, message(log.first()), file)) }
        compose.waitForIdle()
    }

    private fun two() = listOf(
        sent(1, Water.olivia, listOf(evening to listed(evening, "Evening on the water.jpg"), tall to listed(tall, "Mast.png", ""","sp":true"""))),
        Water.message(2, Water.mei, "Calm."),
        sent(3, Water.jonas, listOf(tall to listed(tall, "Harbour.png")), more = ""","verified":false"""),
    )

    private fun scale() = compose.onAllNodesWithTag("stage").fetchSemanticsNodes().first().config.getOrNull(SemanticsProperties.StateDescription)
    private fun loaded() = compose.onAllNodesWithTag("stage").fetchSemanticsNodes().isNotEmpty() &&
        compose.onAllNodesWithTag("picture").fetchSemanticsNodes().isNotEmpty() &&
        runCatching { compose.onNodeWithText("Loading…").assertDoesNotExist() }.isSuccess

    private fun shot(name: String) {
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/$name.png")
    }

    @Test
    fun aPictureLargeAndTheNextOne() {
        view(two())
        until("picture") { loaded() }
        compose.onNodeWithText("Evening on the water.jpg").assertIsDisplayed()
        compose.onNodeWithText("2.1 MB · 1 of 2").assertIsDisplayed()
        shot("picture")
        assertEquals("26%", scale())
        compose.onNodeWithTag("stage").performTouchInput { doubleClick(center) }
        compose.waitForIdle()
        assertEquals("100%", scale())
        shot("picture-zoomed")
        // Large, a finger moves it and does not turn the page.
        compose.onNodeWithTag("stage").performTouchInput { swipeLeft() }
        compose.onNodeWithText("Evening on the water.jpg").assertIsDisplayed()
        compose.onNodeWithTag("stage").performTouchInput { doubleClick(center) }
        compose.waitForIdle()
        assertEquals("26%", scale())
        // The covered one between them is passed over.
        compose.onNodeWithTag("viewer").performTouchInput { swipeLeft() }
        compose.waitForIdle()
        compose.onNodeWithText("Harbour.png").assertIsDisplayed()
        // The message below the page says it too.
        compose.onAllNodesWithText("Signature could not be verified").onLast().assertIsDisplayed()
        until("picture") { loaded() }
        shot("picture-unsigned")
    }

    @Test
    fun twoFingersMakeItLarger() {
        view(two())
        until("picture") { loaded() }
        compose.onNodeWithTag("stage").performTouchInput {
            pinch(center - Offset(50f, 0f), center - Offset(200f, 0f), center + Offset(50f, 0f), center + Offset(200f, 0f))
        }
        compose.waitForIdle()
        assertTrue(scale()!!, scale()!!.dropLast(1).toInt() > 60)
        // And smaller again, but never smaller than it fits.
        compose.onNodeWithTag("stage").performTouchInput {
            pinch(center - Offset(300f, 0f), center - Offset(20f, 0f), center + Offset(300f, 0f), center + Offset(20f, 0f))
        }
        compose.waitForIdle()
        assertEquals("26%", scale())
        assertEquals(1, app.nav.pages.size)
    }

    @Test
    fun aPullDownOrATapBesideItCloses() {
        view(two())
        until("picture") { loaded() }
        compose.onNodeWithTag("stage").performTouchInput { click(center) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        assertEquals(1, app.nav.pages.size)
        compose.onNodeWithTag("stage").performTouchInput { swipeDown(startY = centerY, endY = centerY + 40f, durationMillis = 1000) }
        compose.waitForIdle()
        assertEquals(1, app.nav.pages.size)
        compose.onNodeWithTag("stage").performTouchInput { swipeDown() }
        compose.waitForIdle()
        assertEquals(0, app.nav.pages.size)
        compose.runOnIdle { app.nav.to(Place.Picture(Water.URL, message(log.first()), evening)) }
        until("picture") { loaded() }
        compose.onNodeWithTag("stage").performTouchInput { click(Offset(centerX, 20f)) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        assertEquals(0, app.nav.pages.size)
    }

    @Test
    fun whatIsNotWhatWasSignedIsNotShown() {
        val forged = "ef".repeat(32)
        view(listOf(sent(1, Water.olivia, listOf(forged to listed(forged, "Forged.jpg")))), forged)
        until("word") { runCatching { compose.onNodeWithText("This file is not what its sender signed.").assertIsDisplayed() }.isSuccess }
        shot("picture-forged")
        compose.onNodeWithContentDescription("Download Forged.jpg").performClick()
        until("remark") { app.nav.remark == "core.file.notSigned" }
    }

    @Test
    fun aDeletedMessageTakesItsPictureAlong() {
        view(two())
        until("picture") { loaded() }
        fun gone(id: Int) = door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"deleted","channel":"${Water.GENERAL}","id":"${"$id".padStart(32, '0')}","by":"x","ts":1,"sig":"","verified":true}}""")
        gone(3)
        gone(1)
        until("closed") { app.nav.pages.isEmpty() }
    }

    @Test
    fun whatIsGoneOrCoveredIsNotAmongThePictures() {
        val all = two() + sent(4, Water.mei, listOf(tall to listed(tall, "Gone.png")), held = emptyList())
        door.tell(Water.log(messages = all))
        until("log") { app.core.server(Water.URL)?.logs?.get(Water.GENERAL)?.messages?.size == 4 }
        val server = app.core.server(Water.URL)
        val names = { m: Message, f: String -> slidesOf(server, m, f).map { it.file.name } }
        assertEquals(listOf("Evening on the water.jpg", "Harbour.png"), names(message(all[0]), evening))
        // Opened, it is no longer covered.
        assertEquals(listOf("Evening on the water.jpg", "Mast.png", "Harbour.png"), names(message(all[0]), tall))
        // A message the phone has no log of stands for itself.
        assertEquals(listOf("Else.png"), names(message(sent(9, Water.mei, listOf(tall to listed(tall, "Else.png")))), tall))
        assertEquals(emptyList<String>(), slidesOf(null, message(Water.message(1, Water.mei, "x")), "y").map { it.key })
    }

    @Test
    fun aGifMovesUnlessNothingIsToMove() {
        val gif = door.put(Painted.gif(60, 40, 3))
        view(listOf(sent(1, Water.olivia, listOf(gif to listed(gif, "Waves.gif")))), gif)
        until("picture") { loaded() }
        val colour = { compose.onNodeWithTag("stage").captureToImage().toPixelMap().let { it[it.width / 2, it.height / 2] } }
        val seen = mutableSetOf<Color>()
        until("another frame") { seen += colour(); seen.containsAll(listOf(Color.Red, Color.Blue)) }
        app.store.set { it.copy(lessMotion = true) }
        until("standing still") { compose.waitForIdle(); colour() == Color.Red }
        repeat(10) { Thread.sleep(30); shadowOf(Looper.getMainLooper()).idle(); assertEquals(Color.Red, colour()) }
    }

    /** The phone's gallery. */
    class Gallery : ContentProvider() {
        override fun onCreate() = true
        override fun insert(uri: Uri, values: ContentValues?): Uri = Uri.withAppendedPath(uri, "7").also { rows[it] = values!! }
        override fun update(uri: Uri, values: ContentValues?, where: String?, args: Array<String>?): Int { rows.getValue(uri).putAll(values); return 1 }
        override fun delete(uri: Uri, where: String?, args: Array<String>?): Int { rows.remove(uri); return 1 }
        override fun getType(uri: Uri) = null
        override fun query(uri: Uri, what: Array<String>?, where: String?, args: Array<String>?, order: String?) = null
        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor =
            ParcelFileDescriptor.open(file ?: throw java.io.FileNotFoundException(), ParcelFileDescriptor.parseMode("rwt"))

        companion object {
            val rows = HashMap<Uri, ContentValues>()
            var file: File? = null
        }
    }

    @Test
    fun aPictureIsSavedToTheGalleryAndNothingHalfStaysThere() {
        Robolectric.setupContentProvider(Gallery::class.java, MediaStore.AUTHORITY)
        Gallery.rows.clear()
        view(two())
        until("picture") { loaded() }
        Gallery.file = null
        compose.onNodeWithContentDescription("Download Evening on the water.jpg").performClick()
        until("refusal") { app.nav.remark == "android.file.notSaved" }
        assertTrue(Gallery.rows.isEmpty())
        val to = File.createTempFile("gallery", null).also { Gallery.file = it }
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Download Evening on the water.jpg").performClick()
        until("word") { app.nav.remark == "android.file.saved" }
        assertEquals(evening, Painted.sha(to.readBytes()))
        val row = Gallery.rows.values.single()
        assertEquals(
            listOf("Evening on the water.jpg", "image/jpeg", "Pictures/Schatter", "0"),
            listOf(MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.MIME_TYPE, MediaStore.MediaColumns.RELATIVE_PATH, MediaStore.MediaColumns.IS_PENDING).map(row::getAsString),
        )
    }

    @Test
    fun aSharedFileIsACopyUnderASafeName() = runBlocking {
        val context = ApplicationProvider.getApplicationContext<Application>()
        val from = File(context.cacheDir, "files/$tall")
        val choice = shareFile(context, from, "../../a\u202Egnp.exe", "image/png")!!
        @Suppress("DEPRECATION")
        val send = choice.getParcelableExtra<android.content.Intent>(android.content.Intent.EXTRA_INTENT)!!
        val uri = send.clipData!!.getItemAt(0).uri
        assertEquals("${context.packageName}.files", uri.authority)
        assertEquals(".._.._a_gnp.exe", uri.lastPathSegment)
        assertArrayEquals(from.readBytes(), context.contentResolver.openInputStream(uri)!!.use { it.readBytes() })
    }

    // ------------------------------------------------------- the whole way down

    @Test
    fun aFaceComesFromTheRealServer() = runBlocking {
        val data = Files.createTempDirectory("schatter-android").toFile()
        val process = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1", "--data-dir", data.path, "--guest-mode", "off",
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
        val core = Core()
        try {
            val out = process.inputStream.bufferedReader()
            val claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
            Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
            assertNull(core.start(listOf(core.newIdentity("Gus").getOrThrow()), emptyList(), data.resolve("cache").path))
            val link = core.link(claim).getOrThrow()
            core.add(link.address, link.invite, link.claim)
            val hash = withTimeout(20_000) {
                core.servers.mapNotNull { all -> all.firstOrNull { it.status == Status.READY } }.first()
                core.ask(link.address, "set_avatar") { put("data", Base64.getEncoder().encodeToString(Painted.evening(64, 64).bytes())) }
                core.servers.mapNotNull { all -> all.first().me?.avatar }.first()
            }
            val pictures = Pictures(core, app.scope, 1 shl 20)
            val face = load(pictures, Want(Source(link.address, "avatar", hash), IntSize(256, 256)))
            assertEquals(64, (face as PictureState.There).width)
            // What it has not is said by the core in the same words.
            val none = load(pictures, Want(Source(link.address, "file", "ab".repeat(32), 5), IntSize(256, 256)))
            assertEquals("core.file.notLoaded", (none as PictureState.Failed).why)
        } finally {
            core.stop()
            process.destroy()
            data.deleteRecursively()
        }
    }
}
